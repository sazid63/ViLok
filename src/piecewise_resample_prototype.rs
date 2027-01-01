//! Isolated, bounded exact piecewise-linear interpolation and resampling prototype (#464).
//!
//! # Model
//! Evaluates and resamples a sorted series of exact numeric observations ([`SamplePoint { x, y }`]
//! using [`vilok::decimal::Decimal`]) at supplied query positions, without floating-point
//! arithmetic, host I/O, or new ViLok syntax. Independent of #434 integration.
//!
//! # Deterministic Behavior & Policies
//! - **Ordering & Duplicates**: Input points must be sorted by `x` in non-decreasing order;
//!   decreasing `x` fails with [`ResampleError::UnsortedPoints`]. Duplicate `x` coordinates
//!   follow [`DuplicatePolicy`]:
//!   - [`DuplicatePolicy::Reject`]: fails with [`ResampleError::DuplicateCoordinate`].
//!   - [`DuplicatePolicy::KeepFirst`]: retains the first `y` for a repeated `x`.
//!   - [`DuplicatePolicy::KeepLast`]: retains the last `y` for a repeated `x`.
//! - **Boundary Handling**: Queries outside `[x_min, x_max]` follow [`BoundaryPolicy`]:
//!   - [`BoundaryPolicy::Error`]: fails with [`ResampleError::OutOfDomain`].
//!   - [`BoundaryPolicy::Clamp`]: clamps to `y_min` (for `x < x_min`) or `y_max` (for `x > x_max`).
//! - **Exact Endpoint Identities**: Whenever a query `x` equals a knot `x_i` (or clamps to an
//!   endpoint), the exact stored `y_i` is returned without division or rounding (modulo
//!   optional `output_places` rounding if configured, or exact identity on knots). Specifically,
//!   exact knot hits return `y_i` verbatim!
//! - **Decimal Conversion & Rounding Rule**: For interior queries `x_i < x < x_{i+1}`, computes
//!   `delta = ((y_{i+1} - y_i) * (x - x_i)) / (x_{i+1} - x_i)` using ViLok's exact
//!   `Decimal::checked_sub`, `checked_mul`, and `checked_div` (`DIVISION_SCALE = 10`
//!   half-away-from-zero), adds `y_i`, and applies `Decimal::round_to(output_places)`.
//!
//! # Algorithmic Complexity & Resource Limits
//! - Deduplication/validation: `O(N)` where `N = points.len()`.
//! - Query evaluation: `O(Q log N)` via binary search (`Q = queries.len()`).
//! - All steps charge `limits.max_work`; input and query counts are bounded by `max_points`
//!   and `max_queries`.
//!
//! # Failure Semantics & Limitations
//! - Fails atomically with [`ResampleError`] on empty series, unsorted points, duplicate
//!   coordinates (under `Reject`), out-of-domain queries (under `Error`), `output_places > MAX_SCALE`,
//!   arithmetic overflow, or resource limit exhaustion.

#![forbid(unsafe_code)]

use vilok::decimal::{Decimal, MAX_SCALE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SamplePoint {
    pub x: Decimal,
    pub y: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryPolicy {
    Error,
    Clamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    Reject,
    KeepFirst,
    KeepLast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleLimits {
    pub max_points: usize,
    pub max_queries: usize,
    pub max_work: usize,
}

impl Default for ResampleLimits {
    fn default() -> Self {
        Self {
            max_points: 4_096,
            max_queries: 4_096,
            max_work: 200_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResampleSpec {
    pub boundary_policy: BoundaryPolicy,
    pub duplicate_policy: DuplicatePolicy,
    pub output_places: u8,
    pub limits: ResampleLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResampleError {
    EmptySeries,
    InvalidOutputPlaces(u8),
    UnsortedPoints { index: usize },
    DuplicateCoordinate { index: usize, x: Decimal },
    OutOfDomain { query_index: usize, x: Decimal },
    ArithmeticOverflow,
    LimitExceeded(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResampleResult {
    pub values: Vec<Decimal>,
    pub work_used: usize,
}

fn charge_work(work: &mut usize, max_work: usize, units: usize) -> Result<(), ResampleError> {
    *work = work
        .checked_add(units)
        .filter(|total| *total <= max_work)
        .ok_or_else(|| ResampleError::LimitExceeded(format!("work limit {max_work} exceeded")))?;
    Ok(())
}

fn normalize_points(
    points: &[SamplePoint],
    policy: DuplicatePolicy,
    max_work: usize,
    work: &mut usize,
) -> Result<Vec<SamplePoint>, ResampleError> {
    if points.is_empty() {
        return Err(ResampleError::EmptySeries);
    }

    let mut normalized: Vec<SamplePoint> = Vec::new();
    normalized
        .try_reserve_exact(points.len())
        .map_err(|_| ResampleError::LimitExceeded("point allocation failed".to_string()))?;

    for (idx, &pt) in points.iter().enumerate() {
        charge_work(work, max_work, 1)?;
        if let Some(last) = normalized.last_mut() {
            if pt.x < last.x {
                return Err(ResampleError::UnsortedPoints { index: idx });
            }
            if pt.x == last.x {
                match policy {
                    DuplicatePolicy::Reject => {
                        return Err(ResampleError::DuplicateCoordinate {
                            index: idx,
                            x: pt.x,
                        });
                    }
                    DuplicatePolicy::KeepFirst => continue,
                    DuplicatePolicy::KeepLast => {
                        *last = pt;
                        continue;
                    }
                }
            }
        }
        normalized.push(pt);
    }

    Ok(normalized)
}

fn evaluate_query(
    knots: &[SamplePoint],
    query_idx: usize,
    qx: Decimal,
    spec: &ResampleSpec,
    work: &mut usize,
) -> Result<Decimal, ResampleError> {
    let first = knots[0];
    let last = knots[knots.len() - 1];

    if qx < first.x {
        return match spec.boundary_policy {
            BoundaryPolicy::Error => Err(ResampleError::OutOfDomain {
                query_index: query_idx,
                x: qx,
            }),
            BoundaryPolicy::Clamp => Ok(first.y),
        };
    }
    if qx > last.x {
        return match spec.boundary_policy {
            BoundaryPolicy::Error => Err(ResampleError::OutOfDomain {
                query_index: query_idx,
                x: qx,
            }),
            BoundaryPolicy::Clamp => Ok(last.y),
        };
    }

    // Binary search for largest index i such that knots[i].x <= qx.
    let mut lo = 0usize;
    let mut hi = knots.len();
    while lo < hi {
        charge_work(work, spec.limits.max_work, 1)?;
        let mid = lo + (hi - lo) / 2;
        if knots[mid].x <= qx {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let idx = lo - 1;
    let p0 = knots[idx];
    // Exact endpoint identity: no division or rounding on exact knots.
    if qx == p0.x {
        return Ok(p0.y);
    }
    let p1 = knots[idx + 1];
    if qx == p1.x {
        return Ok(p1.y);
    }

    let dx =
        p1.x.checked_sub(p0.x)
            .map_err(|_| ResampleError::ArithmeticOverflow)?;
    let dy =
        p1.y.checked_sub(p0.y)
            .map_err(|_| ResampleError::ArithmeticOverflow)?;
    let offset = qx
        .checked_sub(p0.x)
        .map_err(|_| ResampleError::ArithmeticOverflow)?;
    let num = dy
        .checked_mul(offset)
        .map_err(|_| ResampleError::ArithmeticOverflow)?;
    let delta = num
        .checked_div(dx)
        .map_err(|_| ResampleError::ArithmeticOverflow)?;
    let raw =
        p0.y.checked_add(delta)
            .map_err(|_| ResampleError::ArithmeticOverflow)?;
    raw.round_to(u32::from(spec.output_places))
        .map_err(|_| ResampleError::ArithmeticOverflow)
}

/// Evaluates and resamples `points` at each coordinate in `queries`.
pub fn resample(
    points: &[SamplePoint],
    queries: &[Decimal],
    spec: &ResampleSpec,
) -> Result<ResampleResult, ResampleError> {
    if spec.output_places > MAX_SCALE {
        return Err(ResampleError::InvalidOutputPlaces(spec.output_places));
    }
    if points.len() > spec.limits.max_points {
        return Err(ResampleError::LimitExceeded(format!(
            "point count {} exceeds limit {}",
            points.len(),
            spec.limits.max_points
        )));
    }
    if queries.len() > spec.limits.max_queries {
        return Err(ResampleError::LimitExceeded(format!(
            "query count {} exceeds limit {}",
            queries.len(),
            spec.limits.max_queries
        )));
    }

    let mut work = 0usize;
    let knots = normalize_points(
        points,
        spec.duplicate_policy,
        spec.limits.max_work,
        &mut work,
    )?;

    let mut values = Vec::new();
    values
        .try_reserve_exact(queries.len())
        .map_err(|_| ResampleError::LimitExceeded("result allocation failed".to_string()))?;

    for (q_idx, &qx) in queries.iter().enumerate() {
        charge_work(&mut work, spec.limits.max_work, 1)?;
        values.push(evaluate_query(&knots, q_idx, qx, spec, &mut work)?);
    }

    Ok(ResampleResult {
        values,
        work_used: work,
    })
}
