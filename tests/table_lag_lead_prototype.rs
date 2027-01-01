#![forbid(unsafe_code)]

#[path = "../src/table_lag_lead_prototype.rs"]
mod table_lag_lead_prototype;

use table_lag_lead_prototype::{
    LagLeadColumn, LagLeadError, LagLeadSpec, OffsetDirection, OrderKey, SortDirection,
    project_lag_lead,
};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn attendance_table(rows: &[(&str, &str, &str, &str)]) -> Table {
    let budget = TableBudget::default();
    let mut table = Table::empty(
        vec![
            Column {
                name: "row_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "class".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "day".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "present".into(),
                kind: ColumnKind::Number,
            },
        ],
        budget,
    )
    .unwrap();
    for &(id, class, day, present) in rows {
        table
            .add_row(
                vec![
                    Cell::Text(id.into()),
                    Cell::Text(class.into()),
                    Cell::Number(day.into()),
                    Cell::Number(present.into()),
                ],
                budget,
            )
            .unwrap();
    }
    table
}

#[test]
fn daily_class_attendance_interleaved_partitions_and_no_wraparound() {
    let table = attendance_table(&[
        ("r1", "Math", "2", "28"),
        ("r2", "Science", "1", "22"),
        ("r3", "Math", "1", "30"),
        ("r4", "Science", "3", "25"),
        ("r5", "Math", "3", "29"),
    ]);
    let snapshot = table.clone();

    let spec = LagLeadSpec {
        partition_by: vec!["class".into()],
        order_by: vec![OrderKey {
            column: "day".into(),
            direction: SortDirection::Ascending,
        }],
        projections: vec![
            LagLeadColumn {
                source: "present".into(),
                output: "prev_present".into(),
                direction: OffsetDirection::Lag(1),
            },
            LagLeadColumn {
                source: "present".into(),
                output: "next_present".into(),
                direction: OffsetDirection::Lead(1),
            },
        ],
        budget: TableBudget::default(),
    };

    let out = project_lag_lead(&table, &spec).unwrap();
    // Input table must remain immutable.
    assert_eq!(table, snapshot);
    // Original row order and identity preserved.
    assert_eq!(out.table.row_count(), 5);
    assert_eq!(out.table.rows()[0][0], Cell::Text("r1".into()));
    assert_eq!(out.table.rows()[2][0], Cell::Text("r3".into()));

    // r1: Math day 2 -> prev=30 (day 1), next=29 (day 3)
    assert_eq!(
        out.cells[0],
        vec![
            Some(Cell::Number("30".into())),
            Some(Cell::Number("29".into()))
        ]
    );
    // r2: Science day 1 -> prev=None (no wraparound), next=25 (day 3)
    assert_eq!(out.cells[1], vec![None, Some(Cell::Number("25".into()))]);
    assert_eq!(out.table.rows()[1][4], Cell::Flag(false));
    assert_eq!(out.table.rows()[1][5], Cell::Number("0".into()));
    assert_eq!(out.table.rows()[1][6], Cell::Flag(true));
    assert_eq!(out.table.rows()[1][7], Cell::Number("25".into()));

    // r3: Math day 1 -> prev=None, next=28
    assert_eq!(out.cells[2], vec![None, Some(Cell::Number("28".into()))]);
    // r4: Science day 3 -> prev=22, next=None
    assert_eq!(out.cells[3], vec![Some(Cell::Number("22".into())), None]);
    // r5: Math day 3 -> prev=28, next=None
    assert_eq!(out.cells[4], vec![Some(Cell::Number("28".into())), None]);
}

#[test]
fn duplicate_sort_keys_zero_and_large_offsets() {
    let table = attendance_table(&[
        ("r1", "Math", "1", "10"),
        ("r2", "Math", "1", "20"),
        ("r3", "Math", "2", "30"),
    ]);

    let spec = LagLeadSpec {
        partition_by: vec!["class".into()],
        order_by: vec![OrderKey {
            column: "day".into(),
            direction: SortDirection::Ascending,
        }],
        projections: vec![
            LagLeadColumn {
                source: "present".into(),
                output: "self_present".into(),
                direction: OffsetDirection::Lag(0),
            },
            LagLeadColumn {
                source: "present".into(),
                output: "prev_present".into(),
                direction: OffsetDirection::Lag(1),
            },
            LagLeadColumn {
                source: "present".into(),
                output: "far_lead".into(),
                direction: OffsetDirection::Lead(10),
            },
        ],
        budget: TableBudget::default(),
    };

    let out = project_lag_lead(&table, &spec).unwrap();
    // Tie between r1 and r2 on day=1 breaks stably by input row index: r1 before r2.
    assert_eq!(
        out.cells[0],
        vec![Some(Cell::Number("10".into())), None, None]
    );
    assert_eq!(
        out.cells[1],
        vec![
            Some(Cell::Number("20".into())),
            Some(Cell::Number("10".into())),
            None
        ]
    );
    assert_eq!(
        out.cells[2],
        vec![
            Some(Cell::Number("30".into())),
            Some(Cell::Number("20".into())),
            None
        ]
    );
}

#[test]
fn empty_table_missing_columns_and_budget_exhaustion() {
    let empty = attendance_table(&[]);
    let spec = LagLeadSpec {
        partition_by: vec![],
        order_by: vec![OrderKey {
            column: "day".into(),
            direction: SortDirection::Descending,
        }],
        projections: vec![LagLeadColumn {
            source: "present".into(),
            output: "prev".into(),
            direction: OffsetDirection::Lag(1),
        }],
        budget: TableBudget::default(),
    };
    let out = project_lag_lead(&empty, &spec).unwrap();
    assert_eq!(out.table.row_count(), 0);
    assert!(out.cells.is_empty());
    assert_eq!(out.table.schema().len(), 6);

    let missing_spec = LagLeadSpec {
        order_by: vec![OrderKey {
            column: "nonexistent".into(),
            direction: SortDirection::Ascending,
        }],
        ..spec.clone()
    };
    assert_eq!(
        project_lag_lead(&empty, &missing_spec),
        Err(LagLeadError::MissingColumn("nonexistent".into()))
    );

    let non_empty = attendance_table(&[("r1", "Math", "1", "10"), ("r2", "Math", "2", "20")]);
    let exhausted_spec = LagLeadSpec {
        budget: TableBudget {
            max_work: 5,
            ..TableBudget::default()
        },
        ..spec
    };
    assert!(matches!(
        project_lag_lead(&non_empty, &exhausted_spec),
        Err(LagLeadError::TableLimit(_))
    ));
}
