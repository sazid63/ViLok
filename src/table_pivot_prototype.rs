//! Proposal-only bounded pivot summaries over typed in-memory tables.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use vilok::{
    decimal::Decimal,
    table_prototype::{Cell, Column, ColumnKind, Table, TableBudget},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PivotAgg {
    Sum,
    Count,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PivotLimits {
    pub budget: TableBudget,
    pub max_unique_keys: usize,
    pub max_cells: usize,
}

impl Default for PivotLimits {
    fn default() -> Self {
        Self {
            budget: TableBudget::default(),
            max_unique_keys: 256,
            max_cells: 4_096,
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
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
        .filter(|&v| v <= limit.max_work)
        .ok_or("pivot work limit exceeded")?;
    Ok(())
}

fn col_index(table: &Table, name: &str) -> Result<usize, String> {
    table
        .schema()
        .iter()
        .position(|c| c.name == name)
        .ok_or_else(|| format!("unknown pivot column {name:?}"))
}

fn key_of(cell: &Cell) -> Result<Key<'_>, String> {
    Ok(match cell {
        Cell::Text(s) => Key::Text(s),
        Cell::Flag(b) => Key::Flag(*b),
        Cell::Number(s) => Key::Number(Decimal::parse(s).map_err(|e| e.to_string())?),
    })
}

fn col_label(key: &Key<'_>) -> String {
    match key {
        Key::Number(d) => {
            let mut out = String::from("n_");
            for b in d.to_string().bytes() {
                out.push(match b {
                    b'0'..=b'9' => char::from(b'a' + (b - b'0')),
                    b'-' => 'm',
                    b'.' => 'p',
                    _ => 'x',
                });
            }
            out
        }
        Key::Text(s) => (*s).to_string(),
        Key::Flag(true) => "yes".to_string(),
        Key::Flag(false) => "no".to_string(),
    }
}

/// Pivots `table` by `row_key` (rows) and `col_key` (columns), aggregating
/// `value_col` in stable first-appearance order. Missing combinations emit `0`.
pub fn pivot_table(
    table: &Table,
    row_key: &str,
    col_key: &str,
    value_col: &str,
    agg: PivotAgg,
    limits: PivotLimits,
) -> Result<Table, String> {
    let mut work = 0usize;
    table.validate_for_budget(limits.budget, &mut work)?;

    let r_idx = col_index(table, row_key)?;
    let c_idx = col_index(table, col_key)?;
    let v_idx = col_index(table, value_col)?;
    if table.schema()[v_idx].kind != ColumnKind::Number {
        return Err("pivot value column must contain Number".into());
    }

    let one = Decimal::parse("1").map_err(|e| e.to_string())?;
    let mut row_map: BTreeMap<Key<'_>, usize> = BTreeMap::new();
    let mut row_cells: Vec<&Cell> = Vec::new();
    let mut col_map: BTreeMap<Key<'_>, usize> = BTreeMap::new();
    let mut col_names: Vec<String> = Vec::new();
    let mut cells: BTreeMap<(usize, usize), Decimal> = BTreeMap::new();

    for row in table.rows() {
        let rk_cell = &row[r_idx];
        let ck_cell = &row[c_idx];
        charge(
            &mut work,
            limits.budget,
            cell_bytes(rk_cell) + cell_bytes(ck_cell) + cell_bytes(&row[v_idx]) + 1,
        )?;
        let rk = key_of(rk_cell)?;
        let ck = key_of(ck_cell)?;
        let val = match &row[v_idx] {
            Cell::Number(s) => Decimal::parse(s).map_err(|e| e.to_string())?,
            _ => return Err("pivot value column must contain Number".into()),
        };

        let r_pos = match row_map.get(&rk) {
            Some(&pos) => pos,
            None => {
                if row_cells.len() >= limits.max_unique_keys {
                    return Err("pivot row key limit exceeded".into());
                }
                let pos = row_cells.len();
                row_map.insert(rk, pos);
                row_cells.push(rk_cell);
                pos
            }
        };

        let c_pos = match col_map.get(&ck) {
            Some(&pos) => pos,
            None => {
                if col_names.len() >= limits.max_unique_keys {
                    return Err("pivot column key limit exceeded".into());
                }
                let label = col_label(&ck);
                if label == row_key {
                    return Err("pivot column key collides with row key column".into());
                }
                let pos = col_names.len();
                col_map.insert(ck, pos);
                col_names.push(label);
                pos
            }
        };

        let delta = match agg {
            PivotAgg::Sum => val,
            PivotAgg::Count => one,
        };
        let entry = cells.entry((r_pos, c_pos)).or_insert(Decimal::ZERO);
        *entry = entry.checked_add(delta).map_err(|e| e.to_string())?;
    }

    let width = 1usize
        .checked_add(col_names.len())
        .filter(|&w| w <= limits.budget.max_columns)
        .ok_or("pivot output column limit exceeded")?;
    if row_cells.len() > limits.budget.max_rows {
        return Err("pivot output row limit exceeded".into());
    }
    let out_cells = row_cells
        .len()
        .checked_mul(width)
        .filter(|&n| n <= limits.max_cells)
        .ok_or("pivot output cell limit exceeded")?;
    charge(&mut work, limits.budget, out_cells + width)?;

    let mut schema = Vec::with_capacity(width);
    schema.push(table.schema()[r_idx].clone());
    for name in col_names {
        schema.push(Column {
            name,
            kind: ColumnKind::Number,
        });
    }

    let mut total_bytes: usize = schema.iter().map(|c| c.name.len()).sum();
    let mut out_rows = Vec::new();
    out_rows
        .try_reserve_exact(row_cells.len())
        .map_err(|_| "pivot memory limit exceeded")?;
    for (r_pos, rk_cell) in row_cells.iter().enumerate() {
        let mut row = Vec::new();
        row.try_reserve_exact(width)
            .map_err(|_| "pivot memory limit exceeded")?;
        total_bytes = total_bytes
            .checked_add(cell_bytes(rk_cell))
            .filter(|&b| b <= limits.budget.max_bytes)
            .ok_or("pivot output byte limit exceeded")?;
        row.push((*rk_cell).clone());
        for c_pos in 0..width - 1 {
            let v = cells.get(&(r_pos, c_pos)).copied().unwrap_or(Decimal::ZERO);
            let cell = Cell::Number(v.to_string());
            total_bytes = total_bytes
                .checked_add(cell_bytes(&cell))
                .filter(|&b| b <= limits.budget.max_bytes)
                .ok_or("pivot output byte limit exceeded")?;
            row.push(cell);
        }
        out_rows.push(row);
    }

    let mut out = Table::empty(schema, limits.budget)?;
    out.add_rows_with_work(out_rows, limits.budget, &mut work)?;
    Ok(out)
}
