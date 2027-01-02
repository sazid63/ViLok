//! Isolated, dependency-free safe-Rust prototype for stable partitioned lag and
//! lead projections over immutable in-memory [`vilok::table_prototype::Table`]s.
//!
//! # Model & Deterministic Behavior
//! - Rows are grouped into partitions by exact tuple equality on `partition_by`
//!   columns (an empty `partition_by` treats the entire table as one partition).
//!   Partitions are visited in deterministic first-seen order.
//! - Within each partition, rows are ordered by `order_by` keys (`Asc` or `Desc`)
//!   with exact decimal numeric comparison for [`Cell::Number`], lexicographic
//!   UTF-8 ordering for [`Cell::Text`], and `false < true` for [`Cell::Flag`].
//! - **Stable tie rule:** Ties on all `order_by` keys are broken deterministically
//!   by the row's original 1-based position (`source_row`), guaranteeing identical
//!   results across platforms and runs.
//! - **Explicit absence & no wraparound:** Each [`WindowProjection`] reads either
//!   `Lag { offset }` (looking backward `pos - offset`) or `Lead { offset }`
//!   (looking forward `pos + offset`) strictly inside the same partition.
//!   Out-of-partition offsets produce [`ProjectedCell::Absent`] (never wrapping
//!   around and never conflating absence with `""` or `"0"`). An offset of `0`
//!   projects the row's own value as [`ProjectedCell::Present`].
//! - **Row identity & schema:** Output rows are emitted in original 1-based row
//!   order with explicit `source_row`, `partition_rank` (1-based within the
//!   ordered partition), and a fixed typed `schema` retaining every selected
//!   column and projected lag/lead column.
//!
//! # Algorithmic Complexity
//! - Input validation: `O(R * C)` work charged through
//!   [`Table::validate_for_budget`].
//! - Partitioning + intra-partition sorting: `O(R * K + R log R)` time and
//!   `O(R)` auxiliary index memory (`R` = rows, `K` = key columns).
//! - Offset projection & byte accounting: `O(R * O)` time (`O` = output columns).
//!
//! # Explicit Resource Limits & Failure Semantics
//! - Enforces [`TableBudget`] (`max_rows`, `max_columns`, `max_bytes`,
//!   `max_cell_bytes`, `max_work`) cumulatively across validation, partitioning,
//!   sorting comparisons, and output assembly.
//! - Fails atomically with [`LagLeadError`] without mutating the input table or
//!   returning partial results.
//!
//! # Remaining Limitations
//! - Proposal-only prototype: no public ViLok surface syntax, streaming execution,
//!   or external I/O.
//! - Reuses [`vilok::table_prototype`] types (`Table`, `Column`, `ColumnKind`,
//!   `Cell`, `TableBudget`). Exact decimal comparison is implemented locally
//!   because `table_prototype`'s internal decimal parser is private.

#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::BTreeMap;

use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderKey {
    pub column: String,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetDirection {
    Lag,
    Lead,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowProjection {
    pub source_column: String,
    pub output_name: String,
    pub direction: OffsetDirection,
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagLeadSpec {
    pub partition_by: Vec<String>,
    pub order_by: Vec<OrderKey>,
    pub retain_columns: Vec<String>,
    pub projections: Vec<WindowProjection>,
    pub budget: TableBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectedCell {
    Present(Cell),
    Absent,
}

impl ProjectedCell {
    fn byte_size(&self) -> usize {
        match self {
            Self::Present(Cell::Text(s) | Cell::Number(s)) => s.len(),
            Self::Present(Cell::Flag(_)) | Self::Absent => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedRow {
    /// Original 1-based row position in the input table.
    pub source_row: usize,
    /// 1-based position of this row within its ordered partition.
    pub partition_rank: usize,
    pub cells: Vec<ProjectedCell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagLeadTable {
    schema: Vec<Column>,
    rows: Vec<ProjectedRow>,
    work_used: usize,
    byte_size: usize,
}

impl LagLeadTable {
    pub fn schema(&self) -> &[Column] {
        &self.schema
    }

    pub fn rows(&self) -> &[ProjectedRow] {
        &self.rows
    }

    pub fn work_used(&self) -> usize {
        self.work_used
    }

    pub fn byte_size(&self) -> usize {
        self.byte_size
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LagLeadError {
    MissingColumn(String),
    DuplicateOutputColumn(String),
    EmptyOrderBy,
    EmptyProjections,
    InvalidNumber(String),
    BudgetExceeded(String),
}

fn charge_work(work: &mut usize, units: usize, max_work: usize) -> Result<(), LagLeadError> {
    *work = work
        .checked_add(units)
        .ok_or_else(|| LagLeadError::BudgetExceeded("work budget overflow".to_string()))?;
    if *work > max_work {
        return Err(LagLeadError::BudgetExceeded(format!(
            "work {} exceeds limit {}",
            *work, max_work
        )));
    }
    Ok(())
}

/// Canonical comparable key for exact-decimal, text, and flag cells.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SortKeyValue {
    Text(String),
    Number(ParsedDecimal),
    Flag(bool),
}

impl Ord for SortKeyValue {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => a.cmp(b),
            (Self::Flag(a), Self::Flag(b)) => a.cmp(b),
            (Self::Text(_), _) => Ordering::Less,
            (Self::Number(_), Self::Text(_)) => Ordering::Greater,
            (Self::Number(_), Self::Flag(_)) => Ordering::Less,
            (Self::Flag(_), _) => Ordering::Greater,
        }
    }
}

impl PartialOrd for SortKeyValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Normalized exact decimal representation supporting arbitrary-precision
/// numeric comparison without floating-point rounding.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedDecimal {
    negative: bool,
    int_digits: String,
    frac_digits: String,
}

impl ParsedDecimal {
    fn parse(raw: &str) -> Result<Self, LagLeadError> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(LagLeadError::InvalidNumber(format!(
                "invalid exact number {raw:?}"
            )));
        }
        let (neg_sign, unsigned) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        let mut parts = unsigned.split('.');
        let int_part = parts.next().unwrap_or("");
        let frac_part = parts.next().unwrap_or("");
        if parts.next().is_some()
            || int_part.is_empty()
            || !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(LagLeadError::InvalidNumber(format!(
                "invalid exact number {raw:?}"
            )));
        }
        let trimmed_int = int_part.trim_start_matches('0');
        let trimmed_frac = frac_part.trim_end_matches('0');
        let is_zero = trimmed_int.is_empty() && trimmed_frac.is_empty();
        Ok(Self {
            negative: neg_sign && !is_zero,
            int_digits: if trimmed_int.is_empty() {
                "0".to_string()
            } else {
                trimmed_int.to_string()
            },
            frac_digits: trimmed_frac.to_string(),
        })
    }

    fn cmp_magnitude(&self, other: &Self) -> Ordering {
        self.int_digits
            .len()
            .cmp(&other.int_digits.len())
            .then_with(|| self.int_digits.cmp(&other.int_digits))
            .then_with(|| self.frac_digits.cmp(&other.frac_digits))
    }
}

impl Ord for ParsedDecimal {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.cmp_magnitude(other),
            (true, true) => other.cmp_magnitude(self),
        }
    }
}

impl PartialOrd for ParsedDecimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn cell_to_sort_key(cell: &Cell) -> Result<SortKeyValue, LagLeadError> {
    match cell {
        Cell::Text(s) => Ok(SortKeyValue::Text(s.clone())),
        Cell::Number(n) => Ok(SortKeyValue::Number(ParsedDecimal::parse(n)?)),
        Cell::Flag(b) => Ok(SortKeyValue::Flag(*b)),
    }
}

fn resolve_column(table: &Table, name: &str) -> Result<usize, LagLeadError> {
    table
        .schema()
        .iter()
        .position(|c| c.name == name)
        .ok_or_else(|| LagLeadError::MissingColumn(name.to_string()))
}

/// Computes stable partitioned lag/lead projections over `table` according to `spec`.
pub fn project_lag_lead(table: &Table, spec: &LagLeadSpec) -> Result<LagLeadTable, LagLeadError> {
    if spec.order_by.is_empty() {
        return Err(LagLeadError::EmptyOrderBy);
    }
    if spec.projections.is_empty() {
        return Err(LagLeadError::EmptyProjections);
    }

    let mut work = 0usize;
    table
        .validate_for_budget(spec.budget, &mut work)
        .map_err(LagLeadError::BudgetExceeded)?;

    let out_col_count = spec
        .retain_columns
        .len()
        .checked_add(spec.projections.len())
        .ok_or_else(|| LagLeadError::BudgetExceeded("output column count overflow".to_string()))?;
    if out_col_count > spec.budget.max_columns {
        return Err(LagLeadError::BudgetExceeded(format!(
            "output column count {} exceeds limit {}",
            out_col_count, spec.budget.max_columns
        )));
    }
    if table.row_count() > spec.budget.max_rows {
        return Err(LagLeadError::BudgetExceeded(format!(
            "row count {} exceeds limit {}",
            table.row_count(),
            spec.budget.max_rows
        )));
    }

    let part_indices: Vec<usize> = spec
        .partition_by
        .iter()
        .map(|name| resolve_column(table, name))
        .collect::<Result<_, _>>()?;

    let order_indices: Vec<(usize, SortDirection)> = spec
        .order_by
        .iter()
        .map(|k| Ok((resolve_column(table, &k.column)?, k.direction)))
        .collect::<Result<_, _>>()?;

    let mut out_schema: Vec<Column> = Vec::with_capacity(out_col_count);
    let mut retain_indices: Vec<usize> = Vec::with_capacity(spec.retain_columns.len());
    for col_name in &spec.retain_columns {
        let idx = resolve_column(table, col_name)?;
        if out_schema.iter().any(|c| c.name == *col_name) {
            return Err(LagLeadError::DuplicateOutputColumn(col_name.clone()));
        }
        out_schema.push(table.schema()[idx].clone());
        retain_indices.push(idx);
    }

    struct ResolvedProjection {
        src_idx: usize,
        direction: OffsetDirection,
        offset: usize,
    }
    let mut resolved_projs = Vec::with_capacity(spec.projections.len());
    for proj in &spec.projections {
        let src_idx = resolve_column(table, &proj.source_column)?;
        if out_schema.iter().any(|c| c.name == proj.output_name) {
            return Err(LagLeadError::DuplicateOutputColumn(
                proj.output_name.clone(),
            ));
        }
        let kind: ColumnKind = table.schema()[src_idx].kind;
        out_schema.push(Column {
            name: proj.output_name.clone(),
            kind,
        });
        resolved_projs.push(ResolvedProjection {
            src_idx,
            direction: proj.direction,
            offset: proj.offset,
        });
    }

    let row_count = table.row_count();
    if row_count == 0 {
        return Ok(LagLeadTable {
            schema: out_schema,
            rows: Vec::new(),
            work_used: work,
            byte_size: 0,
        });
    }

    // Group row indices into partitions while preserving first-seen partition order.
    let mut partition_map: BTreeMap<Vec<SortKeyValue>, usize> = BTreeMap::new();
    let mut partitions: Vec<Vec<usize>> = Vec::new();
    let mut sort_keys_per_row: Vec<Vec<SortKeyValue>> = Vec::with_capacity(row_count);

    for (row_idx, row) in table.rows().iter().enumerate() {
        charge_work(
            &mut work,
            1 + part_indices.len() + order_indices.len(),
            spec.budget.max_work,
        )?;
        let mut pkey = Vec::with_capacity(part_indices.len());
        for &pi in &part_indices {
            pkey.push(cell_to_sort_key(&row[pi])?);
        }
        let mut okey = Vec::with_capacity(order_indices.len());
        for &(oi, _) in &order_indices {
            okey.push(cell_to_sort_key(&row[oi])?);
        }
        sort_keys_per_row.push(okey);

        if let Some(&pid) = partition_map.get(&pkey) {
            partitions[pid].push(row_idx);
        } else {
            let pid = partitions.len();
            partition_map.insert(pkey, pid);
            partitions.push(vec![row_idx]);
        }
    }

    // Sort each partition stably using order_by keys + original row_idx tie-breaker.
    let mut output_slots: Vec<Option<ProjectedRow>> = vec![None; row_count];
    let mut total_bytes = 0usize;

    for mut member_rows in partitions {
        let sort_charge = member_rows.len().max(1);
        charge_work(&mut work, sort_charge, spec.budget.max_work)?;

        member_rows.sort_by(|&a, &b| {
            for (k_pos, &(_, dir)) in order_indices.iter().enumerate() {
                let cmp = sort_keys_per_row[a][k_pos].cmp(&sort_keys_per_row[b][k_pos]);
                let directed = match dir {
                    SortDirection::Asc => cmp,
                    SortDirection::Desc => cmp.reverse(),
                };
                if directed != Ordering::Equal {
                    return directed;
                }
            }
            a.cmp(&b)
        });

        let part_len = member_rows.len();
        for (pos, &row_idx) in member_rows.iter().enumerate() {
            let src_row = &table.rows()[row_idx];
            let mut cells = Vec::with_capacity(out_col_count);

            for &r_idx in &retain_indices {
                charge_work(&mut work, 1, spec.budget.max_work)?;
                let cell = ProjectedCell::Present(src_row[r_idx].clone());
                let cbytes = cell.byte_size();
                if cbytes > spec.budget.max_cell_bytes {
                    return Err(LagLeadError::BudgetExceeded(format!(
                        "cell size {} exceeds limit {}",
                        cbytes, spec.budget.max_cell_bytes
                    )));
                }
                total_bytes = total_bytes.checked_add(cbytes).ok_or_else(|| {
                    LagLeadError::BudgetExceeded("byte size overflow".to_string())
                })?;
                if total_bytes > spec.budget.max_bytes {
                    return Err(LagLeadError::BudgetExceeded(format!(
                        "table byte size {} exceeds limit {}",
                        total_bytes, spec.budget.max_bytes
                    )));
                }
                cells.push(cell);
            }

            for proj in &resolved_projs {
                charge_work(&mut work, 1, spec.budget.max_work)?;
                let neighbor_idx = match proj.direction {
                    OffsetDirection::Lag => pos.checked_sub(proj.offset).map(|p| member_rows[p]),
                    OffsetDirection::Lead => pos
                        .checked_add(proj.offset)
                        .filter(|&p| p < part_len)
                        .map(|p| member_rows[p]),
                };
                let cell = match neighbor_idx {
                    Some(n_row_idx) => {
                        ProjectedCell::Present(table.rows()[n_row_idx][proj.src_idx].clone())
                    }
                    None => ProjectedCell::Absent,
                };
                let cbytes = cell.byte_size();
                if cbytes > spec.budget.max_cell_bytes {
                    return Err(LagLeadError::BudgetExceeded(format!(
                        "cell size {} exceeds limit {}",
                        cbytes, spec.budget.max_cell_bytes
                    )));
                }
                total_bytes = total_bytes.checked_add(cbytes).ok_or_else(|| {
                    LagLeadError::BudgetExceeded("byte size overflow".to_string())
                })?;
                if total_bytes > spec.budget.max_bytes {
                    return Err(LagLeadError::BudgetExceeded(format!(
                        "table byte size {} exceeds limit {}",
                        total_bytes, spec.budget.max_bytes
                    )));
                }
                cells.push(cell);
            }

            output_slots[row_idx] = Some(ProjectedRow {
                source_row: row_idx + 1,
                partition_rank: pos + 1,
                cells,
            });
        }
    }

    let rows: Vec<ProjectedRow> = output_slots
        .into_iter()
        .map(|slot| slot.expect("every input row is assigned to exactly one partition"))
        .collect();

    Ok(LagLeadTable {
        schema: out_schema,
        rows,
        work_used: work,
        byte_size: total_bytes,
    })
}
