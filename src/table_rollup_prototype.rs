//! Isolated, dependency-free safe-Rust prototype for deterministic multi-key
//! rollup summaries with explicit subtotal identity over immutable in-memory
//! [`vilok::table_prototype::Table`]s.
//!
//! # Model & Deterministic Behavior
//! - Given an explicit, ordered list of typed group keys `[k_0, k_1, ..., k_{m-1}]`,
//!   computes grouped aggregates at every prefix level `m` (detail), `m - 1`,
//!   ..., `1`, and `0` (grand total).
//! - **Explicit subtotal identity:** Every key position in a [`RollupRow`] is
//!   represented by [`RollupKeyCell::Value(Cell)`] for an active group key or
//!   [`RollupKeyCell::Subtotal`] for rolled-up suffix positions. An actual empty
//!   cell such as `Cell::Text("")` remains `RollupKeyCell::Value(Cell::Text(""))`
//!   and is never conflated with `RollupKeyCell::Subtotal`. Each row also carries
//!   `prefix_len` (`0` = grand total, `m` = detail) and `is_subtotal`.
//! - **Stable hierarchical ordering:** Groups at each prefix level are ordered by
//!   deterministic first-seen encounter order. Rows are emitted depth-first:
//!   detail rows under each prefix, immediately followed by that prefix's
//!   subtotal row, ending with the grand total (`prefix_len == 0`). For an empty
//!   input table, zero rows are emitted (no phantom subtotals).
//! - **Exact checked aggregates:** Supports `Count`, `Sum`, `Min`, and `Max` over
//!   exact scaled `i128` decimals (`checked_add`, `checked_mul`, `checked_pow`).
//!   Arithmetic overflow fails atomically with [`RollupError::ArithmeticOverflow`]
//!   without returning partial results.
//!
//! # Algorithmic Complexity
//! - Input validation: `O(R * C)` work via [`Table::validate_for_budget`].
//! - Prefix accumulation: `O(R * (M + 1) * (M + A) * log G)` where `R` = input
//!   rows, `M` = group key count, `A` = aggregate count, and `G` = distinct
//!   prefix groups (using [`BTreeMap`] for deterministic, hash-free lookups).
//! - Output emission & conservation: `O(G * (M + A))` time and memory.
//!
//! # Explicit Resource Limits & Failure Semantics
//! - Enforces [`TableBudget`] (`max_rows` on emitted rollup rows, `max_columns`,
//!   `max_bytes`, `max_cell_bytes`, `max_work`) cumulatively across input
//!   validation, prefix accumulation, and output assembly.
//! - Every error (invalid spec, type mismatch, invalid decimal, arithmetic
//!   overflow, or budget exhaustion) returns `Err(RollupError)` atomically with
//!   zero mutation to the input table and no partial results.
//!
//! # Remaining Limitations
//! - Proposal-only prototype: no public ViLok syntax, streaming execution, or
//!   external I/O.
//! - Exact scaled decimal arithmetic uses `i128` (up to ~38 significant decimal
//!   digits); values exceeding `i128` precision fail closed with
//!   [`RollupError::ArithmeticOverflow`].
//! - Reuses [`vilok::table_prototype`] types directly; exact decimal parsing is
//!   implemented locally because `table_prototype`'s internal parser is private.

#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::BTreeMap;

use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollupAggregate {
    Count {
        output_name: String,
    },
    Sum {
        source_column: String,
        output_name: String,
    },
    Min {
        source_column: String,
        output_name: String,
    },
    Max {
        source_column: String,
        output_name: String,
    },
}

impl RollupAggregate {
    fn output_name(&self) -> &str {
        match self {
            Self::Count { output_name }
            | Self::Sum { output_name, .. }
            | Self::Min { output_name, .. }
            | Self::Max { output_name, .. } => output_name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupSpec {
    pub group_keys: Vec<String>,
    pub aggregates: Vec<RollupAggregate>,
    pub budget: TableBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollupKeyCell {
    Value(Cell),
    Subtotal,
}

impl RollupKeyCell {
    fn byte_size(&self) -> usize {
        match self {
            Self::Value(Cell::Text(s) | Cell::Number(s)) => s.len(),
            Self::Value(Cell::Flag(_)) | Self::Subtotal => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupRow {
    /// Number of active prefix keys (`0` = grand total, `group_keys.len()` = detail group).
    pub prefix_len: usize,
    pub is_subtotal: bool,
    pub keys: Vec<RollupKeyCell>,
    pub aggregates: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollupTable {
    key_schema: Vec<Column>,
    aggregate_schema: Vec<Column>,
    rows: Vec<RollupRow>,
    work_used: usize,
    byte_size: usize,
}

impl RollupTable {
    pub fn key_schema(&self) -> &[Column] {
        &self.key_schema
    }

    pub fn aggregate_schema(&self) -> &[Column] {
        &self.aggregate_schema
    }

    pub fn rows(&self) -> &[RollupRow] {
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
pub enum RollupError {
    EmptyGroupKeys,
    EmptyAggregates,
    MissingColumn(String),
    DuplicateGroupKey(String),
    DuplicateOutputColumn(String),
    NonNumericAggregateColumn { column: String, actual: ColumnKind },
    InvalidNumber(String),
    ArithmeticOverflow(String),
    BudgetExceeded(String),
}

fn charge_work(work: &mut usize, units: usize, max_work: usize) -> Result<(), RollupError> {
    *work = work
        .checked_add(units)
        .ok_or_else(|| RollupError::BudgetExceeded("work budget overflow".to_string()))?;
    if *work > max_work {
        return Err(RollupError::BudgetExceeded(format!(
            "work {} exceeds limit {}",
            *work, max_work
        )));
    }
    Ok(())
}

/// Exact scaled base-10 decimal backed by `i128` (`value = mantissa * 10^-scale`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExactDecimal {
    mantissa: i128,
    scale: u32,
}

impl ExactDecimal {
    const ZERO: Self = Self {
        mantissa: 0,
        scale: 0,
    };

    fn parse(raw: &str) -> Result<Self, RollupError> {
        let s = raw.trim();
        if s.is_empty() {
            return Err(RollupError::InvalidNumber(format!(
                "invalid exact number {raw:?}"
            )));
        }
        let (negative, unsigned) = if let Some(rest) = s.strip_prefix('-') {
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
            return Err(RollupError::InvalidNumber(format!(
                "invalid exact number {raw:?}"
            )));
        }

        let frac_trimmed = frac_part.trim_end_matches('0');
        let scale = u32::try_from(frac_trimmed.len())
            .map_err(|_| RollupError::ArithmeticOverflow("decimal scale overflow".to_string()))?;

        let mut acc: i128 = 0;
        for b in int_part.bytes().chain(frac_trimmed.bytes()) {
            let digit = i128::from(b - b'0');
            acc = acc.checked_mul(10).ok_or_else(|| {
                RollupError::ArithmeticOverflow(format!("number overflow: {raw}"))
            })?;
            if negative {
                acc = acc.checked_sub(digit).ok_or_else(|| {
                    RollupError::ArithmeticOverflow(format!("number overflow: {raw}"))
                })?;
            } else {
                acc = acc.checked_add(digit).ok_or_else(|| {
                    RollupError::ArithmeticOverflow(format!("number overflow: {raw}"))
                })?;
            }
        }

        Ok(Self {
            mantissa: acc,
            scale: if acc == 0 { 0 } else { scale },
        })
    }

    fn align(self, other: Self) -> Result<(i128, i128, u32), RollupError> {
        let target_scale = self.scale.max(other.scale);
        let lhs = self.rescale(target_scale)?;
        let rhs = other.rescale(target_scale)?;
        Ok((lhs, rhs, target_scale))
    }

    fn rescale(self, target_scale: u32) -> Result<i128, RollupError> {
        let diff = target_scale - self.scale;
        if diff == 0 {
            return Ok(self.mantissa);
        }
        let factor = 10_i128
            .checked_pow(diff)
            .ok_or_else(|| RollupError::ArithmeticOverflow("decimal scale overflow".to_string()))?;
        self.mantissa
            .checked_mul(factor)
            .ok_or_else(|| RollupError::ArithmeticOverflow("decimal rescale overflow".to_string()))
    }

    fn checked_add(self, other: Self) -> Result<Self, RollupError> {
        let (lhs, rhs, scale) = self.align(other)?;
        let sum = lhs
            .checked_add(rhs)
            .ok_or_else(|| RollupError::ArithmeticOverflow("sum overflow".to_string()))?;
        Ok(Self {
            mantissa: sum,
            scale,
        }
        .normalized())
    }

    fn checked_cmp(self, other: Self) -> Result<Ordering, RollupError> {
        let (lhs, rhs, _) = self.align(other)?;
        Ok(lhs.cmp(&rhs))
    }

    fn normalized(mut self) -> Self {
        if self.mantissa == 0 {
            self.scale = 0;
            return self;
        }
        while self.scale > 0 && self.mantissa % 10 == 0 {
            self.mantissa /= 10;
            self.scale -= 1;
        }
        self
    }

    fn format_exact(self) -> String {
        let norm = self.normalized();
        if norm.scale == 0 {
            return norm.mantissa.to_string();
        }
        let negative = norm.mantissa < 0;
        let digits = norm.mantissa.unsigned_abs().to_string();
        let scale = norm.scale as usize;
        let sign = if negative { "-" } else { "" };
        if digits.len() <= scale {
            let zeros = "0".repeat(scale - digits.len());
            format!("{sign}0.{zeros}{digits}")
        } else {
            let split = digits.len() - scale;
            format!("{sign}{}.{}", &digits[..split], &digits[split..])
        }
    }
}

#[derive(Debug, Clone)]
enum AggState {
    Count(u64),
    Sum(ExactDecimal),
    Min(Option<ExactDecimal>),
    Max(Option<ExactDecimal>),
}

impl AggState {
    fn update_count(&mut self) -> Result<(), RollupError> {
        if let Self::Count(c) = self {
            *c = c
                .checked_add(1)
                .ok_or_else(|| RollupError::ArithmeticOverflow("count overflow".to_string()))?;
        }
        Ok(())
    }

    fn update_number(&mut self, val: ExactDecimal) -> Result<(), RollupError> {
        match self {
            Self::Count(_) => Ok(()),
            Self::Sum(acc) => {
                *acc = acc.checked_add(val)?;
                Ok(())
            }
            Self::Min(cur) => {
                match cur {
                    None => *cur = Some(val),
                    Some(existing) if val.checked_cmp(*existing)? == Ordering::Less => {
                        *cur = Some(val);
                    }
                    Some(_) => {}
                }
                Ok(())
            }
            Self::Max(cur) => {
                match cur {
                    None => *cur = Some(val),
                    Some(existing) if val.checked_cmp(*existing)? == Ordering::Greater => {
                        *cur = Some(val);
                    }
                    Some(_) => {}
                }
                Ok(())
            }
        }
    }

    fn to_cell(&self) -> Cell {
        match self {
            Self::Count(c) => Cell::Number(c.to_string()),
            Self::Sum(acc) => Cell::Number(acc.format_exact()),
            Self::Min(v) | Self::Max(v) => {
                Cell::Number(v.unwrap_or(ExactDecimal::ZERO).format_exact())
            }
        }
    }
}

fn canonical_key_token(cell: &Cell) -> Result<String, RollupError> {
    match cell {
        Cell::Text(s) => Ok(format!("T:{s}")),
        Cell::Number(n) => Ok(format!("N:{}", ExactDecimal::parse(n)?.format_exact())),
        Cell::Flag(b) => Ok(if *b {
            "F:true".to_string()
        } else {
            "F:false".to_string()
        }),
    }
}

fn resolve_col(table: &Table, name: &str) -> Result<(usize, ColumnKind), RollupError> {
    table
        .schema()
        .iter()
        .position(|c| c.name == name)
        .map(|idx| (idx, table.schema()[idx].kind))
        .ok_or_else(|| RollupError::MissingColumn(name.to_string()))
}

struct PrefixNode {
    /// Concrete `Cell` value for this node's key position (`None` at root).
    cell: Option<Cell>,
    /// Deterministic first-seen child order.
    child_order: Vec<String>,
    children: BTreeMap<String, PrefixNode>,
    agg_states: Vec<AggState>,
}

impl PrefixNode {
    fn new(cell: Option<Cell>, template: &[AggState]) -> Self {
        Self {
            cell,
            child_order: Vec::new(),
            children: BTreeMap::new(),
            agg_states: template.to_vec(),
        }
    }
}

fn cell_byte_size(cell: &Cell) -> usize {
    match cell {
        Cell::Text(s) | Cell::Number(s) => s.len(),
        Cell::Flag(_) => 1,
    }
}

/// Computes deterministic multi-key rollup summaries across all prefix levels of
/// `spec.group_keys`, ending with the grand total (`prefix_len == 0`).
pub fn rollup_table(table: &Table, spec: &RollupSpec) -> Result<RollupTable, RollupError> {
    if spec.group_keys.is_empty() {
        return Err(RollupError::EmptyGroupKeys);
    }
    if spec.aggregates.is_empty() {
        return Err(RollupError::EmptyAggregates);
    }

    let mut work = 0usize;
    table
        .validate_for_budget(spec.budget, &mut work)
        .map_err(RollupError::BudgetExceeded)?;

    let total_cols = spec
        .group_keys
        .len()
        .checked_add(spec.aggregates.len())
        .ok_or_else(|| RollupError::BudgetExceeded("output column count overflow".to_string()))?;
    if total_cols > spec.budget.max_columns {
        return Err(RollupError::BudgetExceeded(format!(
            "output column count {} exceeds limit {}",
            total_cols, spec.budget.max_columns
        )));
    }

    let mut key_schema = Vec::with_capacity(spec.group_keys.len());
    let mut key_indices = Vec::with_capacity(spec.group_keys.len());
    for gk in &spec.group_keys {
        if key_schema.iter().any(|c: &Column| c.name == *gk) {
            return Err(RollupError::DuplicateGroupKey(gk.clone()));
        }
        let (idx, kind) = resolve_col(table, gk)?;
        key_schema.push(Column {
            name: gk.clone(),
            kind,
        });
        key_indices.push(idx);
    }

    enum ResolvedAgg {
        Count,
        Sum(usize),
        Min(usize),
        Max(usize),
    }

    let mut aggregate_schema = Vec::with_capacity(spec.aggregates.len());
    let mut resolved_aggs = Vec::with_capacity(spec.aggregates.len());
    let mut agg_template = Vec::with_capacity(spec.aggregates.len());

    for agg in &spec.aggregates {
        let out_name = agg.output_name();
        if key_schema.iter().any(|c| c.name == out_name)
            || aggregate_schema.iter().any(|c: &Column| c.name == out_name)
        {
            return Err(RollupError::DuplicateOutputColumn(out_name.to_string()));
        }
        match agg {
            RollupAggregate::Count { output_name } => {
                aggregate_schema.push(Column {
                    name: output_name.clone(),
                    kind: ColumnKind::Number,
                });
                resolved_aggs.push(ResolvedAgg::Count);
                agg_template.push(AggState::Count(0));
            }
            RollupAggregate::Sum {
                source_column,
                output_name,
            } => {
                let (idx, kind) = resolve_col(table, source_column)?;
                if kind != ColumnKind::Number {
                    return Err(RollupError::NonNumericAggregateColumn {
                        column: source_column.clone(),
                        actual: kind,
                    });
                }
                aggregate_schema.push(Column {
                    name: output_name.clone(),
                    kind: ColumnKind::Number,
                });
                resolved_aggs.push(ResolvedAgg::Sum(idx));
                agg_template.push(AggState::Sum(ExactDecimal::ZERO));
            }
            RollupAggregate::Min {
                source_column,
                output_name,
            } => {
                let (idx, kind) = resolve_col(table, source_column)?;
                if kind != ColumnKind::Number {
                    return Err(RollupError::NonNumericAggregateColumn {
                        column: source_column.clone(),
                        actual: kind,
                    });
                }
                aggregate_schema.push(Column {
                    name: output_name.clone(),
                    kind: ColumnKind::Number,
                });
                resolved_aggs.push(ResolvedAgg::Min(idx));
                agg_template.push(AggState::Min(None));
            }
            RollupAggregate::Max {
                source_column,
                output_name,
            } => {
                let (idx, kind) = resolve_col(table, source_column)?;
                if kind != ColumnKind::Number {
                    return Err(RollupError::NonNumericAggregateColumn {
                        column: source_column.clone(),
                        actual: kind,
                    });
                }
                aggregate_schema.push(Column {
                    name: output_name.clone(),
                    kind: ColumnKind::Number,
                });
                resolved_aggs.push(ResolvedAgg::Max(idx));
                agg_template.push(AggState::Max(None));
            }
        }
    }

    if table.row_count() == 0 {
        return Ok(RollupTable {
            key_schema,
            aggregate_schema,
            rows: Vec::new(),
            work_used: work,
            byte_size: 0,
        });
    }

    let mut root = PrefixNode::new(None, &agg_template);

    for row in table.rows() {
        // Pre-parse aggregate numeric values once per row.
        let mut parsed_nums: Vec<Option<ExactDecimal>> = Vec::with_capacity(resolved_aggs.len());
        for ra in &resolved_aggs {
            match ra {
                ResolvedAgg::Count => parsed_nums.push(None),
                ResolvedAgg::Sum(idx) | ResolvedAgg::Min(idx) | ResolvedAgg::Max(idx) => {
                    let Cell::Number(raw) = &row[*idx] else {
                        return Err(RollupError::InvalidNumber(
                            "expected numeric cell for numeric aggregate".to_string(),
                        ));
                    };
                    parsed_nums.push(Some(ExactDecimal::parse(raw)?));
                }
            }
        }

        // Update root (grand total) and walk down the prefix trie.
        let mut node = &mut root;
        charge_work(&mut work, 1 + resolved_aggs.len(), spec.budget.max_work)?;
        for (state, maybe_num) in node.agg_states.iter_mut().zip(parsed_nums.iter()) {
            match maybe_num {
                None => state.update_count()?,
                Some(n) => state.update_number(*n)?,
            }
        }

        for &ki in &key_indices {
            charge_work(&mut work, 1 + resolved_aggs.len(), spec.budget.max_work)?;
            let cell = &row[ki];
            let token = canonical_key_token(cell)?;
            if !node.children.contains_key(&token) {
                node.child_order.push(token.clone());
                node.children.insert(
                    token.clone(),
                    PrefixNode::new(Some(cell.clone()), &agg_template),
                );
            }
            node = node
                .children
                .get_mut(&token)
                .expect("inserted child must exist");
            for (state, maybe_num) in node.agg_states.iter_mut().zip(parsed_nums.iter()) {
                match maybe_num {
                    None => state.update_count()?,
                    Some(n) => state.update_number(*n)?,
                }
            }
        }
    }

    // Emit rows depth-first: detail rows first, then parent subtotal, ending with grand total.
    let mut rows = Vec::new();
    let mut active_prefix: Vec<Cell> = Vec::with_capacity(spec.group_keys.len());
    let mut total_bytes = 0usize;

    fn emit_node(
        node: &PrefixNode,
        key_count: usize,
        active_prefix: &mut Vec<Cell>,
        rows: &mut Vec<RollupRow>,
        work: &mut usize,
        total_bytes: &mut usize,
        budget: TableBudget,
    ) -> Result<(), RollupError> {
        for token in &node.child_order {
            let child = &node.children[token];
            active_prefix.push(
                child
                    .cell
                    .clone()
                    .expect("non-root prefix node must hold a cell"),
            );
            emit_node(
                child,
                key_count,
                active_prefix,
                rows,
                work,
                total_bytes,
                budget,
            )?;
            active_prefix.pop();
        }

        charge_work(work, 1 + key_count + node.agg_states.len(), budget.max_work)?;
        if rows.len() >= budget.max_rows {
            return Err(RollupError::BudgetExceeded(format!(
                "rollup output row count {} exceeds limit {}",
                rows.len() + 1,
                budget.max_rows
            )));
        }

        let prefix_len = active_prefix.len();
        let mut keys = Vec::with_capacity(key_count);
        for c in active_prefix.iter() {
            let kc = RollupKeyCell::Value(c.clone());
            let sz = kc.byte_size();
            if sz > budget.max_cell_bytes {
                return Err(RollupError::BudgetExceeded(format!(
                    "cell size {} exceeds limit {}",
                    sz, budget.max_cell_bytes
                )));
            }
            *total_bytes = total_bytes
                .checked_add(sz)
                .ok_or_else(|| RollupError::BudgetExceeded("byte size overflow".to_string()))?;
            keys.push(kc);
        }
        for _ in prefix_len..key_count {
            let kc = RollupKeyCell::Subtotal;
            *total_bytes = total_bytes
                .checked_add(kc.byte_size())
                .ok_or_else(|| RollupError::BudgetExceeded("byte size overflow".to_string()))?;
            keys.push(kc);
        }

        let mut aggs = Vec::with_capacity(node.agg_states.len());
        for state in &node.agg_states {
            let cell = state.to_cell();
            let sz = cell_byte_size(&cell);
            if sz > budget.max_cell_bytes {
                return Err(RollupError::BudgetExceeded(format!(
                    "cell size {} exceeds limit {}",
                    sz, budget.max_cell_bytes
                )));
            }
            *total_bytes = total_bytes
                .checked_add(sz)
                .ok_or_else(|| RollupError::BudgetExceeded("byte size overflow".to_string()))?;
            aggs.push(cell);
        }

        if *total_bytes > budget.max_bytes {
            return Err(RollupError::BudgetExceeded(format!(
                "rollup byte size {} exceeds limit {}",
                *total_bytes, budget.max_bytes
            )));
        }

        rows.push(RollupRow {
            prefix_len,
            is_subtotal: prefix_len < key_count,
            keys,
            aggregates: aggs,
        });
        Ok(())
    }

    emit_node(
        &root,
        spec.group_keys.len(),
        &mut active_prefix,
        &mut rows,
        &mut work,
        &mut total_bytes,
        spec.budget,
    )?;

    Ok(RollupTable {
        key_schema,
        aggregate_schema,
        rows,
        work_used: work,
        byte_size: total_bytes,
    })
}
