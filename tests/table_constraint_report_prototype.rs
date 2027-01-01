#![forbid(unsafe_code)]

#[path = "../src/table_constraint_report_prototype.rs"]
mod table_constraint_report_prototype;

use table_constraint_report_prototype::{
    ConstraintError, ForeignKeySpec, IssueKind, ReportLimits, TableRole, UniqueKeySpec,
    validate_constraints,
};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn roster_table(rows: &[(&str, &str, &str)]) -> Table {
    let budget = TableBudget::default();
    let mut table = Table::empty(
        vec![
            Column {
                name: "class_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "student_id".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "name".into(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();
    for &(class_id, student_id, name) in rows {
        table
            .add_row(
                vec![
                    Cell::Text(class_id.into()),
                    Cell::Number(student_id.into()),
                    Cell::Text(name.into()),
                ],
                budget,
            )
            .unwrap();
    }
    table
}

fn attendance_table(rows: &[(&str, &str, &str, bool)]) -> Table {
    let budget = TableBudget::default();
    let mut table = Table::empty(
        vec![
            Column {
                name: "date".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "class_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "student_id".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "present".into(),
                kind: ColumnKind::Flag,
            },
        ],
        budget,
    )
    .unwrap();
    for &(date, class_id, student_id, present) in rows {
        table
            .add_row(
                vec![
                    Cell::Text(date.into()),
                    Cell::Text(class_id.into()),
                    Cell::Number(student_id.into()),
                    Cell::Flag(present),
                ],
                budget,
            )
            .unwrap();
    }
    table
}

#[test]
fn valid_classroom_attendance_and_roster_composite_keys() {
    let roster = roster_table(&[("CS101", "1", "Alice"), ("CS101", "2.0", "Bob")]);
    let attendance = attendance_table(&[
        ("2026-01-10", "CS101", "1.00", true),
        ("2026-01-10", "CS101", "2", false),
    ]);
    let roster_snap = roster.clone();
    let att_snap = attendance.clone();

    let report = validate_constraints(
        &attendance,
        &roster,
        &[
            UniqueKeySpec {
                name: "roster_pk".into(),
                table: TableRole::Parent,
                columns: vec!["class_id".into(), "student_id".into()],
            },
            UniqueKeySpec {
                name: "attendance_pk".into(),
                table: TableRole::Child,
                columns: vec!["date".into(), "class_id".into(), "student_id".into()],
            },
        ],
        &[ForeignKeySpec {
            name: "attendance_roster_fk".into(),
            child_columns: vec!["class_id".into(), "student_id".into()],
            parent_columns: vec!["class_id".into(), "student_id".into()],
        }],
        ReportLimits::default(),
    )
    .unwrap();

    assert_eq!(roster, roster_snap);
    assert_eq!(attendance, att_snap);
    assert!(report.valid);
    assert!(report.issues.is_empty());
    assert!(!report.truncated);
}

#[test]
fn duplicates_empty_parent_and_unmatched_references() {
    let empty_roster = roster_table(&[]);
    let attendance = attendance_table(&[
        ("2026-01-10", "CS101", "1", true),
        ("2026-01-10", "CS101", "1.0", false),
    ]);

    let report = validate_constraints(
        &attendance,
        &empty_roster,
        &[UniqueKeySpec {
            name: "attendance_pk".into(),
            table: TableRole::Child,
            columns: vec!["date".into(), "class_id".into(), "student_id".into()],
        }],
        &[ForeignKeySpec {
            name: "attendance_roster_fk".into(),
            child_columns: vec!["class_id".into(), "student_id".into()],
            parent_columns: vec!["class_id".into(), "student_id".into()],
        }],
        ReportLimits::default(),
    )
    .unwrap();

    assert!(!report.valid);
    assert_eq!(report.issues.len(), 3);
    assert_eq!(
        report.issues[0].kind,
        IssueKind::DuplicateKey { first_row: 1 }
    );
    assert_eq!(report.issues[0].row, 2);
    assert_eq!(report.issues[1].kind, IssueKind::UnmatchedReference);
    assert_eq!(report.issues[1].row, 1);
    assert_eq!(report.issues[2].kind, IssueKind::UnmatchedReference);
    assert_eq!(report.issues[2].row, 2);
}

#[test]
fn schema_mismatch_truncation_and_work_exhaustion() {
    let roster = roster_table(&[("CS101", "1", "Alice")]);
    let attendance = attendance_table(&[
        ("2026-01-10", "CS101", "99", true),
        ("2026-01-11", "CS101", "98", true),
        ("2026-01-12", "CS101", "97", true),
    ]);

    let err = validate_constraints(
        &attendance,
        &roster,
        &[],
        &[ForeignKeySpec {
            name: "bad_kind_fk".into(),
            child_columns: vec!["present".into()],
            parent_columns: vec!["name".into()],
        }],
        ReportLimits::default(),
    )
    .unwrap_err();
    assert!(matches!(err, ConstraintError::KindMismatch { .. }));

    let truncated = validate_constraints(
        &attendance,
        &roster,
        &[],
        &[ForeignKeySpec {
            name: "attendance_roster_fk".into(),
            child_columns: vec!["class_id".into(), "student_id".into()],
            parent_columns: vec!["class_id".into(), "student_id".into()],
        }],
        ReportLimits {
            max_issues: 2,
            ..ReportLimits::default()
        },
    )
    .unwrap();
    assert!(!truncated.valid);
    assert!(truncated.truncated);
    assert_eq!(truncated.issues.len(), 2);

    let exhausted = validate_constraints(
        &attendance,
        &roster,
        &[],
        &[ForeignKeySpec {
            name: "attendance_roster_fk".into(),
            child_columns: vec!["class_id".into(), "student_id".into()],
            parent_columns: vec!["class_id".into(), "student_id".into()],
        }],
        ReportLimits {
            table_budget: TableBudget {
                max_work: 5,
                ..TableBudget::default()
            },
            ..ReportLimits::default()
        },
    )
    .unwrap_err();
    assert!(matches!(exhausted, ConstraintError::BudgetExhausted(_)));
}
