//! Isolated, dependency-free safe-Rust prototype for bounded cross-table
//! constraint validation reports over two immutable in-memory
//! [`vilok::table_prototype::Table`]s.
//!
//! # Model & Deterministic Behavior
//! - Validates two immutable tables (`subject` and `reference`) against declared:
//!   - [`UniqueKeyConstraint`]s (composite unique keys on either `TableTarget::Subject`
//!     or `TableTarget::Reference`), and
//!   - [`ReferenceConstraint`]s (composite foreign-key relationships from
//!     `subject` columns to `reference` columns).
//! - **Schema-first validation:** All referenced columns, arity, and compatible
//!   [`ColumnKind`]s are verified before scanning any rows. Schema mismatches fail
//!   immediately with [`ConstraintError`].
//! - **Distinct violation classes:** Each [`ConstraintIssue`] explicitly
//!   distinguishes:
//!   - [`ViolationKind::InvalidValue`] — blank/empty key text (when
//!     `reject_blank_text` is enabled) or malformed exact-decimal key strings,
//!   - [`ViolationKind::DuplicateKey`] — repeated composite key tuples (recording
//!     the 1-based `first_seen_row`), and
//!   - [`ViolationKind::UnmatchedReference`] — composite subject tuple with no
//!     matching tuple in the reference table.
//! - Issues are emitted in deterministic evaluation order: unique constraints
//!   (in declared order, row 1..=N) followed by reference constraints (in
//!   declared order, row 1..=N).
//!
//! # Algorithmic Complexity
//! - Schema & budget validation: `O(R_s * C_s + R_r * C_r)` work.
//! - Unique key checks: `O(R * K log R)` using [`BTreeMap`] (deterministic order,
//!   zero hash-seed variance).
//! - Reference checks: `O((R_r + R_s) * K log R_r)` using [`BTreeSet`].
//!
//! # Explicit Resource Limits & Failure Semantics
//! - Enforces [`TableBudget`] cumulatively across both tables and all constraint
//!   passes; exceeding `max_work` fails atomically with
//!   [`ConstraintError::BudgetExceeded`] without partial output.
//! - Enforces [`ReportLimits`] (`max_issues` and `max_report_bytes`): once either
//!   cap is reached, further issues are deterministically omitted and counted in
//!   `truncated` / `omitted_issues` (while total work continues to be bounded by
//!   `budget.max_work`).
//!
//! # Remaining Limitations
//! - Proposal-only prototype: no schema migration, mutation, cascade actions,
//!   external databases, or public ViLok syntax.
//! - Reuses [`vilok::table_prototype`] types directly; exact-decimal syntax
//!   validation for key cells is duplicated locally because `table_prototype`'s
//!   helper is private.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use vilok::table_prototype::{Cell, ColumnKind, Table, TableBudget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableTarget {
    Subject,
    Reference,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniqueKeyConstraint {
    pub name: String,
    pub target: TableTarget,
    pub columns: Vec<String>,
    pub reject_blank_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceConstraint {
    pub name: String,
    pub subject_columns: Vec<String>,
    pub reference_columns: Vec<String>,
    pub reject_blank_text: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportLimits {
    pub max_issues: usize,
    pub max_report_bytes: usize,
}

impl Default for ReportLimits {
    fn default() -> Self {
        Self {
            max_issues: 128,
            max_report_bytes: 16_384,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintSpec {
    pub unique_keys: Vec<UniqueKeyConstraint>,
    pub references: Vec<ReferenceConstraint>,
    pub table_budget: TableBudget,
    pub report_limits: ReportLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolationKind {
    DuplicateKey { first_seen_row: usize },
    UnmatchedReference,
    InvalidValue { column: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintIssue {
    pub constraint: String,
    pub target: TableTarget,
    /// 1-based row index in the target table.
    pub row: usize,
    pub kind: ViolationKind,
    pub key_values: Vec<String>,
}

impl ConstraintIssue {
    fn approx_bytes(&self) -> usize {
        let kind_bytes = match &self.kind {
            ViolationKind::DuplicateKey { .. } => 16,
            ViolationKind::UnmatchedReference => 18,
            ViolationKind::InvalidValue { column, reason } => column.len() + reason.len() + 12,
        };
        let key_bytes: usize = self.key_values.iter().map(String::len).sum();
        self.constraint.len() + kind_bytes + key_bytes + 16
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintReport {
    pub issues: Vec<ConstraintIssue>,
    pub truncated: bool,
    pub omitted_issues: usize,
    pub report_bytes: usize,
    pub work_used: usize,
}

impl ConstraintReport {
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty() && !self.truncated && self.omitted_issues == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstraintError {
    EmptyConstraintColumns(String),
    MissingColumn {
        target: TableTarget,
        column: String,
    },
    ArityMismatch {
        constraint: String,
        subject_len: usize,
        reference_len: usize,
    },
    KindMismatch {
        constraint: String,
        subject_column: String,
        subject_kind: ColumnKind,
        reference_column: String,
        reference_kind: ColumnKind,
    },
    BudgetExceeded(String),
}

fn charge_work(work: &mut usize, units: usize, max_work: usize) -> Result<(), ConstraintError> {
    *work = work
        .checked_add(units)
        .ok_or_else(|| ConstraintError::BudgetExceeded("work budget overflow".to_string()))?;
    if *work > max_work {
        return Err(ConstraintError::BudgetExceeded(format!(
            "work {} exceeds limit {}",
            *work, max_work
        )));
    }
    Ok(())
}

fn is_valid_exact_decimal(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() {
        return false;
    }
    let unsigned = s
        .strip_prefix('-')
        .or_else(|| s.strip_prefix('+'))
        .unwrap_or(s);
    let mut parts = unsigned.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next().unwrap_or("");
    parts.next().is_none()
        && !int_part.is_empty()
        && int_part.bytes().all(|b| b.is_ascii_digit())
        && frac_part.bytes().all(|b| b.is_ascii_digit())
}

fn canonical_key_part(
    cell: &Cell,
    column_name: &str,
    reject_blank_text: bool,
) -> Result<String, (String, String)> {
    match cell {
        Cell::Text(s) => {
            if reject_blank_text && s.trim().is_empty() {
                return Err((
                    column_name.to_string(),
                    "blank text key is not allowed".to_string(),
                ));
            }
            Ok(format!("T:{s}"))
        }
        Cell::Number(n) => {
            if !is_valid_exact_decimal(n) {
                return Err((
                    column_name.to_string(),
                    format!("invalid exact number {n:?}"),
                ));
            }
            Ok(format!("N:{}", normalize_decimal_str(n)))
        }
        Cell::Flag(b) => Ok(if *b {
            "F:true".to_string()
        } else {
            "F:false".to_string()
        }),
    }
}

fn normalize_decimal_str(raw: &str) -> String {
    let s = raw.trim();
    let (neg, unsigned) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    let mut parts = unsigned.split('.');
    let int_part = parts.next().unwrap_or("").trim_start_matches('0');
    let frac_part = parts.next().unwrap_or("").trim_end_matches('0');
    let int_norm = if int_part.is_empty() { "0" } else { int_part };
    let is_zero = int_norm == "0" && frac_part.is_empty();
    let sign = if neg && !is_zero { "-" } else { "" };
    if frac_part.is_empty() {
        format!("{sign}{int_norm}")
    } else {
        format!("{sign}{int_norm}.{frac_part}")
    }
}

fn display_cell(cell: &Cell) -> String {
    match cell {
        Cell::Text(s) | Cell::Number(s) => s.clone(),
        Cell::Flag(b) => b.to_string(),
    }
}

fn resolve_col(
    table: &Table,
    target: TableTarget,
    name: &str,
) -> Result<(usize, ColumnKind), ConstraintError> {
    table
        .schema()
        .iter()
        .position(|c| c.name == name)
        .map(|idx| (idx, table.schema()[idx].kind))
        .ok_or_else(|| ConstraintError::MissingColumn {
            target,
            column: name.to_string(),
        })
}

fn push_issue(
    issues: &mut Vec<ConstraintIssue>,
    report_bytes: &mut usize,
    truncated: &mut bool,
    omitted_issues: &mut usize,
    limits: ReportLimits,
    issue: ConstraintIssue,
) {
    if *truncated {
        *omitted_issues = omitted_issues.saturating_add(1);
        return;
    }
    let cost = issue.approx_bytes();
    let next_bytes = report_bytes.saturating_add(cost);
    if issues.len() >= limits.max_issues || next_bytes > limits.max_report_bytes {
        *truncated = true;
        *omitted_issues = omitted_issues.saturating_add(1);
        return;
    }
    *report_bytes = next_bytes;
    issues.push(issue);
}

/// Validates declared unique composite keys and cross-table references across
/// immutable `subject` and `reference` tables, returning a bounded deterministic report.
pub fn validate_cross_table_constraints(
    subject: &Table,
    reference: &Table,
    spec: &ConstraintSpec,
) -> Result<ConstraintReport, ConstraintError> {
    let mut work = 0usize;
    subject
        .validate_for_budget(spec.table_budget, &mut work)
        .map_err(ConstraintError::BudgetExceeded)?;
    reference
        .validate_for_budget(spec.table_budget, &mut work)
        .map_err(ConstraintError::BudgetExceeded)?;

    // Phase 1: Schema & compatibility checks before scanning any rows.
    struct ResolvedUnique<'a> {
        constraint: &'a UniqueKeyConstraint,
        indices: Vec<usize>,
    }
    let mut resolved_uniques = Vec::with_capacity(spec.unique_keys.len());
    for uq in &spec.unique_keys {
        if uq.columns.is_empty() {
            return Err(ConstraintError::EmptyConstraintColumns(uq.name.clone()));
        }
        let target_table = match uq.target {
            TableTarget::Subject => subject,
            TableTarget::Reference => reference,
        };
        let mut indices = Vec::with_capacity(uq.columns.len());
        for col in &uq.columns {
            let (idx, _) = resolve_col(target_table, uq.target, col)?;
            indices.push(idx);
        }
        resolved_uniques.push(ResolvedUnique {
            constraint: uq,
            indices,
        });
    }

    struct ResolvedReference<'a> {
        constraint: &'a ReferenceConstraint,
        subject_indices: Vec<usize>,
        reference_indices: Vec<usize>,
    }
    let mut resolved_refs = Vec::with_capacity(spec.references.len());
    for fk in &spec.references {
        if fk.subject_columns.is_empty() || fk.reference_columns.is_empty() {
            return Err(ConstraintError::EmptyConstraintColumns(fk.name.clone()));
        }
        if fk.subject_columns.len() != fk.reference_columns.len() {
            return Err(ConstraintError::ArityMismatch {
                constraint: fk.name.clone(),
                subject_len: fk.subject_columns.len(),
                reference_len: fk.reference_columns.len(),
            });
        }
        let mut subject_indices = Vec::with_capacity(fk.subject_columns.len());
        let mut reference_indices = Vec::with_capacity(fk.reference_columns.len());
        for (sc, rc) in fk.subject_columns.iter().zip(fk.reference_columns.iter()) {
            let (s_idx, s_kind) = resolve_col(subject, TableTarget::Subject, sc)?;
            let (r_idx, r_kind) = resolve_col(reference, TableTarget::Reference, rc)?;
            if s_kind != r_kind {
                return Err(ConstraintError::KindMismatch {
                    constraint: fk.name.clone(),
                    subject_column: sc.clone(),
                    subject_kind: s_kind,
                    reference_column: rc.clone(),
                    reference_kind: r_kind,
                });
            }
            subject_indices.push(s_idx);
            reference_indices.push(r_idx);
        }
        resolved_refs.push(ResolvedReference {
            constraint: fk,
            subject_indices,
            reference_indices,
        });
    }

    let mut issues = Vec::new();
    let mut report_bytes = 0usize;
    let mut truncated = false;
    let mut omitted_issues = 0usize;

    // Phase 2: Composite unique-key validation.
    for ru in &resolved_uniques {
        let target_table = match ru.constraint.target {
            TableTarget::Subject => subject,
            TableTarget::Reference => reference,
        };
        let mut seen: BTreeMap<Vec<String>, usize> = BTreeMap::new();
        for (row_idx, row) in target_table.rows().iter().enumerate() {
            charge_work(&mut work, 1 + ru.indices.len(), spec.table_budget.max_work)?;
            let mut key = Vec::with_capacity(ru.indices.len());
            let mut display_vals = Vec::with_capacity(ru.indices.len());
            let mut invalid: Option<(String, String)> = None;

            for (&col_idx, col_name) in ru.indices.iter().zip(ru.constraint.columns.iter()) {
                let cell = &row[col_idx];
                display_vals.push(display_cell(cell));
                match canonical_key_part(cell, col_name, ru.constraint.reject_blank_text) {
                    Ok(part) => key.push(part),
                    Err(err) if invalid.is_none() => invalid = Some(err),
                    Err(_) => {}
                }
            }

            if let Some((column, reason)) = invalid {
                push_issue(
                    &mut issues,
                    &mut report_bytes,
                    &mut truncated,
                    &mut omitted_issues,
                    spec.report_limits,
                    ConstraintIssue {
                        constraint: ru.constraint.name.clone(),
                        target: ru.constraint.target,
                        row: row_idx + 1,
                        kind: ViolationKind::InvalidValue { column, reason },
                        key_values: display_vals,
                    },
                );
                continue;
            }

            if let Some(&first_seen_row) = seen.get(&key) {
                push_issue(
                    &mut issues,
                    &mut report_bytes,
                    &mut truncated,
                    &mut omitted_issues,
                    spec.report_limits,
                    ConstraintIssue {
                        constraint: ru.constraint.name.clone(),
                        target: ru.constraint.target,
                        row: row_idx + 1,
                        kind: ViolationKind::DuplicateKey { first_seen_row },
                        key_values: display_vals,
                    },
                );
            } else {
                seen.insert(key, row_idx + 1);
            }
        }
    }

    // Phase 3: Cross-table composite reference validation.
    for rf in &resolved_refs {
        let mut ref_keys: BTreeSet<Vec<String>> = BTreeSet::new();
        for row in reference.rows() {
            charge_work(
                &mut work,
                1 + rf.reference_indices.len(),
                spec.table_budget.max_work,
            )?;
            let mut key = Vec::with_capacity(rf.reference_indices.len());
            let mut valid = true;
            for (&col_idx, col_name) in rf
                .reference_indices
                .iter()
                .zip(rf.constraint.reference_columns.iter())
            {
                match canonical_key_part(&row[col_idx], col_name, rf.constraint.reject_blank_text) {
                    Ok(part) => key.push(part),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid {
                ref_keys.insert(key);
            }
        }

        for (row_idx, row) in subject.rows().iter().enumerate() {
            charge_work(
                &mut work,
                1 + rf.subject_indices.len(),
                spec.table_budget.max_work,
            )?;
            let mut key = Vec::with_capacity(rf.subject_indices.len());
            let mut display_vals = Vec::with_capacity(rf.subject_indices.len());
            let mut invalid: Option<(String, String)> = None;

            for (&col_idx, col_name) in rf
                .subject_indices
                .iter()
                .zip(rf.constraint.subject_columns.iter())
            {
                let cell = &row[col_idx];
                display_vals.push(display_cell(cell));
                match canonical_key_part(cell, col_name, rf.constraint.reject_blank_text) {
                    Ok(part) => key.push(part),
                    Err(err) if invalid.is_none() => invalid = Some(err),
                    Err(_) => {}
                }
            }

            if let Some((column, reason)) = invalid {
                push_issue(
                    &mut issues,
                    &mut report_bytes,
                    &mut truncated,
                    &mut omitted_issues,
                    spec.report_limits,
                    ConstraintIssue {
                        constraint: rf.constraint.name.clone(),
                        target: TableTarget::Subject,
                        row: row_idx + 1,
                        kind: ViolationKind::InvalidValue { column, reason },
                        key_values: display_vals,
                    },
                );
                continue;
            }

            if !ref_keys.contains(&key) {
                push_issue(
                    &mut issues,
                    &mut report_bytes,
                    &mut truncated,
                    &mut omitted_issues,
                    spec.report_limits,
                    ConstraintIssue {
                        constraint: rf.constraint.name.clone(),
                        target: TableTarget::Subject,
                        row: row_idx + 1,
                        kind: ViolationKind::UnmatchedReference,
                        key_values: display_vals,
                    },
                );
            }
        }
    }

    Ok(ConstraintReport {
        issues,
        truncated,
        omitted_issues,
        report_bytes,
        work_used: work,
    })
}
