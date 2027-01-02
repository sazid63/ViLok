//! Proposal-only deterministic keyed diff over two typed tables.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use vilok::{
    decimal::Decimal,
    table_prototype::{Cell, Table, TableBudget},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDiff {
    pub added: Vec<Cell>,
    pub removed: Vec<Cell>,
    pub changed: Vec<Cell>,
    pub work_used: usize,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Scalar<'a> {
    Number(Decimal),
    Text(&'a str),
    Flag(bool),
}

fn cell_bytes(cell: &Cell) -> usize {
    match cell {
        Cell::Flag(_) => 1,
        Cell::Text(s) | Cell::Number(s) => s.len(),
    }
}

fn charge(work: &mut usize, limit: TableBudget, amount: usize) -> Result<(), String> {
    *work = work
        .checked_add(amount)
        .filter(|v| *v <= limit.max_work)
        .ok_or("table diff work limit exceeded")?;
    Ok(())
}

fn scalar(cell: &Cell) -> Result<Scalar<'_>, String> {
    Ok(match cell {
        Cell::Text(s) => Scalar::Text(s),
        Cell::Flag(b) => Scalar::Flag(*b),
        Cell::Number(s) => {
            Scalar::Number(Decimal::parse(s).map_err(|_| "cell is outside Number range")?)
        }
    })
}

fn index_keys<'a>(
    table: &'a Table,
    key_idx: usize,
    limit: TableBudget,
    work: &mut usize,
    side: &str,
) -> Result<(Vec<Scalar<'a>>, BTreeMap<Scalar<'a>, usize>), String> {
    let mut keys = Vec::new();
    keys.try_reserve_exact(table.row_count())
        .map_err(|_| "table diff memory limit exceeded")?;
    let mut map = BTreeMap::new();
    for (i, row) in table.rows().iter().enumerate() {
        charge(work, limit, cell_bytes(&row[key_idx]).max(1))?;
        let k = scalar(&row[key_idx])?;
        if map.insert(k.clone(), i).is_some() {
            return Err(format!("duplicate key in {side} table"));
        }
        keys.push(k);
    }
    Ok((keys, map))
}

fn rows_equal(
    a: &[Cell],
    b: &[Cell],
    limit: TableBudget,
    work: &mut usize,
) -> Result<bool, String> {
    for (x, y) in a.iter().zip(b) {
        let cost = cell_bytes(x).min(cell_bytes(y)).max(1);
        charge(work, limit, cost)?;
        if scalar(x)? != scalar(y)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn record_key(
    out: &mut Vec<Cell>,
    cell: &Cell,
    total_keys: &mut usize,
    total_bytes: &mut usize,
    max_diff_keys: usize,
    limit: TableBudget,
    work: &mut usize,
) -> Result<(), String> {
    *total_keys = total_keys
        .checked_add(1)
        .filter(|v| *v <= max_diff_keys)
        .ok_or("table diff key limit exceeded")?;
    *total_bytes = total_bytes
        .checked_add(cell_bytes(cell))
        .filter(|v| *v <= limit.max_bytes)
        .ok_or("table diff byte limit exceeded")?;
    charge(work, limit, cell_bytes(cell).max(1))?;
    out.push(cell.clone());
    Ok(())
}

/// Compares `before` and `after` by unique `key`, returning `added` (in `after`
/// order), `removed` (in `before` order), and `changed` (in `after` order).
pub fn diff_tables(
    before: &Table,
    after: &Table,
    key: &str,
    limit: TableBudget,
    max_diff_keys: usize,
) -> Result<TableDiff, String> {
    let mut work = 0usize;
    before.validate_for_budget(limit, &mut work)?;
    after.validate_for_budget(limit, &mut work)?;

    if before.schema() != after.schema() {
        return Err("table schemas do not match".into());
    }
    let key_idx = before
        .schema()
        .iter()
        .position(|c| c.name == key)
        .ok_or_else(|| format!("unknown key column {key:?}"))?;

    let (before_keys, before_map) = index_keys(before, key_idx, limit, &mut work, "before")?;
    let (after_keys, after_map) = index_keys(after, key_idx, limit, &mut work, "after")?;

    let mut diff = TableDiff {
        added: Vec::new(),
        removed: Vec::new(),
        changed: Vec::new(),
        work_used: 0,
    };
    let mut total_keys = 0usize;
    let mut total_bytes = 0usize;

    for (i, bk) in before_keys.iter().enumerate() {
        if !after_map.contains_key(bk) {
            record_key(
                &mut diff.removed,
                &before.rows()[i][key_idx],
                &mut total_keys,
                &mut total_bytes,
                max_diff_keys,
                limit,
                &mut work,
            )?;
        }
    }

    for (j, ak) in after_keys.iter().enumerate() {
        match before_map.get(ak) {
            None => record_key(
                &mut diff.added,
                &after.rows()[j][key_idx],
                &mut total_keys,
                &mut total_bytes,
                max_diff_keys,
                limit,
                &mut work,
            )?,
            Some(&i) => {
                if !rows_equal(&before.rows()[i], &after.rows()[j], limit, &mut work)? {
                    record_key(
                        &mut diff.changed,
                        &after.rows()[j][key_idx],
                        &mut total_keys,
                        &mut total_bytes,
                        max_diff_keys,
                        limit,
                        &mut work,
                    )?;
                }
            }
        }
    }

    diff.work_used = work;
    Ok(diff)
}
