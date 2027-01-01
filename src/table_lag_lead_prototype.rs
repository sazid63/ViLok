//! Isolated, bounded partitioned lag/lead projection prototype over typed tables (#470).
//!
//! # Model
//! Operates over an immutable [`vilok::table_prototype::Table`] without mutating it, introducing
//! new public ViLok syntax, or performing external I/O. Given a [`LagLeadSpec`] with:
//! - zero or more `partition_by` column names (empty means a single global partition),
//! - one or more `order_by` keys ([`OrderKey`] with [`SortDirection`]),
//! - one or more [`LagLeadColumn`] projections (`Lag(offset)` or `Lead(offset)`),
//! - a [`TableBudget`] bounding rows, columns, bytes, cell bytes, and total work,
//!
//! the prototype partitions row indices deterministically, sorts each partition using a
//! total order with stable tie-breaking by original input row index, and projects
//! neighboring cell values at `pos - offset` (Lag) or `pos + offset` (Lead) within the
//! same partition.
//!
//! # Deterministic Behavior & Tie-Breaking
//! - Interleaved partitions are grouped without reordering the output rows: the returned
//!   [`Table`] preserves the exact original input row order and original columns, appending
//!   `<output>_present` (`Flag`) and `<output>` (`source` column's kind) for each projection.
//! - Within each partition, rows are ordered by `order_by` keys (exact [`Decimal`] comparison
//!   for `Number`, lexicographical for `Text`, `false < true` for `Flag`). Ties in all
//!   `order_by` keys are broken stably by ascending original input row index (`0..n`).
//! - Out-of-partition offsets (e.g., `pos < offset` for `Lag`, `pos + offset >= partition_len`
//!   for `Lead`, or `offset >= partition_len`) never wrap around; they yield explicit
//!   absence (`None` in `LagLeadOutput::cells`, `Flag(false)` in `<output>_present`, and a
//!   kind-matched neutral placeholder in `<output>`). `offset == 0` yields the row's own cell.
//!
//! # Algorithmic Complexity & Resource Limits
//! - Input validation: `O(R * C)` work charged against `budget.max_work`.
//! - Partitioning & sorting: `O(R log R * K)` comparisons in the worst case, where `R` is row
//!   count and `K` is key count; every key extraction, comparison, and row materialization step
//!   charges `budget.max_work`.
//! - Output table schema, row count, byte size, and cell sizes are checked against `budget`.
//!
//! # Failure Semantics & Limitations
//! - Fails atomically with [`LagLeadError`] on empty `order_by`, empty `projections`, missing
//!   or duplicate columns, output schema name collisions, invalid numeric cells, or any
//!   `TableBudget` exhaustion.
//! - Prototype-only: `Table` cells do not have a built-in `Null` variant, so absence is
//!   encoded via both an explicit `<output>_present: Flag` column and `Option<Cell>` in
//!   [`LagLeadOutput::cells`].

#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::BTreeMap;

use vilok::decimal::Decimal;
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderKey {
    pub column: String,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetDirection {
    Lag(usize),
    Lead(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagLeadColumn {
    pub source: String,
    pub output: String,
    pub direction: OffsetDirection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagLeadSpec {
    pub partition_by: Vec<String>,
    pub order_by: Vec<OrderKey>,
    pub projections: Vec<LagLeadColumn>,
    pub budget: TableBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LagLeadError {
    EmptyOrderBy,
    EmptyProjections,
    MissingColumn(String),
    DuplicateColumn(String),
    OutputColumnConflict(String),
    InvalidNumber(String),
    TableLimit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagLeadOutput {
    /// Output table preserving original row order and original columns, followed by
    /// `<output>_present` (`Flag`) and `<output>` (`source` kind) for each projection.
    pub table: Table,
    /// Per-row, per-projection exact optional cell (`None` when offset is out of partition).
    pub cells: Vec<Vec<Option<Cell>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum SortKeyValue {
    Text(String),
    Number(Decimal),
    Flag(bool),
}

fn charge_work(work: &mut usize, budget: TableBudget, units: usize) -> Result<(), LagLeadError> {
    *work = work
        .checked_add(units)
        .filter(|total| *total <= budget.max_work)
        .ok_or_else(|| {
            LagLeadError::TableLimit(format!("work limit {} exceeded", budget.max_work))
        })?;
    Ok(())
}

fn find_column(table: &Table, name: &str) -> Result<usize, LagLeadError> {
    table
        .schema()
        .iter()
        .position(|col| col.name == name)
        .ok_or_else(|| LagLeadError::MissingColumn(name.to_string()))
}

fn to_sort_key(cell: &Cell) -> Result<SortKeyValue, LagLeadError> {
    match cell {
        Cell::Text(s) => Ok(SortKeyValue::Text(s.clone())),
        Cell::Flag(b) => Ok(SortKeyValue::Flag(*b)),
        Cell::Number(s) => Decimal::parse(s)
            .map(SortKeyValue::Number)
            .map_err(|_| LagLeadError::InvalidNumber(s.clone())),
    }
}

fn neutral_placeholder(kind: ColumnKind) -> Cell {
    match kind {
        ColumnKind::Text => Cell::Text(String::new()),
        ColumnKind::Number => Cell::Number("0".to_string()),
        ColumnKind::Flag => Cell::Flag(false),
    }
}

fn compare_rows(
    row_a: usize,
    row_b: usize,
    order_keys: &[(Vec<SortKeyValue>, SortDirection)],
    work: &mut usize,
    budget: TableBudget,
) -> Result<Ordering, LagLeadError> {
    for (values, dir) in order_keys {
        charge_work(work, budget, 1)?;
        let cmp = values[row_a].cmp(&values[row_b]);
        if cmp != Ordering::Equal {
            return Ok(match dir {
                SortDirection::Ascending => cmp,
                SortDirection::Descending => cmp.reverse(),
            });
        }
    }
    Ok(row_a.cmp(&row_b))
}

fn sort_partition(
    indices: &mut [usize],
    order_keys: &[(Vec<SortKeyValue>, SortDirection)],
    work: &mut usize,
    budget: TableBudget,
) -> Result<(), LagLeadError> {
    // Insertion/merge hybrid or bottom-up merge sort so we can propagate work-budget errors cleanly.
    let len = indices.len();
    if len <= 1 {
        return Ok(());
    }
    let mut scratch = Vec::new();
    scratch
        .try_reserve_exact(len)
        .map_err(|_| LagLeadError::TableLimit("partition sort allocation failed".to_string()))?;
    scratch.resize(len, 0);

    let mut width = 1usize;
    while width < len {
        let mut start = 0usize;
        while start < len {
            let mid = start.saturating_add(width).min(len);
            let end = start.saturating_add(width * 2).min(len);
            let mut left = start;
            let mut right = mid;
            let mut out = start;
            while left < mid && right < end {
                let ord = compare_rows(indices[left], indices[right], order_keys, work, budget)?;
                if ord != Ordering::Greater {
                    scratch[out] = indices[left];
                    left += 1;
                } else {
                    scratch[out] = indices[right];
                    right += 1;
                }
                out += 1;
            }
            while left < mid {
                scratch[out] = indices[left];
                left += 1;
                out += 1;
            }
            while right < end {
                scratch[out] = indices[right];
                right += 1;
                out += 1;
            }
            start = end;
        }
        indices.copy_from_slice(&scratch);
        width = width.saturating_mul(2);
    }
    Ok(())
}

/// Computes partitioned lag/lead projections over an immutable [`Table`].
pub fn project_lag_lead(table: &Table, spec: &LagLeadSpec) -> Result<LagLeadOutput, LagLeadError> {
    if spec.order_by.is_empty() {
        return Err(LagLeadError::EmptyOrderBy);
    }
    if spec.projections.is_empty() {
        return Err(LagLeadError::EmptyProjections);
    }

    let mut work = 0usize;
    table
        .validate_for_budget(spec.budget, &mut work)
        .map_err(LagLeadError::TableLimit)?;

    let mut part_indices = Vec::with_capacity(spec.partition_by.len());
    for col_name in &spec.partition_by {
        let idx = find_column(table, col_name)?;
        if part_indices.contains(&idx) {
            return Err(LagLeadError::DuplicateColumn(col_name.clone()));
        }
        part_indices.push(idx);
    }

    let mut order_col_indices = Vec::with_capacity(spec.order_by.len());
    for key in &spec.order_by {
        let idx = find_column(table, &key.column)?;
        if order_col_indices.contains(&idx) {
            return Err(LagLeadError::DuplicateColumn(key.column.clone()));
        }
        order_col_indices.push(idx);
    }

    let mut out_schema = table.schema().to_vec();
    let mut proj_sources = Vec::with_capacity(spec.projections.len());
    for proj in &spec.projections {
        let src_idx = find_column(table, &proj.source)?;
        let present_name = format!("{}_present", proj.output);
        if out_schema
            .iter()
            .any(|c| c.name == proj.output || c.name == present_name)
        {
            return Err(LagLeadError::OutputColumnConflict(proj.output.clone()));
        }
        out_schema.push(Column {
            name: present_name,
            kind: ColumnKind::Flag,
        });
        out_schema.push(Column {
            name: proj.output.clone(),
            kind: table.schema()[src_idx].kind,
        });
        proj_sources.push((src_idx, table.schema()[src_idx].kind, proj.direction));
    }

    if out_schema.len() > spec.budget.max_columns {
        return Err(LagLeadError::TableLimit(format!(
            "output column count {} exceeds limit {}",
            out_schema.len(),
            spec.budget.max_columns
        )));
    }

    let row_count = table.row_count();
    let mut out_table = Table::empty(out_schema, spec.budget).map_err(LagLeadError::TableLimit)?;
    if row_count == 0 {
        return Ok(LagLeadOutput {
            table: out_table,
            cells: Vec::new(),
        });
    }

    let mut order_keys = Vec::with_capacity(spec.order_by.len());
    for (key_pos, &col_idx) in order_col_indices.iter().enumerate() {
        let mut vals = Vec::new();
        vals.try_reserve_exact(row_count)
            .map_err(|_| LagLeadError::TableLimit("order key allocation failed".to_string()))?;
        for row in table.rows() {
            charge_work(&mut work, spec.budget, 1)?;
            vals.push(to_sort_key(&row[col_idx])?);
        }
        order_keys.push((vals, spec.order_by[key_pos].direction));
    }

    let mut partitions: BTreeMap<Vec<SortKeyValue>, Vec<usize>> = BTreeMap::new();
    for (row_idx, row) in table.rows().iter().enumerate() {
        charge_work(&mut work, spec.budget, part_indices.len().max(1))?;
        let mut pkey = Vec::with_capacity(part_indices.len());
        for &p_idx in &part_indices {
            pkey.push(to_sort_key(&row[p_idx])?);
        }
        partitions.entry(pkey).or_default().push(row_idx);
    }

    let mut opt_cells: Vec<Vec<Option<Cell>>> = vec![vec![None; proj_sources.len()]; row_count];
    for mut part_rows in partitions.into_values() {
        sort_partition(&mut part_rows, &order_keys, &mut work, spec.budget)?;
        let plen = part_rows.len();
        for (pos, &row_idx) in part_rows.iter().enumerate() {
            for (proj_idx, &(src_idx, _, direction)) in proj_sources.iter().enumerate() {
                charge_work(&mut work, spec.budget, 1)?;
                let neighbor_pos = match direction {
                    OffsetDirection::Lag(offset) => pos.checked_sub(offset),
                    OffsetDirection::Lead(offset) => {
                        pos.checked_add(offset).filter(|&target| target < plen)
                    }
                };
                opt_cells[row_idx][proj_idx] =
                    neighbor_pos.map(|npos| table.rows()[part_rows[npos]][src_idx].clone());
            }
        }
    }

    let mut out_rows = Vec::new();
    out_rows
        .try_reserve_exact(row_count)
        .map_err(|_| LagLeadError::TableLimit("output row allocation failed".to_string()))?;
    for (row_idx, row) in table.rows().iter().enumerate() {
        let mut new_row = Vec::with_capacity(row.len() + proj_sources.len() * 2);
        new_row.extend(row.iter().cloned());
        for (proj_idx, &(_, kind, _)) in proj_sources.iter().enumerate() {
            match &opt_cells[row_idx][proj_idx] {
                Some(cell) => {
                    new_row.push(Cell::Flag(true));
                    new_row.push(cell.clone());
                }
                None => {
                    new_row.push(Cell::Flag(false));
                    new_row.push(neutral_placeholder(kind));
                }
            }
        }
        out_rows.push(new_row);
    }

    out_table
        .add_rows_with_work(out_rows, spec.budget, &mut work)
        .map_err(LagLeadError::TableLimit)?;

    Ok(LagLeadOutput {
        table: out_table,
        cells: opt_cells,
    })
}
