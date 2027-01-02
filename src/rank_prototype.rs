#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::BTreeMap;

pub const DEFAULT_MAX_ROWS: usize = 4096;
pub const DEFAULT_MAX_PARTITIONS: usize = 1024;
pub const DEFAULT_MAX_COMPARISONS: usize = 65_536;
pub const DEFAULT_MAX_SCALE: u32 = 12;

/// Exact decimal value representing `mantissa * 10^(-scale)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimal {
    pub mantissa: i128,
    pub scale: u32,
}

impl Decimal {
    pub fn new(mantissa: i128, scale: u32) -> Result<Self, RankError> {
        if scale > DEFAULT_MAX_SCALE {
            return Err(RankError::InvalidScale {
                scale,
                max_scale: DEFAULT_MAX_SCALE,
            });
        }
        Ok(Self { mantissa, scale })
    }

    fn rescale_up(self, target_scale: u32) -> Result<i128, RankError> {
        let diff = target_scale - self.scale;
        let mut factor: i128 = 1;
        for _ in 0..diff {
            factor = factor
                .checked_mul(10)
                .ok_or(RankError::ArithmeticOverflow)?;
        }
        self.mantissa
            .checked_mul(factor)
            .ok_or(RankError::ArithmeticOverflow)
    }

    pub fn cmp_exact(self, other: Self) -> Result<Ordering, RankError> {
        let target = self.scale.max(other.scale);
        let a = self.rescale_up(target)?;
        let b = other.rescale_up(target)?;
        Ok(a.cmp(&b))
    }
}

/// Typed cell value supported for partition and ordering keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyValue {
    Decimal(Decimal),
    Text(String),
}

impl KeyValue {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Decimal(_) => "decimal",
            Self::Text(_) => "text",
        }
    }

    fn cmp_same_kind(&self, other: &Self, key_name: &str) -> Result<Ordering, RankError> {
        match (self, other) {
            (Self::Decimal(a), Self::Decimal(b)) => a.cmp_exact(*b),
            (Self::Text(a), Self::Text(b)) => Ok(a.cmp(b)),
            _ => Err(RankError::KeyKindMismatch {
                key: key_name.to_string(),
                expected: self.kind_name(),
                found: other.kind_name(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderKey {
    pub name: String,
    pub direction: SortDirection,
}

/// Explicit stable ordering and tie-handling policy reported with results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TiePolicy {
    /// Equal ordering keys share the same `rank` (1, 1, 3, ...) and `dense_rank` (1, 1, 2, ...);
    /// internal sort order breaks ties deterministically by original input row index.
    StableInputIndex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankLimits {
    pub max_rows: usize,
    pub max_partitions: usize,
    pub max_comparisons: usize,
}

impl Default for RankLimits {
    fn default() -> Self {
        Self {
            max_rows: DEFAULT_MAX_ROWS,
            max_partitions: DEFAULT_MAX_PARTITIONS,
            max_comparisons: DEFAULT_MAX_COMPARISONS,
        }
    }
}

/// Immutable input row mapping explicitly named columns to typed values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputRow {
    pub values: BTreeMap<String, KeyValue>,
}

/// Computed rank and dense-rank for one input row, preserving original input index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedRow {
    pub input_index: usize,
    pub rank: usize,
    pub dense_rank: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankResult {
    pub tie_policy: TiePolicy,
    pub rows: Vec<RankedRow>,
    pub partition_count: usize,
    pub comparisons: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RankError {
    MissingKey {
        row: usize,
        key: String,
    },
    KeyKindMismatch {
        key: String,
        expected: &'static str,
        found: &'static str,
    },
    InvalidScale {
        scale: u32,
        max_scale: u32,
    },
    ArithmeticOverflow,
    RowLimitExceeded {
        found: usize,
        max_rows: usize,
    },
    PartitionLimitExceeded {
        max_partitions: usize,
    },
    WorkLimitExceeded {
        max_comparisons: usize,
    },
}

fn canonical_partition_key(
    row: &InputRow,
    partition_keys: &[String],
    row_idx: usize,
) -> Result<Vec<(String, String)>, RankError> {
    let mut out = Vec::with_capacity(partition_keys.len());
    for key in partition_keys {
        let val = row.values.get(key).ok_or_else(|| RankError::MissingKey {
            row: row_idx,
            key: key.clone(),
        })?;
        let encoded = match val {
            KeyValue::Decimal(d) => format!("d:{}:{}", d.mantissa, d.scale),
            KeyValue::Text(s) => format!("t:{s}"),
        };
        out.push((key.clone(), encoded));
    }
    Ok(out)
}

fn charge_comparison(comparisons: &mut usize, max_comparisons: usize) -> Result<(), RankError> {
    let next = comparisons
        .checked_add(1)
        .ok_or(RankError::WorkLimitExceeded { max_comparisons })?;
    if next > max_comparisons {
        return Err(RankError::WorkLimitExceeded { max_comparisons });
    }
    *comparisons = next;
    Ok(())
}

fn compare_order_keys(
    rows: &[InputRow],
    ia: usize,
    ib: usize,
    order_keys: &[OrderKey],
) -> Result<Ordering, RankError> {
    for ok in order_keys {
        let va = &rows[ia].values[&ok.name];
        let vb = &rows[ib].values[&ok.name];
        match va.cmp_same_kind(vb, &ok.name)? {
            Ordering::Equal => continue,
            ord => {
                return Ok(match ok.direction {
                    SortDirection::Asc => ord,
                    SortDirection::Desc => ord.reverse(),
                });
            }
        }
    }
    Ok(Ordering::Equal)
}

/// Deterministic, stable, fallible merge sort that terminates immediately on error
/// instead of continuing with artificial `Ordering::Equal` results.
fn merge_sort_indices(
    indices: &mut [usize],
    rows: &[InputRow],
    order_keys: &[OrderKey],
    comparisons: &mut usize,
    max_comparisons: usize,
) -> Result<(), RankError> {
    let len = indices.len();
    if len <= 1 {
        return Ok(());
    }
    let mid = len / 2;
    merge_sort_indices(
        &mut indices[..mid],
        rows,
        order_keys,
        comparisons,
        max_comparisons,
    )?;
    merge_sort_indices(
        &mut indices[mid..],
        rows,
        order_keys,
        comparisons,
        max_comparisons,
    )?;

    let mut merged = Vec::with_capacity(len);
    let (mut i, mut j) = (0usize, mid);
    while i < mid && j < len {
        charge_comparison(comparisons, max_comparisons)?;
        let ia = indices[i];
        let ib = indices[j];
        let ord = match compare_order_keys(rows, ia, ib, order_keys)? {
            Ordering::Equal => ia.cmp(&ib),
            non_eq => non_eq,
        };
        if ord != Ordering::Greater {
            merged.push(ia);
            i += 1;
        } else {
            merged.push(ib);
            j += 1;
        }
    }
    merged.extend_from_slice(&indices[i..mid]);
    merged.extend_from_slice(&indices[j..len]);
    indices.copy_from_slice(&merged);
    Ok(())
}

/// Computes pure partitioned `rank` and `dense_rank` over explicitly named partition
/// and ordering keys while preserving original input row order.
pub fn compute_ranks(
    rows: &[InputRow],
    partition_keys: &[String],
    order_keys: &[OrderKey],
    limits: &RankLimits,
) -> Result<RankResult, RankError> {
    if rows.len() > limits.max_rows {
        return Err(RankError::RowLimitExceeded {
            found: rows.len(),
            max_rows: limits.max_rows,
        });
    }

    if rows.is_empty() {
        return Ok(RankResult {
            tie_policy: TiePolicy::StableInputIndex,
            rows: Vec::new(),
            partition_count: 0,
            comparisons: 0,
        });
    }

    // Validate required keys and uniform key kinds across all rows up front.
    let mut expected_kinds: BTreeMap<&str, &'static str> = BTreeMap::new();
    for (row_idx, row) in rows.iter().enumerate() {
        for key in partition_keys
            .iter()
            .chain(order_keys.iter().map(|ok| &ok.name))
        {
            let val = row.values.get(key).ok_or_else(|| RankError::MissingKey {
                row: row_idx,
                key: key.clone(),
            })?;
            let kind = val.kind_name();
            if let Some(&expected) = expected_kinds.get(key.as_str()) {
                if expected != kind {
                    return Err(RankError::KeyKindMismatch {
                        key: key.clone(),
                        expected,
                        found: kind,
                    });
                }
            } else {
                expected_kinds.insert(key.as_str(), kind);
            }
        }
    }

    // Group row indices into deterministic partitions.
    let mut partitions: BTreeMap<Vec<(String, String)>, Vec<usize>> = BTreeMap::new();
    for (row_idx, row) in rows.iter().enumerate() {
        let pkey = canonical_partition_key(row, partition_keys, row_idx)?;
        if !partitions.contains_key(&pkey) && partitions.len() >= limits.max_partitions {
            return Err(RankError::PartitionLimitExceeded {
                max_partitions: limits.max_partitions,
            });
        }
        partitions.entry(pkey).or_default().push(row_idx);
    }

    let mut ranked = vec![
        RankedRow {
            input_index: 0,
            rank: 0,
            dense_rank: 0,
        };
        rows.len()
    ];
    let mut comparisons: usize = 0;

    for indices in partitions.values_mut() {
        merge_sort_indices(
            indices,
            rows,
            order_keys,
            &mut comparisons,
            limits.max_comparisons,
        )?;

        let mut prev_idx: Option<usize> = None;
        let mut current_rank = 0usize;
        let mut current_dense = 0usize;
        for (pos, &idx) in indices.iter().enumerate() {
            let is_tie = match prev_idx {
                None => false,
                Some(p) => {
                    charge_comparison(&mut comparisons, limits.max_comparisons)?;
                    compare_order_keys(rows, p, idx, order_keys)? == Ordering::Equal
                }
            };

            if pos == 0 {
                current_rank = 1;
                current_dense = 1;
            } else if !is_tie {
                current_rank = pos + 1;
                current_dense += 1;
            }

            ranked[idx] = RankedRow {
                input_index: idx,
                rank: current_rank,
                dense_rank: current_dense,
            };
            prev_idx = Some(idx);
        }
    }

    Ok(RankResult {
        tie_policy: TiePolicy::StableInputIndex,
        rows: ranked,
        partition_count: partitions.len(),
        comparisons,
    })
}
