#![forbid(unsafe_code)]

#[path = "../src/table_lag_lead_prototype.rs"]
mod table_lag_lead_prototype;

use table_lag_lead_prototype::{
    LagLeadError, LagLeadSpec, OffsetDirection, OrderKey, ProjectedCell, SortDirection,
    WindowProjection, project_lag_lead,
};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn attendance_table(budget: TableBudget) -> Table {
    let mut table = Table::empty(
        vec![
            Column {
                name: "class".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "day".to_string(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "present".to_string(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "note".to_string(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();

    // Intentionally interleaved partitions and unsorted days.
    let rows = vec![
        vec![
            Cell::Text("math".to_string()),
            Cell::Number("2".to_string()),
            Cell::Number("28".to_string()),
            Cell::Text("quiz".to_string()),
        ],
        vec![
            Cell::Text("science".to_string()),
            Cell::Number("1".to_string()),
            Cell::Number("30".to_string()),
            Cell::Text("lab".to_string()),
        ],
        vec![
            Cell::Text("math".to_string()),
            Cell::Number("1".to_string()),
            Cell::Number("25".to_string()),
            Cell::Text("intro".to_string()),
        ],
        vec![
            Cell::Text("science".to_string()),
            Cell::Number("2".to_string()),
            Cell::Number("29".to_string()),
            Cell::Text("".to_string()),
        ],
        vec![
            Cell::Text("math".to_string()),
            Cell::Number("3".to_string()),
            Cell::Number("27".to_string()),
            Cell::Text("review".to_string()),
        ],
    ];
    for row in rows {
        table.add_row(row, budget).unwrap();
    }
    table
}

#[test]
fn daily_class_attendance_interleaved_partitions_no_wraparound() {
    let budget = TableBudget::default();
    let table = attendance_table(budget);
    let snapshot = table.clone();

    let spec = LagLeadSpec {
        partition_by: vec!["class".to_string()],
        order_by: vec![OrderKey {
            column: "day".to_string(),
            direction: SortDirection::Asc,
        }],
        retain_columns: vec![
            "class".to_string(),
            "day".to_string(),
            "present".to_string(),
        ],
        projections: vec![
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "prev_present".to_string(),
                direction: OffsetDirection::Lag,
                offset: 1,
            },
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "next_present".to_string(),
                direction: OffsetDirection::Lead,
                offset: 1,
            },
        ],
        budget,
    };

    let out = project_lag_lead(&table, &spec).unwrap();
    assert_eq!(table, snapshot);
    assert_eq!(out.schema().len(), 5);
    assert_eq!(out.schema()[3].name, "prev_present");
    assert_eq!(out.schema()[3].kind, ColumnKind::Number);
    assert_eq!(out.schema()[4].name, "next_present");

    // Row 1: math day 2 (rank 2) -> prev=25 (day 1), next=27 (day 3)
    assert_eq!(out.rows()[0].source_row, 1);
    assert_eq!(out.rows()[0].partition_rank, 2);
    assert_eq!(
        out.rows()[0].cells[3],
        ProjectedCell::Present(Cell::Number("25".to_string()))
    );
    assert_eq!(
        out.rows()[0].cells[4],
        ProjectedCell::Present(Cell::Number("27".to_string()))
    );

    // Row 2: science day 1 (rank 1) -> prev=Absent (no wraparound from math!), next=29
    assert_eq!(out.rows()[1].source_row, 2);
    assert_eq!(out.rows()[1].partition_rank, 1);
    assert_eq!(out.rows()[1].cells[3], ProjectedCell::Absent);
    assert_eq!(
        out.rows()[1].cells[4],
        ProjectedCell::Present(Cell::Number("29".to_string()))
    );

    // Row 3: math day 1 (rank 1) -> prev=Absent, next=28
    assert_eq!(out.rows()[2].source_row, 3);
    assert_eq!(out.rows()[2].partition_rank, 1);
    assert_eq!(out.rows()[2].cells[3], ProjectedCell::Absent);
    assert_eq!(
        out.rows()[2].cells[4],
        ProjectedCell::Present(Cell::Number("28".to_string()))
    );

    // Row 4: science day 2 (rank 2) -> prev=30, next=Absent
    assert_eq!(out.rows()[3].source_row, 4);
    assert_eq!(out.rows()[3].partition_rank, 2);
    assert_eq!(
        out.rows()[3].cells[3],
        ProjectedCell::Present(Cell::Number("30".to_string()))
    );
    assert_eq!(out.rows()[3].cells[4], ProjectedCell::Absent);

    // Row 5: math day 3 (rank 3) -> prev=28, next=Absent
    assert_eq!(out.rows()[4].source_row, 5);
    assert_eq!(out.rows()[4].partition_rank, 3);
    assert_eq!(
        out.rows()[4].cells[3],
        ProjectedCell::Present(Cell::Number("28".to_string()))
    );
    assert_eq!(out.rows()[4].cells[4], ProjectedCell::Absent);
}

#[test]
fn duplicate_and_empty_sort_keys_use_stable_source_row_tie_break() {
    let budget = TableBudget::default();
    let mut table = Table::empty(
        vec![
            Column {
                name: "class".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "label".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "id".to_string(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();
    // Duplicate "day1" keys and missing/empty "" sort keys.
    table
        .add_row(
            vec![
                Cell::Text("math".to_string()),
                Cell::Text("day1".to_string()),
                Cell::Text("r1".to_string()),
            ],
            budget,
        )
        .unwrap();
    table
        .add_row(
            vec![
                Cell::Text("math".to_string()),
                Cell::Text("".to_string()),
                Cell::Text("r2".to_string()),
            ],
            budget,
        )
        .unwrap();
    table
        .add_row(
            vec![
                Cell::Text("math".to_string()),
                Cell::Text("day1".to_string()),
                Cell::Text("r3".to_string()),
            ],
            budget,
        )
        .unwrap();

    let spec = LagLeadSpec {
        partition_by: vec!["class".to_string()],
        order_by: vec![OrderKey {
            column: "label".to_string(),
            direction: SortDirection::Asc,
        }],
        retain_columns: vec!["id".to_string()],
        projections: vec![WindowProjection {
            source_column: "id".to_string(),
            output_name: "prev_id".to_string(),
            direction: OffsetDirection::Lag,
            offset: 1,
        }],
        budget,
    };

    let out = project_lag_lead(&table, &spec).unwrap();
    // Sorted partition order: r2 (""), r1 ("day1", source_row=1), r3 ("day1", source_row=3).
    assert_eq!(out.rows()[1].partition_rank, 1);
    assert_eq!(out.rows()[1].cells[1], ProjectedCell::Absent);
    assert_eq!(out.rows()[0].partition_rank, 2);
    assert_eq!(
        out.rows()[0].cells[1],
        ProjectedCell::Present(Cell::Text("r2".to_string()))
    );
    assert_eq!(out.rows()[2].partition_rank, 3);
    assert_eq!(
        out.rows()[2].cells[1],
        ProjectedCell::Present(Cell::Text("r1".to_string()))
    );
}

#[test]
fn zero_offset_large_offset_and_empty_input() {
    let budget = TableBudget::default();
    let table = attendance_table(budget);
    let spec = LagLeadSpec {
        partition_by: vec!["class".to_string()],
        order_by: vec![OrderKey {
            column: "day".to_string(),
            direction: SortDirection::Desc,
        }],
        retain_columns: vec!["present".to_string()],
        projections: vec![
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "self_val".to_string(),
                direction: OffsetDirection::Lag,
                offset: 0,
            },
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "far_lag".to_string(),
                direction: OffsetDirection::Lag,
                offset: 99,
            },
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "far_lead".to_string(),
                direction: OffsetDirection::Lead,
                offset: usize::MAX,
            },
        ],
        budget,
    };

    let out = project_lag_lead(&table, &spec).unwrap();
    for row in out.rows() {
        assert_eq!(row.cells[1], row.cells[0]);
        assert_eq!(row.cells[2], ProjectedCell::Absent);
        assert_eq!(row.cells[3], ProjectedCell::Absent);
    }

    // Empty input table preserves output schema and returns 0 rows.
    let empty = Table::empty(table.schema().to_vec(), budget).unwrap();
    let empty_out = project_lag_lead(&empty, &spec).unwrap();
    assert!(empty_out.rows().is_empty());
    assert_eq!(empty_out.schema().len(), 4);
}

#[test]
fn rejects_invalid_specs_and_enforces_exact_work_and_byte_boundaries() {
    let budget = TableBudget::default();
    let table = attendance_table(budget);

    // Missing column
    let missing_spec = LagLeadSpec {
        partition_by: vec!["nonexistent".to_string()],
        order_by: vec![OrderKey {
            column: "day".to_string(),
            direction: SortDirection::Asc,
        }],
        retain_columns: vec![],
        projections: vec![WindowProjection {
            source_column: "present".to_string(),
            output_name: "prev".to_string(),
            direction: OffsetDirection::Lag,
            offset: 1,
        }],
        budget,
    };
    assert_eq!(
        project_lag_lead(&table, &missing_spec),
        Err(LagLeadError::MissingColumn("nonexistent".to_string()))
    );

    // Empty order_by
    let empty_order = LagLeadSpec {
        partition_by: vec![],
        order_by: vec![],
        retain_columns: vec![],
        projections: vec![WindowProjection {
            source_column: "present".to_string(),
            output_name: "prev".to_string(),
            direction: OffsetDirection::Lag,
            offset: 1,
        }],
        budget,
    };
    assert_eq!(
        project_lag_lead(&table, &empty_order),
        Err(LagLeadError::EmptyOrderBy)
    );

    // Duplicate output column
    let dup_col = LagLeadSpec {
        partition_by: vec!["class".to_string()],
        order_by: vec![OrderKey {
            column: "day".to_string(),
            direction: SortDirection::Asc,
        }],
        retain_columns: vec!["present".to_string()],
        projections: vec![WindowProjection {
            source_column: "present".to_string(),
            output_name: "present".to_string(),
            direction: OffsetDirection::Lag,
            offset: 1,
        }],
        budget,
    };
    assert_eq!(
        project_lag_lead(&table, &dup_col),
        Err(LagLeadError::DuplicateOutputColumn("present".to_string()))
    );

    // Exact work & byte boundaries: succeed at exact used amount, fail at used - 1.
    let base_spec = LagLeadSpec {
        partition_by: vec!["class".to_string()],
        order_by: vec![OrderKey {
            column: "day".to_string(),
            direction: SortDirection::Asc,
        }],
        retain_columns: vec![
            "class".to_string(),
            "day".to_string(),
            "present".to_string(),
            "note".to_string(),
        ],
        projections: vec![
            WindowProjection {
                source_column: "present".to_string(),
                output_name: "prev_present".to_string(),
                direction: OffsetDirection::Lag,
                offset: 1,
            },
            WindowProjection {
                source_column: "note".to_string(),
                output_name: "next_note".to_string(),
                direction: OffsetDirection::Lead,
                offset: 1,
            },
        ],
        budget,
    };
    let ok = project_lag_lead(&table, &base_spec).unwrap();
    let exact_work = ok.work_used();
    let exact_bytes = ok.byte_size();

    let mut exact_work_spec = base_spec.clone();
    exact_work_spec.budget.max_work = exact_work;
    assert!(project_lag_lead(&table, &exact_work_spec).is_ok());

    let mut over_work_spec = base_spec.clone();
    over_work_spec.budget.max_work = exact_work - 1;
    assert!(matches!(
        project_lag_lead(&table, &over_work_spec),
        Err(LagLeadError::BudgetExceeded(_))
    ));

    let mut exact_bytes_spec = base_spec.clone();
    exact_bytes_spec.budget.max_bytes = exact_bytes;
    assert!(project_lag_lead(&table, &exact_bytes_spec).is_ok());

    let mut over_bytes_spec = base_spec;
    over_bytes_spec.budget.max_bytes = exact_bytes - 1;
    assert!(matches!(
        project_lag_lead(&table, &over_bytes_spec),
        Err(LagLeadError::BudgetExceeded(_))
    ));
}
