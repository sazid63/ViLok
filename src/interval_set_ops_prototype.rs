//! Isolated, bounded, deterministic interval intersection and difference
//! prototype (#438), extending the half-open `[start, end)` convention of
//! `interval_merge_prototype` (#200).
//!
//! Endpoint convention:
//! - Every interval `[start, end)` is half-open: `start` is inclusive, `end` is
//!   exclusive.
//! - `start > end` is rejected as `IntervalSetError::ReversedInterval`.
//! - `start == end` represents an empty interval and is dropped during
//!   normalization.
//! - Touching intervals `[a, b)` and `[b, c)` share no points (`b` is excluded
//!   from `[a, b)` and included in `[b, c)`): normalization coalesces them,
//!   their intersection is empty, and `[a, b) \ [b, c)` leaves `[a, b)`
//!   unchanged.
#![forbid(unsafe_code)]

use std::fmt;
use vilok::decimal::Decimal;

pub const MAX_INTERVALS: usize = 4_096;
pub const MAX_OUTPUT_INTERVALS: usize = 4_096;
// Precharged upper bound: normalizing both sides (5 + 2*12 units each) plus
// linear two-pointer sweep (4 units per interval).
pub const MAX_WORK: usize = MAX_INTERVALS * 2 * (5 + 2 * 12 + 4);

/// Half-open interval `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Interval<T> {
    pub start: T,
    pub end: T,
}

/// Inclusive resource limits for bounded interval set operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntervalSetLimits {
    pub max_intervals: usize,
    pub max_output_intervals: usize,
    pub max_work: usize,
}

impl Default for IntervalSetLimits {
    fn default() -> Self {
        Self {
            max_intervals: MAX_INTERVALS,
            max_output_intervals: MAX_OUTPUT_INTERVALS,
            max_work: MAX_WORK,
        }
    }
}

/// Which input operand failed validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperandSide {
    Left,
    Right,
}

/// Checked failure modes for bounded interval intersection and difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntervalSetError {
    TooManyIntervals {
        side: OperandSide,
        len: usize,
        max: usize,
    },
    WorkLimit {
        needed: usize,
        max: usize,
    },
    OutputLimit {
        max: usize,
    },
    ReversedInterval {
        side: OperandSide,
        index: usize,
    },
    AllocationFailed,
}

impl fmt::Display for IntervalSetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyIntervals { side, len, max } => {
                write!(formatter, "{side:?} operand has {len} intervals, exceeding limit {max}.")
            }
            Self::WorkLimit { needed, max } => {
                write!(formatter, "interval work {needed} exceeds limit {max}.")
            }
            Self::OutputLimit { max } => {
                write!(formatter, "interval output exceeded limit {max}.")
            }
            Self::ReversedInterval { side, index } => {
                write!(formatter, "{side:?} interval at index {index} has start > end.")
            }
            Self::AllocationFailed => {
                formatter.write_str("failed to allocate bounded interval buffer.")
            }
        }
    }
}

fn passes_for(n: usize) -> usize {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as usize
    }
}

fn precharge_work(
    lhs_len: usize,
    rhs_len: usize,
    limits: IntervalSetLimits,
) -> Result<(), IntervalSetError> {
    let max_in = limits.max_intervals.min(MAX_INTERVALS);
    if lhs_len > max_in {
        return Err(IntervalSetError::TooManyIntervals {
            side: OperandSide::Left,
            len: lhs_len,
            max: max_in,
        });
    }
    if rhs_len > max_in {
        return Err(IntervalSetError::TooManyIntervals {
            side: OperandSide::Right,
            len: rhs_len,
            max: max_in,
        });
    }
    let lhs_work = lhs_len * (5 + 2 * passes_for(lhs_len) + 4);
    let rhs_work = rhs_len * (5 + 2 * passes_for(rhs_len) + 4);
    let total = lhs_work.saturating_add(rhs_work);
    let max_work = limits.max_work.min(MAX_WORK);
    if total > max_work {
        return Err(IntervalSetError::WorkLimit {
            needed: total,
            max: max_work,
        });
    }
    Ok(())
}

fn copy_vec<T: Copy>(input: &[T]) -> Result<Vec<T>, IntervalSetError> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(input.len())
        .map_err(|_| IntervalSetError::AllocationFailed)?;
    output.extend_from_slice(input);
    Ok(output)
}

fn normalize<T: Copy + Ord>(
    input: &[Interval<T>],
    side: OperandSide,
) -> Result<Vec<Interval<T>>, IntervalSetError> {
    for (index, interval) in input.iter().enumerate() {
        if interval.start > interval.end {
            return Err(IntervalSetError::ReversedInterval { side, index });
        }
    }
    let n = input.len();
    let mut sorted = copy_vec(input)?;
    if n > 1 {
        let mut scratch = copy_vec(input)?;
        let mut width = 1;
        while width < n {
            for (run, destination) in sorted.chunks(width * 2).zip(scratch.chunks_mut(width * 2)) {
                let (left, right) = run.split_at(run.len().min(width));
                let (mut l, mut r) = (0, 0);
                for slot in destination {
                    if r == right.len() || (l < left.len() && left[l] <= right[r]) {
                        *slot = left[l];
                        l += 1;
                    } else {
                        *slot = right[r];
                        r += 1;
                    }
                }
            }
            std::mem::swap(&mut sorted, &mut scratch);
            width *= 2;
        }
    }

    let mut write = 0;
    for read in 0..n {
        let next = sorted[read];
        if next.start == next.end {
            continue;
        }
        if write > 0 && next.start <= sorted[write - 1].end {
            sorted[write - 1].end = sorted[write - 1].end.max(next.end);
        } else {
            sorted[write] = next;
            write += 1;
        }
    }
    sorted.truncate(write);
    Ok(sorted)
}

fn push_bounded<T: Copy>(
    out: &mut Vec<Interval<T>>,
    interval: Interval<T>,
    max_output: usize,
) -> Result<(), IntervalSetError> {
    if out.len() >= max_output {
        return Err(IntervalSetError::OutputLimit { max: max_output });
    }
    out.push(interval);
    Ok(())
}

/// Deterministic set intersection of two half-open interval collections over
/// exact `Decimal` endpoints. Inputs remain immutable.
pub fn intersect_decimals(
    lhs: &[Interval<Decimal>],
    rhs: &[Interval<Decimal>],
    limits: IntervalSetLimits,
) -> Result<Vec<Interval<Decimal>>, IntervalSetError> {
    intersect(lhs, rhs, limits)
}

/// Deterministic set difference (`lhs \ rhs`) of two half-open interval
/// collections over exact `Decimal` endpoints. Inputs remain immutable.
pub fn difference_decimals(
    lhs: &[Interval<Decimal>],
    rhs: &[Interval<Decimal>],
    limits: IntervalSetLimits,
) -> Result<Vec<Interval<Decimal>>, IntervalSetError> {
    difference(lhs, rhs, limits)
}

/// Generic bounded half-open interval intersection (`lhs ∩ rhs`).
pub fn intersect<T: Copy + Ord>(
    lhs: &[Interval<T>],
    rhs: &[Interval<T>],
    limits: IntervalSetLimits,
) -> Result<Vec<Interval<T>>, IntervalSetError> {
    precharge_work(lhs.len(), rhs.len(), limits)?;
    let a = normalize(lhs, OperandSide::Left)?;
    let b = normalize(rhs, OperandSide::Right)?;
    let max_out = limits.max_output_intervals.min(MAX_OUTPUT_INTERVALS);

    let mut out = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        let start = a[i].start.max(b[j].start);
        let end = a[i].end.min(b[j].end);
        // Strict inequality ensures touching intervals [x, y) and [y, z) do not intersect.
        if start < end {
            push_bounded(&mut out, Interval { start, end }, max_out)?;
        }
        if a[i].end < b[j].end {
            i += 1;
        } else if b[j].end < a[i].end {
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    Ok(out)
}

/// Generic bounded half-open interval difference (`lhs \ rhs`).
pub fn difference<T: Copy + Ord>(
    lhs: &[Interval<T>],
    rhs: &[Interval<T>],
    limits: IntervalSetLimits,
) -> Result<Vec<Interval<T>>, IntervalSetError> {
    precharge_work(lhs.len(), rhs.len(), limits)?;
    let a = normalize(lhs, OperandSide::Left)?;
    let b = normalize(rhs, OperandSide::Right)?;
    let max_out = limits.max_output_intervals.min(MAX_OUTPUT_INTERVALS);

    let mut out = Vec::new();
    let mut j = 0;
    for item in &a {
        let mut cursor = item.start;
        while j < b.len() && b[j].end <= cursor {
            j += 1;
        }
        while j < b.len() && b[j].start < item.end {
            if b[j].start > cursor {
                push_bounded(
                    &mut out,
                    Interval {
                        start: cursor,
                        end: b[j].start,
                    },
                    max_out,
                )?;
            }
            cursor = cursor.max(b[j].end);
            if cursor >= item.end {
                break;
            }
            if b[j].end <= item.end {
                j += 1;
            } else {
                break;
            }
        }
        if cursor < item.end {
            push_bounded(
                &mut out,
                Interval {
                    start: cursor,
                    end: item.end,
                },
                max_out,
            )?;
        }
    }
    Ok(out)
}
