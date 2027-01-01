//! Isolated, bounded exact as-of join prototype for ordered in-memory tables (#466).
//!
//! # Model
//! Joins two immutable [`vilok::table_prototype::Table`] values (`left` and `right`) by
//! matching each `left` row to the nearest `right` row on an ordered key column within a
//! non-negative `tolerance`:
//! - [`AsOfDirection::Backward`]: largest `right_key <= left_key` such that
//!   `left_key - right_key <= tolerance`.
//! - [`AsOfDirection::Forward`]: smallest `right_key >= left_key` such that
//!   `right_key - left_key <= tolerance`.
//!
//! Supports exact numeric keys (`ColumnKind::Number` via [`Decimal`]) and ISO-8601
//! calendar date keys (`ColumnKind::Text` via [`date_prototype::CalendarDate`], with
//! integer-day `Decimal` tolerance).
//!
//! # Deterministic Behavior & Duplicate/Tie Rules
//! - `left` row order is strictly preserved in the output table and `matched_right_rows`.
//! - `right` keys are stably sorted by `(key, original_right_row_index)` using a
//!   work-accounted merge sort (or validated as sorted if `require_presorted_right` is set).
//! - When multiple `right` rows share the exact same nearest key, [`TiePolicy::First`] picks
//!   the earliest in `right` declaration order, and [`TiePolicy::Last`] picks the latest.
//! - Unmatched `left` rows are preserved with `<matched_col> = Flag(false)` and kind-matched
//!   neutral placeholders for the appended `right` columns (`None` in `matched_right_rows`).
//!
//! # Algorithmic Complexity & Resource Limits
//! - `O(R_right log R_right + R_left log R_right)` key comparisons, plus `O((R_left + R_right) * C)`
//!   validation and materialization.
//! - All validation, sorting, binary search, and row-construction steps charge `budget.max_work`.
//! - Output columns, rows, bytes, and total cells (`max_cells`) are bounded upfront.
//!
//! # Failure Semantics & Limitations
//! - Fails atomically with [`AsOfError`] on missing columns, incompatible or unsupported
//!   column kinds (`Flag`), negative/invalid tolerance, output column collisions, invalid
//!   numeric or date values, unsorted right table (when `require_presorted_right` is true),
//!   or budget exhaustion.
//! - Prototype-only: no `Null` cell variant exists in `Table`, so unmatched rows use an
//!   explicit `matched` boolean column alongside neutral placeholders.

#![forbid(unsafe_code)]

#[allow(dead_code)]
#[path = "date_prototype.rs"]
mod date_prototype;

use std::cmp::Ordering;

use date_prototype::CalendarDate;
use vilok::decimal::Decimal;
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsOfDirection {
    Backward,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TiePolicy {
    First,
    Last,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsOfSpec {
    pub left_key: String,
    pub right_key: String,
    pub matched_column: String,
    pub direction: AsOfDirection,
    pub tie_policy: TiePolicy,
    /// Non-negative tolerance: exact Decimal difference for Number keys, or whole days for Date keys.
    pub tolerance: Decimal,
    pub require_presorted_right: bool,
    pub budget: TableBudget,
    pub max_cells: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsOfError {
    MissingColumn {
        side: &'static str,
        column: String,
    },
    UnsupportedKeyKind(ColumnKind),
    KindMismatch {
        left: ColumnKind,
        right: ColumnKind,
    },
    InvalidTolerance(String),
    InvalidKeyValue {
        side: &'static str,
        row: usize,
        detail: String,
    },
    UnsortedRightTable {
        row: usize,
    },
    ColumnConflict(String),
    ArithmeticOverflow,
    BudgetExhausted(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsOfResult {
    pub table: Table,
    /// For each left row, `Some(right_row_index)` (0-based) if matched, or `None`.
    pub matched_right_rows: Vec<Option<usize>>,
    pub work_used: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum OrderedKey {
    Number(Decimal),
    Date(CalendarDate),
}

fn charge_work(work: &mut usize, max_work: usize, units: usize) -> Result<(), AsOfError> {
    *work = work
        .checked_add(units)
        .filter(|total| *total <= max_work)
        .ok_or_else(|| AsOfError::BudgetExhausted(format!("work limit {max_work} exceeded")))?;
    Ok(())
}

fn parse_key(
    cell: &Cell,
    kind: ColumnKind,
    side: &'static str,
    row: usize,
) -> Result<OrderedKey, AsOfError> {
    match (kind, cell) {
        (ColumnKind::Number, Cell::Number(s)) => {
            Decimal::parse(s)
                .map(OrderedKey::Number)
                .map_err(|e| AsOfError::InvalidKeyValue {
                    side,
                    row: row + 1,
                    detail: format!("{e:?}"),
                })
        }
        (ColumnKind::Text, Cell::Text(s)) => CalendarDate::parse_iso(s)
            .map(OrderedKey::Date)
            .map_err(|detail| AsOfError::InvalidKeyValue {
                side,
                row: row + 1,
                detail,
            }),
        _ => Err(AsOfError::UnsupportedKeyKind(kind)),
    }
}

fn within_tolerance(
    earlier: OrderedKey,
    later: OrderedKey,
    tolerance: Decimal,
) -> Result<bool, AsOfError> {
    match (earlier, later) {
        (OrderedKey::Number(a), OrderedKey::Number(b)) => {
            let diff = b
                .checked_sub(a)
                .map_err(|_| AsOfError::ArithmeticOverflow)?;
            Ok(diff <= tolerance)
        }
        (OrderedKey::Date(a), OrderedKey::Date(b)) => {
            let days = a
                .days_between(b)
                .map_err(|_| AsOfError::ArithmeticOverflow)?;
            let days_dec =
                Decimal::parse(&days.to_string()).map_err(|_| AsOfError::ArithmeticOverflow)?;
            Ok(days_dec <= tolerance)
        }
        _ => Err(AsOfError::ArithmeticOverflow),
    }
}

fn neutral_placeholder(kind: ColumnKind) -> Cell {
    match kind {
        ColumnKind::Text => Cell::Text(String::new()),
        ColumnKind::Number => Cell::Number("0".to_string()),
        ColumnKind::Flag => Cell::Flag(false),
    }
}

fn sort_right_indices(
    indices: &mut [usize],
    keys: &[OrderedKey],
    work: &mut usize,
    max_work: usize,
) -> Result<(), AsOfError> {
    let len = indices.len();
    if len <= 1 {
        return Ok(());
    }
    let mut scratch = Vec::new();
    scratch
        .try_reserve_exact(len)
        .map_err(|_| AsOfError::BudgetExhausted("sort scratch allocation failed".to_string()))?;
    scratch.resize(len, 0);

    let mut width = 1usize;
    while width < len {
        let mut start = 0usize;
        while start < len {
            let mid = start.saturating_add(width).min(len);
            let end = start.saturating_add(width * 2).min(len);
            let mut l = start;
            let mut r = mid;
            let mut out = start;
            while l < mid && r < end {
                charge_work(work, max_work, 1)?;
                let cmp = keys[indices[l]]
                    .cmp(&keys[indices[r]])
                    .then_with(|| indices[l].cmp(&indices[r]));
                if cmp != Ordering::Greater {
                    scratch[out] = indices[l];
                    l += 1;
                } else {
                    scratch[out] = indices[r];
                    r += 1;
                }
                out += 1;
            }
            while l < mid {
                scratch[out] = indices[l];
                l += 1;
                out += 1;
            }
            while r < end {
                scratch[out] = indices[r];
                r += 1;
                out += 1;
            }
            start = end;
        }
        indices.copy_from_slice(&scratch);
        width = width.saturating_mul(2);
    }
    Ok(())
}

fn find_match(
    target: OrderedKey,
    sorted_right: &[usize],
    right_keys: &[OrderedKey],
    spec: &AsOfSpec,
    work: &mut usize,
) -> Result<Option<usize>, AsOfError> {
    if sorted_right.is_empty() {
        return Ok(None);
    }
    let max_work = spec.budget.max_work;

    match spec.direction {
        AsOfDirection::Backward => {
            // Find upper bound: first index where right_key > target.
            let mut lo = 0usize;
            let mut hi = sorted_right.len();
            while lo < hi {
                charge_work(work, max_work, 1)?;
                let mid = lo + (hi - lo) / 2;
                if right_keys[sorted_right[mid]] <= target {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            if lo == 0 {
                return Ok(None);
            }
            let last_le = lo - 1;
            let best_key = right_keys[sorted_right[last_le]];
            if !within_tolerance(best_key, target, spec.tolerance)? {
                return Ok(None);
            }
            let chosen_pos = match spec.tie_policy {
                TiePolicy::Last => last_le,
                TiePolicy::First => {
                    let mut p = last_le;
                    while p > 0 && right_keys[sorted_right[p - 1]] == best_key {
                        charge_work(work, max_work, 1)?;
                        p -= 1;
                    }
                    p
                }
            };
            Ok(Some(sorted_right[chosen_pos]))
        }
        AsOfDirection::Forward => {
            // Find lower bound: first index where right_key >= target.
            let mut lo = 0usize;
            let mut hi = sorted_right.len();
            while lo < hi {
                charge_work(work, max_work, 1)?;
                let mid = lo + (hi - lo) / 2;
                if right_keys[sorted_right[mid]] < target {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            if lo == sorted_right.len() {
                return Ok(None);
            }
            let first_ge = lo;
            let best_key = right_keys[sorted_right[first_ge]];
            if !within_tolerance(target, best_key, spec.tolerance)? {
                return Ok(None);
            }
            let chosen_pos = match spec.tie_policy {
                TiePolicy::First => first_ge,
                TiePolicy::Last => {
                    let mut p = first_ge;
                    while p + 1 < sorted_right.len() && right_keys[sorted_right[p + 1]] == best_key
                    {
                        charge_work(work, max_work, 1)?;
                        p += 1;
                    }
                    p
                }
            };
            Ok(Some(sorted_right[chosen_pos]))
        }
    }
}

/// Performs an exact bounded as-of join between immutable `left` and `right` tables.
pub fn asof_join(left: &Table, right: &Table, spec: &AsOfSpec) -> Result<AsOfResult, AsOfError> {
    if spec.tolerance.is_negative() {
        return Err(AsOfError::InvalidTolerance(
            "tolerance must be non-negative".to_string(),
        ));
    }

    let mut work = 0usize;
    let max_work = spec.budget.max_work;

    left.validate_for_budget(spec.budget, &mut work)
        .map_err(AsOfError::BudgetExhausted)?;
    right
        .validate_for_budget(spec.budget, &mut work)
        .map_err(AsOfError::BudgetExhausted)?;

    let left_key_idx = left
        .schema()
        .iter()
        .position(|c| c.name == spec.left_key)
        .ok_or_else(|| AsOfError::MissingColumn {
            side: "left",
            column: spec.left_key.clone(),
        })?;
    let right_key_idx = right
        .schema()
        .iter()
        .position(|c| c.name == spec.right_key)
        .ok_or_else(|| AsOfError::MissingColumn {
            side: "right",
            column: spec.right_key.clone(),
        })?;

    let left_kind = left.schema()[left_key_idx].kind;
    let right_kind = right.schema()[right_key_idx].kind;
    if left_kind != right_kind {
        return Err(AsOfError::KindMismatch {
            left: left_kind,
            right: right_kind,
        });
    }
    if left_kind == ColumnKind::Flag {
        return Err(AsOfError::UnsupportedKeyKind(left_kind));
    }

    if left_kind == ColumnKind::Text && !spec.tolerance.is_whole() {
        return Err(AsOfError::InvalidTolerance(
            "date key tolerance must be an integer number of days".to_string(),
        ));
    }

    let mut out_schema = left.schema().to_vec();
    if out_schema.iter().any(|c| c.name == spec.matched_column) {
        return Err(AsOfError::ColumnConflict(spec.matched_column.clone()));
    }
    out_schema.push(Column {
        name: spec.matched_column.clone(),
        kind: ColumnKind::Flag,
    });

    let mut right_copy_indices = Vec::new();
    for (idx, col) in right.schema().iter().enumerate() {
        if out_schema.iter().any(|c| c.name == col.name) {
            return Err(AsOfError::ColumnConflict(col.name.clone()));
        }
        out_schema.push(col.clone());
        right_copy_indices.push((idx, col.kind));
    }

    if out_schema.len() > spec.budget.max_columns {
        return Err(AsOfError::BudgetExhausted(format!(
            "output column count {} exceeds limit {}",
            out_schema.len(),
            spec.budget.max_columns
        )));
    }
    let total_cells = left
        .row_count()
        .checked_mul(out_schema.len())
        .ok_or(AsOfError::ArithmeticOverflow)?;
    if total_cells > spec.max_cells {
        return Err(AsOfError::BudgetExhausted(format!(
            "output cell count {total_cells} exceeds limit {}",
            spec.max_cells
        )));
    }

    let mut out_table =
        Table::empty(out_schema, spec.budget).map_err(AsOfError::BudgetExhausted)?;
    if left.row_count() == 0 {
        return Ok(AsOfResult {
            table: out_table,
            matched_right_rows: Vec::new(),
            work_used: work,
        });
    }

    let mut right_keys = Vec::with_capacity(right.row_count());
    for (row_idx, row) in right.rows().iter().enumerate() {
        charge_work(&mut work, max_work, 1)?;
        let k = parse_key(&row[right_key_idx], right_kind, "right", row_idx)?;
        if spec.require_presorted_right
            && let Some(&prev) = right_keys.last()
            && k < prev
        {
            return Err(AsOfError::UnsortedRightTable { row: row_idx + 1 });
        }
        right_keys.push(k);
    }

    let mut sorted_right: Vec<usize> = (0..right.row_count()).collect();
    if !spec.require_presorted_right {
        sort_right_indices(&mut sorted_right, &right_keys, &mut work, max_work)?;
    }

    let mut matched_right_rows = Vec::with_capacity(left.row_count());
    let mut out_rows = Vec::with_capacity(left.row_count());

    for (row_idx, left_row) in left.rows().iter().enumerate() {
        charge_work(&mut work, max_work, 1)?;
        let lk = parse_key(&left_row[left_key_idx], left_kind, "left", row_idx)?;
        let matched = find_match(lk, &sorted_right, &right_keys, spec, &mut work)?;
        matched_right_rows.push(matched);

        let mut new_row = Vec::with_capacity(left_row.len() + 1 + right_copy_indices.len());
        new_row.extend(left_row.iter().cloned());
        match matched {
            Some(r_idx) => {
                new_row.push(Cell::Flag(true));
                let r_row = &right.rows()[r_idx];
                for &(c_idx, _) in &right_copy_indices {
                    new_row.push(r_row[c_idx].clone());
                }
            }
            None => {
                new_row.push(Cell::Flag(false));
                for &(_, kind) in &right_copy_indices {
                    new_row.push(neutral_placeholder(kind));
                }
            }
        }
        out_rows.push(new_row);
    }

    out_table
        .add_rows_with_work(out_rows, spec.budget, &mut work)
        .map_err(AsOfError::BudgetExhausted)?;

    Ok(AsOfResult {
        table: out_table,
        matched_right_rows,
        work_used: work,
    })
}
