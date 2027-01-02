//! Proposal-only atomic batch update over existing typed tables.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use vilok::{
    decimal::Decimal,
    table_prototype::{Cell, ColumnKind, MAX_NUMBER_BYTES, Table, TableBudget},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    Reject,
    LastWriteWins,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellUpdate<'a> {
    pub row: usize,
    pub column: &'a str,
    pub value: Cell,
}

fn cell_bytes(cell: &Cell) -> usize {
    match cell {
        Cell::Flag(_) => 1,
        Cell::Text(s) | Cell::Number(s) => s.len(),
    }
}

fn charge(work: &mut usize, budget: TableBudget, amount: usize) -> Result<(), String> {
    *work = work
        .checked_add(amount)
        .filter(|v| *v <= budget.max_work)
        .ok_or("batch update work limit exceeded")?;
    Ok(())
}

fn validate_cell(kind: ColumnKind, value: &Cell, budget: TableBudget) -> Result<(), String> {
    let size = cell_bytes(value);
    if size > budget.max_cell_bytes {
        return Err(format!(
            "cell size {size} exceeds limit {}",
            budget.max_cell_bytes
        ));
    }
    match (kind, value) {
        (ColumnKind::Text, Cell::Text(_)) | (ColumnKind::Flag, Cell::Flag(_)) => Ok(()),
        (ColumnKind::Number, Cell::Number(s)) => {
            if s.len() > MAX_NUMBER_BYTES || Decimal::parse(s).is_err() {
                return Err(format!("invalid exact number {s:?}"));
            }
            Ok(())
        }
        _ => Err("cell type does not match column".into()),
    }
}

/// Applies `updates` to `table` atomically under `budget` and `policy`.
/// On any failure, `table` is left completely unchanged.
pub fn batch_update(
    table: &mut Table,
    updates: &[CellUpdate<'_>],
    policy: DuplicatePolicy,
    budget: TableBudget,
) -> Result<usize, String> {
    let mut work = 0usize;
    table.validate_for_budget(budget, &mut work)?;

    let mut staged: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (idx, u) in updates.iter().enumerate() {
        if u.row == 0 || u.row > table.row_count() {
            return Err(format!("row {} is outside the table", u.row));
        }
        let row_idx = u.row - 1;
        let col_idx = table
            .schema()
            .iter()
            .position(|c| c.name == u.column)
            .ok_or_else(|| format!("unknown column {:?}", u.column))?;
        charge(&mut work, budget, cell_bytes(&u.value).max(1))?;
        validate_cell(table.schema()[col_idx].kind, &u.value, budget)?;

        if policy == DuplicatePolicy::Reject && staged.contains_key(&(row_idx, col_idx)) {
            return Err(format!(
                "duplicate update for row {} column {:?}",
                u.row, u.column
            ));
        }
        staged.insert((row_idx, col_idx), idx);
    }

    if staged.is_empty() {
        return Ok(work);
    }

    let mut rows = Vec::new();
    rows.try_reserve_exact(table.row_count())
        .map_err(|_| "batch update memory limit exceeded")?;
    rows.extend(table.rows().iter().cloned());
    for ((r, c), idx) in staged {
        rows[r][c] = updates[idx].value.clone();
    }

    let mut next = Table::empty(table.schema().to_vec(), budget)?;
    next.add_rows_with_work(rows, budget, &mut work)?;
    *table = next;
    Ok(work)
}
