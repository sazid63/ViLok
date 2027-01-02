//! Isolated, deterministic, bounded weighted edit-distance and alignment
//! prototype (#440). Operates on Unicode scalar sequences (`char`) with no
//! Unicode normalization, locale dependence, I/O, or new ViLok syntax.
#![forbid(unsafe_code)]

use std::fmt;

pub const MAX_CHARS: usize = 2_048;
pub const MAX_CELLS: usize = 262_144;
pub const MAX_WORK: usize = 1_048_576;

/// Nonnegative per-operation edit costs. Matching identical scalars always
/// costs `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditCosts {
    pub insert: u64,
    pub delete: u64,
    pub substitute: u64,
}

impl Default for EditCosts {
    fn default() -> Self {
        Self {
            insert: 1,
            delete: 1,
            substitute: 1,
        }
    }
}

/// Inclusive resource limits for bounded edit-distance evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditLimits {
    pub max_chars: usize,
    pub max_cells: usize,
    pub max_work: usize,
}

impl Default for EditLimits {
    fn default() -> Self {
        Self {
            max_chars: MAX_CHARS,
            max_cells: MAX_CELLS,
            max_work: MAX_WORK,
        }
    }
}

/// Single edit operation in a source-to-target alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditOp {
    Match(char),
    Substitute { from: char, to: char },
    Delete(char),
    Insert(char),
}

/// Deterministic weighted edit-distance result with full alignment script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditAlignment {
    pub distance: u64,
    pub ops: Vec<EditOp>,
}

/// Checked failure modes for bounded edit-distance computation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditDistanceError {
    InputTooLong {
        side: &'static str,
        len: usize,
        max: usize,
    },
    CellLimitExceeded {
        needed: usize,
        max: usize,
    },
    WorkLimitExceeded {
        needed: usize,
        max: usize,
    },
    CostOverflow,
    AllocationFailed,
}

impl fmt::Display for EditDistanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTooLong { side, len, max } => {
                write!(
                    formatter,
                    "{side} has {len} scalars, exceeding limit {max}."
                )
            }
            Self::CellLimitExceeded { needed, max } => {
                write!(
                    formatter,
                    "alignment table needs {needed} cells, exceeding limit {max}."
                )
            }
            Self::WorkLimitExceeded { needed, max } => {
                write!(
                    formatter,
                    "edit-distance work {needed} exceeds limit {max}."
                )
            }
            Self::CostOverflow => formatter.write_str("edit-distance cost overflowed u64."),
            Self::AllocationFailed => {
                formatter.write_str("failed to allocate bounded edit-distance buffer.")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Diag,
    Up,
    Left,
}

fn collect_scalars(
    text: &str,
    side: &'static str,
    max_chars: usize,
) -> Result<Vec<char>, EditDistanceError> {
    let mut chars = Vec::new();
    for ch in text.chars() {
        if chars.len() >= max_chars {
            let total = chars.len() + 1 + text[ch.len_utf8()..].chars().count().min(1);
            // Count exact remaining length only when already over the bound? Keep O(1) extra work.
            let _ = total;
            return Err(EditDistanceError::InputTooLong {
                side,
                len: max_chars + 1,
                max: max_chars,
            });
        }
        chars.push(ch);
    }
    Ok(chars)
}

fn table_dimensions(
    n: usize,
    m: usize,
    limits: EditLimits,
) -> Result<(usize, usize), EditDistanceError> {
    let rows = n
        .checked_add(1)
        .ok_or(EditDistanceError::WorkLimitExceeded {
            needed: usize::MAX,
            max: limits.max_work.min(MAX_WORK),
        })?;
    let cols = m
        .checked_add(1)
        .ok_or(EditDistanceError::WorkLimitExceeded {
            needed: usize::MAX,
            max: limits.max_work.min(MAX_WORK),
        })?;
    let cells = rows
        .checked_mul(cols)
        .ok_or(EditDistanceError::WorkLimitExceeded {
            needed: usize::MAX,
            max: limits.max_work.min(MAX_WORK),
        })?;
    let max_work = limits.max_work.min(MAX_WORK);
    if cells > max_work {
        return Err(EditDistanceError::WorkLimitExceeded {
            needed: cells,
            max: max_work,
        });
    }
    Ok((cols, cells))
}

/// Compute the deterministic weighted edit distance without materializing the
/// full alignment table (`O(min(n, m))` space).
pub fn edit_distance(
    source: &str,
    target: &str,
    costs: EditCosts,
    limits: EditLimits,
) -> Result<u64, EditDistanceError> {
    let max_chars = limits.max_chars.min(MAX_CHARS);
    let s = collect_scalars(source, "source", max_chars)?;
    let t = collect_scalars(target, "target", max_chars)?;
    let (_, _) = table_dimensions(s.len(), t.len(), limits)?;

    // Keep the shorter sequence along columns for minimal row memory.
    let (rows, cols, ins_cost, del_cost) = if t.len() <= s.len() {
        (s.as_slice(), t.as_slice(), costs.insert, costs.delete)
    } else {
        (t.as_slice(), s.as_slice(), costs.delete, costs.insert)
    };

    let width = cols.len() + 1;
    let mut prev = Vec::new();
    prev.try_reserve_exact(width)
        .map_err(|_| EditDistanceError::AllocationFailed)?;
    let mut curr = Vec::new();
    curr.try_reserve_exact(width)
        .map_err(|_| EditDistanceError::AllocationFailed)?;

    prev.push(0u64);
    for j in 1..width {
        let next = prev[j - 1]
            .checked_add(ins_cost)
            .ok_or(EditDistanceError::CostOverflow)?;
        prev.push(next);
    }
    curr.resize(width, 0);

    for &a in rows {
        curr[0] = prev[0]
            .checked_add(del_cost)
            .ok_or(EditDistanceError::CostOverflow)?;
        for (j_idx, &b) in cols.iter().enumerate() {
            let j = j_idx + 1;
            let diag_step = if a == b { 0 } else { costs.substitute };
            let diag = prev[j - 1]
                .checked_add(diag_step)
                .ok_or(EditDistanceError::CostOverflow)?;
            let up = prev[j]
                .checked_add(del_cost)
                .ok_or(EditDistanceError::CostOverflow)?;
            let left = curr[j - 1]
                .checked_add(ins_cost)
                .ok_or(EditDistanceError::CostOverflow)?;
            curr[j] = diag.min(up).min(left);
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    Ok(prev[cols.len()])
}

/// Compute the deterministic weighted edit distance and an explicit alignment.
///
/// Tie-breaking policy at each DP cell `(i, j)`:
/// 1. Diagonal (`Match` when `source[i - 1] == target[j - 1]`, else `Substitute`)
/// 2. Up (`Delete` from `source`)
/// 3. Left (`Insert` into `target`)
///
/// Choosing `<=` in that fixed precedence order guarantees a unique,
/// deterministic alignment whenever multiple optimal paths share the minimum
/// cost (including when `substitute == insert + delete`).
pub fn edit_distance_with_alignment(
    source: &str,
    target: &str,
    costs: EditCosts,
    limits: EditLimits,
) -> Result<EditAlignment, EditDistanceError> {
    let max_chars = limits.max_chars.min(MAX_CHARS);
    let s = collect_scalars(source, "source", max_chars)?;
    let t = collect_scalars(target, "target", max_chars)?;
    let (cols, cells) = table_dimensions(s.len(), t.len(), limits)?;
    let max_cells = limits.max_cells.min(MAX_CELLS);
    if cells > max_cells {
        return Err(EditDistanceError::CellLimitExceeded {
            needed: cells,
            max: max_cells,
        });
    }

    let mut dp = Vec::new();
    dp.try_reserve_exact(cells)
        .map_err(|_| EditDistanceError::AllocationFailed)?;
    dp.resize(cells, 0u64);

    let mut choices = Vec::new();
    choices
        .try_reserve_exact(cells)
        .map_err(|_| EditDistanceError::AllocationFailed)?;
    choices.resize(cells, Choice::Diag);

    for j in 1..cols {
        dp[j] = dp[j - 1]
            .checked_add(costs.insert)
            .ok_or(EditDistanceError::CostOverflow)?;
        choices[j] = Choice::Left;
    }

    for i in 1..=s.len() {
        let row = i * cols;
        let prev_row = (i - 1) * cols;
        dp[row] = dp[prev_row]
            .checked_add(costs.delete)
            .ok_or(EditDistanceError::CostOverflow)?;
        choices[row] = Choice::Up;

        for j in 1..cols {
            let diag_step = if s[i - 1] == t[j - 1] {
                0
            } else {
                costs.substitute
            };
            let diag = dp[prev_row + j - 1]
                .checked_add(diag_step)
                .ok_or(EditDistanceError::CostOverflow)?;
            let up = dp[prev_row + j]
                .checked_add(costs.delete)
                .ok_or(EditDistanceError::CostOverflow)?;
            let left = dp[row + j - 1]
                .checked_add(costs.insert)
                .ok_or(EditDistanceError::CostOverflow)?;

            let (best_cost, best_choice) = if diag <= up && diag <= left {
                (diag, Choice::Diag)
            } else if up <= left {
                (up, Choice::Up)
            } else {
                (left, Choice::Left)
            };
            dp[row + j] = best_cost;
            choices[row + j] = best_choice;
        }
    }

    let distance = dp[s.len() * cols + t.len()];
    let mut ops = Vec::new();
    let max_ops = s.len() + t.len();
    ops.try_reserve_exact(max_ops)
        .map_err(|_| EditDistanceError::AllocationFailed)?;

    let mut i = s.len();
    let mut j = t.len();
    while i > 0 || j > 0 {
        match choices[i * cols + j] {
            Choice::Diag => {
                let a = s[i - 1];
                let b = t[j - 1];
                if a == b {
                    ops.push(EditOp::Match(a));
                } else {
                    ops.push(EditOp::Substitute { from: a, to: b });
                }
                i -= 1;
                j -= 1;
            }
            Choice::Up => {
                ops.push(EditOp::Delete(s[i - 1]));
                i -= 1;
            }
            Choice::Left => {
                ops.push(EditOp::Insert(t[j - 1]));
                j -= 1;
            }
        }
    }
    ops.reverse();

    Ok(EditAlignment { distance, ops })
}

/// Replay an alignment script to reconstruct `(source, target)` and its exact
/// total cost under `costs`.
pub fn replay_alignment(
    ops: &[EditOp],
    costs: EditCosts,
) -> Result<(String, String, u64), EditDistanceError> {
    let mut source = String::new();
    let mut target = String::new();
    let mut total = 0u64;
    for &op in ops {
        match op {
            EditOp::Match(ch) => {
                source.push(ch);
                target.push(ch);
            }
            EditOp::Substitute { from, to } => {
                source.push(from);
                target.push(to);
                total = total
                    .checked_add(costs.substitute)
                    .ok_or(EditDistanceError::CostOverflow)?;
            }
            EditOp::Delete(ch) => {
                source.push(ch);
                total = total
                    .checked_add(costs.delete)
                    .ok_or(EditDistanceError::CostOverflow)?;
            }
            EditOp::Insert(ch) => {
                target.push(ch);
                total = total
                    .checked_add(costs.insert)
                    .ok_or(EditDistanceError::CostOverflow)?;
            }
        }
    }
    Ok((source, target, total))
}
