//! Isolated, bounded cross-table constraint validation report prototype (#469).
//!
//! # Model
//! Validates declared unique composite keys ([`UniqueKeySpec`]) and foreign-key reference
//! relationships ([`ForeignKeySpec`]) across two immutable in-memory [`Table`] values
//! (`child` and `parent`), returning a deterministic [`ConstraintReport`] with row-specific
//! [`ConstraintIssue`] entries. No external databases, mutation, host I/O, or new ViLok syntax.
//!
//! # Deterministic Behavior
//! - Schema & compatibility checks run first: empty key lists, duplicate columns within a key,
//!   missing columns, arity mismatches, and incompatible [`ColumnKind`] pairs fail immediately
//!   with [`ConstraintError`].
//! - Unique keys are checked in specification order, scanning rows in `1..=row_count` order.
//!   Numeric cells are canonicalized via [`Decimal::parse`] so `1` and `1.0` match as equal.
//! - Foreign keys are checked in specification order, building the parent key set then scanning
//!   child rows in `1..=row_count` order.
//! - Issues are categorized into [`IssueKind::DuplicateKey`], [`IssueKind::UnmatchedReference`],
//!   and [`IssueKind::InvalidValue`].
//! - When `max_issues` or `max_report_bytes` is reached, reporting stops deterministically with
//!   `truncated = true`.
//!
//! # Algorithmic Complexity & Resource Limits
//! - `O((R_parent + R_child) * log(R_parent + R_child) * K)` across `K` key columns.
//! - Every table validation step, key extraction, map/set lookup, and issue emission charges
//!   `limits.table_budget.max_work`; exceeding it returns [`ConstraintError::BudgetExhausted`].
//!
//! # Failure Semantics & Limitations
//! - Structural/schema errors and work-budget exhaustion return `Err(ConstraintError)`.
//! - Data-level violations (duplicates, unmatched references, invalid key cell values) are
//!   collected into `Ok(ConstraintReport)` with `valid = issues.is_empty()`.
//! - Prototype-only: `Cell` has no `Null` variant, so all key columns are treated as required.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use vilok::decimal::Decimal;
use vilok::table_prototype::{Cell, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableRole {
    Child,
    Parent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueKeySpec {
    pub name: String,
    pub table: TableRole,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKeySpec {
    pub name: String,
    pub child_columns: Vec<String>,
    pub parent_columns: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportLimits {
    pub table_budget: TableBudget,
    pub max_issues: usize,
    pub max_report_bytes: usize,
}

impl Default for ReportLimits {
    fn default() -> Self {
        Self {
            table_budget: TableBudget::default(),
            max_issues: 128,
            max_report_bytes: 16_384,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueKind {
    DuplicateKey { first_row: usize },
    UnmatchedReference,
    InvalidValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintIssue {
    pub constraint: String,
    pub table: TableRole,
    /// 1-based row number.
    pub row: usize,
    pub kind: IssueKind,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintReport {
    pub valid: bool,
    pub issues: Vec<ConstraintIssue>,
    pub truncated: bool,
    pub report_bytes: usize,
    pub work_used: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintError {
    EmptyKeyColumns(String),
    DuplicateKeyColumn {
        constraint: String,
        column: String,
    },
    MissingColumn {
        constraint: String,
        table: TableRole,
        column: String,
    },
    ArityMismatch {
        constraint: String,
        child_len: usize,
        parent_len: usize,
    },
    KindMismatch {
        constraint: String,
        child_column: String,
        child_kind: ColumnKind,
        parent_column: String,
        parent_kind: ColumnKind,
    },
    BudgetExhausted(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum KeyAtom {
    Text(String),
    Number(Decimal),
    Flag(bool),
}

fn charge_work(work: &mut usize, max_work: usize, units: usize) -> Result<(), ConstraintError> {
    *work = work
        .checked_add(units)
        .filter(|total| *total <= max_work)
        .ok_or_else(|| {
            ConstraintError::BudgetExhausted(format!("work limit {max_work} exceeded"))
        })?;
    Ok(())
}

fn resolve_columns(
    table: &Table,
    role: TableRole,
    constraint: &str,
    columns: &[String],
) -> Result<Vec<(usize, ColumnKind)>, ConstraintError> {
    if columns.is_empty() {
        return Err(ConstraintError::EmptyKeyColumns(constraint.to_string()));
    }
    let mut resolved = Vec::with_capacity(columns.len());
    let mut seen = BTreeSet::new();
    for col_name in columns {
        if !seen.insert(col_name.as_str()) {
            return Err(ConstraintError::DuplicateKeyColumn {
                constraint: constraint.to_string(),
                column: col_name.clone(),
            });
        }
        let pos = table
            .schema()
            .iter()
            .position(|c| c.name == *col_name)
            .ok_or_else(|| ConstraintError::MissingColumn {
                constraint: constraint.to_string(),
                table: role,
                column: col_name.clone(),
            })?;
        resolved.push((pos, table.schema()[pos].kind));
    }
    Ok(resolved)
}

fn extract_key(
    row: &[Cell],
    col_indices: &[(usize, ColumnKind)],
    work: &mut usize,
    max_work: usize,
) -> Result<Result<Vec<KeyAtom>, String>, ConstraintError> {
    let mut key = Vec::with_capacity(col_indices.len());
    for &(idx, _) in col_indices {
        charge_work(work, max_work, 1)?;
        match &row[idx] {
            Cell::Text(s) => key.push(KeyAtom::Text(s.clone())),
            Cell::Flag(b) => key.push(KeyAtom::Flag(*b)),
            Cell::Number(s) => match Decimal::parse(s) {
                Ok(d) => key.push(KeyAtom::Number(d)),
                Err(_) => return Ok(Err(format!("invalid numeric key value {s:?}"))),
            },
        }
    }
    Ok(Ok(key))
}

fn push_issue(
    issues: &mut Vec<ConstraintIssue>,
    report_bytes: &mut usize,
    truncated: &mut bool,
    limits: ReportLimits,
    issue: ConstraintIssue,
) -> bool {
    let issue_bytes = issue.constraint.len() + issue.message.len() + 16;
    if issues.len() >= limits.max_issues
        || report_bytes.saturating_add(issue_bytes) > limits.max_report_bytes
    {
        *truncated = true;
        return false;
    }
    *report_bytes += issue_bytes;
    issues.push(issue);
    true
}

/// Validates unique and foreign-key constraints across immutable `child` and `parent` tables.
pub fn validate_constraints(
    child: &Table,
    parent: &Table,
    unique_keys: &[UniqueKeySpec],
    foreign_keys: &[ForeignKeySpec],
    limits: ReportLimits,
) -> Result<ConstraintReport, ConstraintError> {
    let mut work = 0usize;
    let max_work = limits.table_budget.max_work;

    child
        .validate_for_budget(limits.table_budget, &mut work)
        .map_err(ConstraintError::BudgetExhausted)?;
    parent
        .validate_for_budget(limits.table_budget, &mut work)
        .map_err(ConstraintError::BudgetExhausted)?;

    // Phase 1: validate all schemas & column kinds upfront.
    let mut resolved_uniques = Vec::with_capacity(unique_keys.len());
    for uk in unique_keys {
        let target = match uk.table {
            TableRole::Child => child,
            TableRole::Parent => parent,
        };
        let cols = resolve_columns(target, uk.table, &uk.name, &uk.columns)?;
        resolved_uniques.push((uk, cols));
    }

    let mut resolved_fks = Vec::with_capacity(foreign_keys.len());
    for fk in foreign_keys {
        let child_cols = resolve_columns(child, TableRole::Child, &fk.name, &fk.child_columns)?;
        let parent_cols = resolve_columns(parent, TableRole::Parent, &fk.name, &fk.parent_columns)?;
        if child_cols.len() != parent_cols.len() {
            return Err(ConstraintError::ArityMismatch {
                constraint: fk.name.clone(),
                child_len: child_cols.len(),
                parent_len: parent_cols.len(),
            });
        }
        for (i, (&(_, c_kind), &(_, p_kind))) in
            child_cols.iter().zip(parent_cols.iter()).enumerate()
        {
            if c_kind != p_kind {
                return Err(ConstraintError::KindMismatch {
                    constraint: fk.name.clone(),
                    child_column: fk.child_columns[i].clone(),
                    child_kind: c_kind,
                    parent_column: fk.parent_columns[i].clone(),
                    parent_kind: p_kind,
                });
            }
        }
        resolved_fks.push((fk, child_cols, parent_cols));
    }

    let mut issues = Vec::new();
    let mut report_bytes = 0usize;
    let mut truncated = false;
    let mut any_violation = false;

    // Phase 2: check unique composite keys.
    for (uk, cols) in resolved_uniques {
        if truncated {
            break;
        }
        let target = match uk.table {
            TableRole::Child => child,
            TableRole::Parent => parent,
        };
        let mut seen: BTreeMap<Vec<KeyAtom>, usize> = BTreeMap::new();
        for (row_idx, row) in target.rows().iter().enumerate() {
            charge_work(&mut work, max_work, 1)?;
            match extract_key(row, &cols, &mut work, max_work)? {
                Err(msg) => {
                    any_violation = true;
                    if !push_issue(
                        &mut issues,
                        &mut report_bytes,
                        &mut truncated,
                        limits,
                        ConstraintIssue {
                            constraint: uk.name.clone(),
                            table: uk.table,
                            row: row_idx + 1,
                            kind: IssueKind::InvalidValue,
                            message: msg,
                        },
                    ) {
                        break;
                    }
                }
                Ok(key) => {
                    if let Some(&first_idx) = seen.get(&key) {
                        any_violation = true;
                        if !push_issue(
                            &mut issues,
                            &mut report_bytes,
                            &mut truncated,
                            limits,
                            ConstraintIssue {
                                constraint: uk.name.clone(),
                                table: uk.table,
                                row: row_idx + 1,
                                kind: IssueKind::DuplicateKey {
                                    first_row: first_idx + 1,
                                },
                                message: format!(
                                    "duplicate key on constraint '{}' (first seen at row {})",
                                    uk.name,
                                    first_idx + 1
                                ),
                            },
                        ) {
                            break;
                        }
                    } else {
                        seen.insert(key, row_idx);
                    }
                }
            }
        }
    }

    // Phase 3: check foreign-key references.
    for (fk, child_cols, parent_cols) in resolved_fks {
        if truncated {
            break;
        }
        let mut parent_keys: BTreeSet<Vec<KeyAtom>> = BTreeSet::new();
        for (row_idx, row) in parent.rows().iter().enumerate() {
            charge_work(&mut work, max_work, 1)?;
            match extract_key(row, &parent_cols, &mut work, max_work)? {
                Err(msg) => {
                    any_violation = true;
                    if !push_issue(
                        &mut issues,
                        &mut report_bytes,
                        &mut truncated,
                        limits,
                        ConstraintIssue {
                            constraint: fk.name.clone(),
                            table: TableRole::Parent,
                            row: row_idx + 1,
                            kind: IssueKind::InvalidValue,
                            message: msg,
                        },
                    ) {
                        break;
                    }
                }
                Ok(key) => {
                    parent_keys.insert(key);
                }
            }
        }
        if truncated {
            break;
        }
        for (row_idx, row) in child.rows().iter().enumerate() {
            charge_work(&mut work, max_work, 1)?;
            match extract_key(row, &child_cols, &mut work, max_work)? {
                Err(msg) => {
                    any_violation = true;
                    if !push_issue(
                        &mut issues,
                        &mut report_bytes,
                        &mut truncated,
                        limits,
                        ConstraintIssue {
                            constraint: fk.name.clone(),
                            table: TableRole::Child,
                            row: row_idx + 1,
                            kind: IssueKind::InvalidValue,
                            message: msg,
                        },
                    ) {
                        break;
                    }
                }
                Ok(key) => {
                    if !parent_keys.contains(&key) {
                        any_violation = true;
                        if !push_issue(
                            &mut issues,
                            &mut report_bytes,
                            &mut truncated,
                            limits,
                            ConstraintIssue {
                                constraint: fk.name.clone(),
                                table: TableRole::Child,
                                row: row_idx + 1,
                                kind: IssueKind::UnmatchedReference,
                                message: format!(
                                    "unmatched reference for foreign key '{}' at row {}",
                                    fk.name,
                                    row_idx + 1
                                ),
                            },
                        ) {
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok(ConstraintReport {
        valid: !any_violation,
        issues,
        truncated,
        report_bytes,
        work_used: work,
    })
}
