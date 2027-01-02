#![forbid(unsafe_code)]

#[path = "../src/table_constraint_report_prototype.rs"]
mod table_constraint_report_prototype;

use table_constraint_report_prototype::{
    ConstraintError, ConstraintSpec, ReferenceConstraint, ReportLimits, TableTarget,
    UniqueKeyConstraint, ViolationKind, validate_cross_table_constraints,
};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn roster_table(budget: TableBudget) -> Table {
    let mut t = Table::empty(
        vec![
            Column {
                name: "student_id".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "section".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "name".to_string(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();
    for row in [
        vec![
            Cell::Text("S1".to_string()),
            Cell::Text("A".to_string()),
            Cell::Text("Asha".to_string()),
        ],
        vec![
            Cell::Text("S2".to_string()),
            Cell::Text("A".to_string()),
            Cell::Text("Bilal".to_string()),
        ],
        vec![
            Cell::Text("S1".to_string()),
            Cell::Text("B".to_string()),
            Cell::Text("Chitra".to_string()),
        ],
    ] {
        t.add_row(row, budget).unwrap();
    }
    t
}

fn attendance_table(budget: TableBudget, rows: Vec<Vec<Cell>>) -> Table {
    let mut t = Table::empty(
        vec![
            Column {
                name: "student_id".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "section".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "day".to_string(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "present".to_string(),
                kind: ColumnKind::Flag,
            },
        ],
        budget,
    )
    .unwrap();
    for row in rows {
        t.add_row(row, budget).unwrap();
    }
    t
}

fn base_spec(budget: TableBudget) -> ConstraintSpec {
    ConstraintSpec {
        unique_keys: vec![
            UniqueKeyConstraint {
                name: "roster_pk".to_string(),
                target: TableTarget::Reference,
                columns: vec!["student_id".to_string(), "section".to_string()],
                reject_blank_text: true,
            },
            UniqueKeyConstraint {
                name: "attendance_daily_unique".to_string(),
                target: TableTarget::Subject,
                columns: vec![
                    "student_id".to_string(),
                    "section".to_string(),
                    "day".to_string(),
                ],
                reject_blank_text: true,
            },
        ],
        references: vec![ReferenceConstraint {
            name: "attendance_student_fk".to_string(),
            subject_columns: vec!["student_id".to_string(), "section".to_string()],
            reference_columns: vec!["student_id".to_string(), "section".to_string()],
            reject_blank_text: true,
        }],
        table_budget: budget,
        report_limits: ReportLimits::default(),
    }
}

#[test]
fn valid_attendance_and_roster_passes_immutably() {
    let budget = TableBudget::default();
    let roster = roster_table(budget);
    let attendance = attendance_table(
        budget,
        vec![
            vec![
                Cell::Text("S1".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
            vec![
                Cell::Text("S1".to_string()),
                Cell::Text("B".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(false),
            ],
            vec![
                Cell::Text("S2".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
        ],
    );
    let roster_snap = roster.clone();
    let att_snap = attendance.clone();

    let report =
        validate_cross_table_constraints(&attendance, &roster, &base_spec(budget)).unwrap();
    assert!(report.is_valid());
    assert!(report.issues.is_empty());
    assert_eq!(roster, roster_snap);
    assert_eq!(attendance, att_snap);
}

#[test]
fn distinguishes_duplicates_unmatched_references_and_invalid_values() {
    let budget = TableBudget::default();
    let roster = roster_table(budget);
    let attendance = attendance_table(
        budget,
        vec![
            // Row 1: valid
            vec![
                Cell::Text("S1".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
            // Row 2: duplicate composite key of row 1 (also tests numeric normalization 1.0 == 1)
            vec![
                Cell::Text("S1".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1.0".to_string()),
                Cell::Flag(false),
            ],
            // Row 3: unmatched composite reference (S2 is in A, not B)
            vec![
                Cell::Text("S2".to_string()),
                Cell::Text("B".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
            // Row 4: blank student_id (invalid value)
            vec![
                Cell::Text("  ".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("2".to_string()),
                Cell::Flag(true),
            ],
        ],
    );

    let report =
        validate_cross_table_constraints(&attendance, &roster, &base_spec(budget)).unwrap();
    assert!(!report.is_valid());
    assert!(!report.truncated);

    // Expect: row 2 DuplicateKey(first_seen_row=1), row 4 InvalidValue (unique),
    // row 3 UnmatchedReference, row 4 InvalidValue (fk).
    assert_eq!(report.issues.len(), 4);
    assert_eq!(report.issues[0].row, 2);
    assert_eq!(
        report.issues[0].kind,
        ViolationKind::DuplicateKey { first_seen_row: 1 }
    );
    assert_eq!(report.issues[1].row, 4);
    assert!(matches!(
        report.issues[1].kind,
        ViolationKind::InvalidValue { ref column, .. } if column == "student_id"
    ));
    assert_eq!(report.issues[2].row, 3);
    assert_eq!(report.issues[2].kind, ViolationKind::UnmatchedReference);
    assert_eq!(report.issues[3].row, 4);
    assert!(matches!(
        report.issues[3].kind,
        ViolationKind::InvalidValue { ref column, .. } if column == "student_id"
    ));
}

#[test]
fn empty_reference_table_and_schema_mismatches() {
    let budget = TableBudget::default();
    let empty_roster = Table::empty(roster_table(budget).schema().to_vec(), budget).unwrap();
    let attendance = attendance_table(
        budget,
        vec![vec![
            Cell::Text("S1".to_string()),
            Cell::Text("A".to_string()),
            Cell::Number("1".to_string()),
            Cell::Flag(true),
        ]],
    );

    let report =
        validate_cross_table_constraints(&attendance, &empty_roster, &base_spec(budget)).unwrap();
    assert_eq!(report.issues.len(), 1);
    assert_eq!(report.issues[0].kind, ViolationKind::UnmatchedReference);

    // Kind mismatch: attendance.day (Number) -> roster.student_id (Text)
    let mut bad_kind = base_spec(budget);
    bad_kind.references = vec![ReferenceConstraint {
        name: "bad_fk_kind".to_string(),
        subject_columns: vec!["day".to_string()],
        reference_columns: vec!["student_id".to_string()],
        reject_blank_text: true,
    }];
    assert_eq!(
        validate_cross_table_constraints(&attendance, &empty_roster, &bad_kind),
        Err(ConstraintError::KindMismatch {
            constraint: "bad_fk_kind".to_string(),
            subject_column: "day".to_string(),
            subject_kind: ColumnKind::Number,
            reference_column: "student_id".to_string(),
            reference_kind: ColumnKind::Text,
        })
    );

    // Missing column
    let mut missing = base_spec(budget);
    missing.unique_keys[0].columns = vec!["unknown_col".to_string()];
    assert_eq!(
        validate_cross_table_constraints(&attendance, &empty_roster, &missing),
        Err(ConstraintError::MissingColumn {
            target: TableTarget::Reference,
            column: "unknown_col".to_string(),
        })
    );

    // Arity mismatch
    let mut arity = base_spec(budget);
    arity.references[0].reference_columns = vec!["student_id".to_string()];
    assert_eq!(
        validate_cross_table_constraints(&attendance, &empty_roster, &arity),
        Err(ConstraintError::ArityMismatch {
            constraint: "attendance_student_fk".to_string(),
            subject_len: 2,
            reference_len: 1,
        })
    );
}

#[test]
fn deterministic_truncation_and_exact_work_budget_boundary() {
    let budget = TableBudget::default();
    let empty_roster = Table::empty(roster_table(budget).schema().to_vec(), budget).unwrap();
    let attendance = attendance_table(
        budget,
        vec![
            vec![
                Cell::Text("S1".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
            vec![
                Cell::Text("S2".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
            vec![
                Cell::Text("S3".to_string()),
                Cell::Text("A".to_string()),
                Cell::Number("1".to_string()),
                Cell::Flag(true),
            ],
        ],
    );

    // Truncate at max_issues = 2: first 2 issues kept, 3rd omitted deterministically.
    let mut cap_issues = base_spec(budget);
    cap_issues.report_limits = ReportLimits {
        max_issues: 2,
        max_report_bytes: 16_384,
    };
    let r1 = validate_cross_table_constraints(&attendance, &empty_roster, &cap_issues).unwrap();
    assert!(r1.truncated);
    assert_eq!(r1.issues.len(), 2);
    assert_eq!(r1.omitted_issues, 1);
    assert_eq!(r1.issues[0].row, 1);
    assert_eq!(r1.issues[1].row, 2);

    // Truncate by report byte cap at exact first issue's size.
    let mut cap_bytes = base_spec(budget);
    cap_bytes.report_limits = ReportLimits {
        max_issues: 100,
        max_report_bytes: r1.report_bytes / 2,
    };
    let r2 = validate_cross_table_constraints(&attendance, &empty_roster, &cap_bytes).unwrap();
    assert!(r2.truncated);
    assert_eq!(r2.issues.len(), 1);
    assert_eq!(r2.omitted_issues, 2);

    // Exact work budget boundary: succeed at exact work_used, fail at work_used - 1.
    let exact_work = r1.work_used;
    let mut exact_spec = cap_issues.clone();
    exact_spec.table_budget.max_work = exact_work;
    assert!(validate_cross_table_constraints(&attendance, &empty_roster, &exact_spec).is_ok());

    let mut over_spec = cap_issues;
    over_spec.table_budget.max_work = exact_work - 1;
    assert!(matches!(
        validate_cross_table_constraints(&attendance, &empty_roster, &over_spec),
        Err(ConstraintError::BudgetExceeded(_))
    ));
}
