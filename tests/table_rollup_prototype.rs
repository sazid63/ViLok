#![forbid(unsafe_code)]

#[path = "../src/table_rollup_prototype.rs"]
mod table_rollup_prototype;

use table_rollup_prototype::{
    RollupAggregate, RollupError, RollupKeyCell, RollupSpec, rollup_table,
};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn expenses_table(budget: TableBudget) -> Table {
    let mut t = Table::empty(
        vec![
            Column {
                name: "category".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "month".to_string(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "amount".to_string(),
                kind: ColumnKind::Number,
            },
        ],
        budget,
    )
    .unwrap();

    // Includes duplicate (category, month) keys and exact decimals.
    for row in [
        vec![
            Cell::Text("food".to_string()),
            Cell::Text("2027-01".to_string()),
            Cell::Number("10.50".to_string()),
        ],
        vec![
            Cell::Text("travel".to_string()),
            Cell::Text("2027-01".to_string()),
            Cell::Number("40.00".to_string()),
        ],
        vec![
            Cell::Text("food".to_string()),
            Cell::Text("2027-01".to_string()),
            Cell::Number("4.75".to_string()),
        ],
        vec![
            Cell::Text("food".to_string()),
            Cell::Text("2027-02".to_string()),
            Cell::Number("20.00".to_string()),
        ],
        vec![
            Cell::Text("travel".to_string()),
            Cell::Text("2027-02".to_string()),
            Cell::Number("15.25".to_string()),
        ],
    ] {
        t.add_row(row, budget).unwrap();
    }
    t
}

fn default_spec(budget: TableBudget) -> RollupSpec {
    RollupSpec {
        group_keys: vec!["category".to_string(), "month".to_string()],
        aggregates: vec![
            RollupAggregate::Count {
                output_name: "rows".to_string(),
            },
            RollupAggregate::Sum {
                source_column: "amount".to_string(),
                output_name: "total_amount".to_string(),
            },
            RollupAggregate::Min {
                source_column: "amount".to_string(),
                output_name: "min_amount".to_string(),
            },
            RollupAggregate::Max {
                source_column: "amount".to_string(),
                output_name: "max_amount".to_string(),
            },
        ],
        budget,
    }
}

#[test]
fn expenses_rollup_by_category_and_month_conserves_totals_immutably() {
    let budget = TableBudget::default();
    let table = expenses_table(budget);
    let snapshot = table.clone();

    let out = rollup_table(&table, &default_spec(budget)).unwrap();
    assert_eq!(table, snapshot);

    // Expected order (first-seen food then travel, depth-first):
    // 0: (food, 2027-01) -> count=2, sum=15.25, min=4.75, max=10.5
    // 1: (food, 2027-02) -> count=1, sum=20, min=20, max=20
    // 2: (food, Subtotal) -> count=3, sum=35.25, min=4.75, max=20
    // 3: (travel, 2027-01) -> count=1, sum=40, min=40, max=40
    // 4: (travel, 2027-02) -> count=1, sum=15.25, min=15.25, max=15.25
    // 5: (travel, Subtotal) -> count=2, sum=55.25, min=15.25, max=40
    // 6: (Subtotal, Subtotal) -> count=5, sum=90.5, min=4.75, max=40
    assert_eq!(out.rows().len(), 7);

    assert_eq!(out.rows()[0].prefix_len, 2);
    assert!(!out.rows()[0].is_subtotal);
    assert_eq!(
        out.rows()[0].keys,
        vec![
            RollupKeyCell::Value(Cell::Text("food".to_string())),
            RollupKeyCell::Value(Cell::Text("2027-01".to_string())),
        ]
    );
    assert_eq!(
        out.rows()[0].aggregates,
        vec![
            Cell::Number("2".to_string()),
            Cell::Number("15.25".to_string()),
            Cell::Number("4.75".to_string()),
            Cell::Number("10.5".to_string()),
        ]
    );

    assert_eq!(out.rows()[2].prefix_len, 1);
    assert!(out.rows()[2].is_subtotal);
    assert_eq!(
        out.rows()[2].keys,
        vec![
            RollupKeyCell::Value(Cell::Text("food".to_string())),
            RollupKeyCell::Subtotal,
        ]
    );
    assert_eq!(
        out.rows()[2].aggregates[1],
        Cell::Number("35.25".to_string())
    );

    assert_eq!(out.rows()[5].prefix_len, 1);
    assert!(out.rows()[5].is_subtotal);
    assert_eq!(
        out.rows()[5].aggregates[1],
        Cell::Number("55.25".to_string())
    );

    // Grand total conservation: 35.25 + 55.25 == 90.5, count 3 + 2 == 5.
    let grand = &out.rows()[6];
    assert_eq!(grand.prefix_len, 0);
    assert!(grand.is_subtotal);
    assert_eq!(
        grand.keys,
        vec![RollupKeyCell::Subtotal, RollupKeyCell::Subtotal]
    );
    assert_eq!(
        grand.aggregates,
        vec![
            Cell::Number("5".to_string()),
            Cell::Number("90.5".to_string()),
            Cell::Number("4.75".to_string()),
            Cell::Number("40".to_string()),
        ]
    );
}

#[test]
fn empty_string_cells_remain_distinct_from_explicit_subtotal_marker() {
    let budget = TableBudget::default();
    let mut t = Table::empty(expenses_table(budget).schema().to_vec(), budget).unwrap();
    t.add_row(
        vec![
            Cell::Text("".to_string()),
            Cell::Text("".to_string()),
            Cell::Number("12.00".to_string()),
        ],
        budget,
    )
    .unwrap();
    t.add_row(
        vec![
            Cell::Text("".to_string()),
            Cell::Text("2027-01".to_string()),
            Cell::Number("8.00".to_string()),
        ],
        budget,
    )
    .unwrap();

    let out = rollup_table(&t, &default_spec(budget)).unwrap();
    // Detail ("", ""), Detail ("", "2027-01"), Subtotal ("", Subtotal), Grand (Subtotal, Subtotal)
    assert_eq!(out.rows().len(), 4);
    assert_eq!(
        out.rows()[0].keys,
        vec![
            RollupKeyCell::Value(Cell::Text("".to_string())),
            RollupKeyCell::Value(Cell::Text("".to_string())),
        ]
    );
    assert!(!out.rows()[0].is_subtotal);

    assert_eq!(
        out.rows()[2].keys,
        vec![
            RollupKeyCell::Value(Cell::Text("".to_string())),
            RollupKeyCell::Subtotal,
        ]
    );
    assert!(out.rows()[2].is_subtotal);
    assert_eq!(out.rows()[2].aggregates[1], Cell::Number("20".to_string()));

    assert_eq!(
        out.rows()[3].keys,
        vec![RollupKeyCell::Subtotal, RollupKeyCell::Subtotal]
    );
    assert_eq!(out.rows()[3].aggregates[1], Cell::Number("20".to_string()));
}

#[test]
fn empty_input_and_invalid_specs_and_overflow_refuse_without_partial_results() {
    let budget = TableBudget::default();
    let empty = Table::empty(expenses_table(budget).schema().to_vec(), budget).unwrap();
    let empty_out = rollup_table(&empty, &default_spec(budget)).unwrap();
    assert!(empty_out.rows().is_empty());
    assert_eq!(empty_out.key_schema().len(), 2);
    assert_eq!(empty_out.aggregate_schema().len(), 4);

    // Non-numeric sum column
    let mut bad_agg = default_spec(budget);
    bad_agg.aggregates = vec![RollupAggregate::Sum {
        source_column: "category".to_string(),
        output_name: "bad".to_string(),
    }];
    assert_eq!(
        rollup_table(&empty, &bad_agg),
        Err(RollupError::NonNumericAggregateColumn {
            column: "category".to_string(),
            actual: ColumnKind::Text,
        })
    );

    // Duplicate group key
    let mut dup_gk = default_spec(budget);
    dup_gk.group_keys = vec!["category".to_string(), "category".to_string()];
    assert_eq!(
        rollup_table(&empty, &dup_gk),
        Err(RollupError::DuplicateGroupKey("category".to_string()))
    );

    // Arithmetic overflow on i128::MAX + 1 refuses cleanly without partial results.
    let mut overflow_tbl = Table::empty(expenses_table(budget).schema().to_vec(), budget).unwrap();
    let max_i128 = i128::MAX.to_string();
    overflow_tbl
        .add_row(
            vec![
                Cell::Text("ops".to_string()),
                Cell::Text("2027-01".to_string()),
                Cell::Number(max_i128),
            ],
            budget,
        )
        .unwrap();
    overflow_tbl
        .add_row(
            vec![
                Cell::Text("ops".to_string()),
                Cell::Text("2027-01".to_string()),
                Cell::Number("1".to_string()),
            ],
            budget,
        )
        .unwrap();
    assert!(matches!(
        rollup_table(&overflow_tbl, &default_spec(budget)),
        Err(RollupError::ArithmeticOverflow(_))
    ));
}

#[test]
fn enforces_exact_output_row_work_and_byte_boundaries() {
    let budget = TableBudget::default();
    let table = expenses_table(budget);
    let base = default_spec(budget);
    let ok = rollup_table(&table, &base).unwrap();

    // Exact output row bound: 7 succeeds, 6 fails.
    let mut exact_rows = base.clone();
    exact_rows.budget.max_rows = 7;
    assert!(rollup_table(&table, &exact_rows).is_ok());

    let mut over_rows = base.clone();
    over_rows.budget.max_rows = 6;
    assert!(matches!(
        rollup_table(&table, &over_rows),
        Err(RollupError::BudgetExceeded(_))
    ));

    // Exact work bound.
    let exact_work = ok.work_used();
    let mut exact_work_spec = base.clone();
    exact_work_spec.budget.max_work = exact_work;
    assert!(rollup_table(&table, &exact_work_spec).is_ok());

    let mut over_work_spec = base.clone();
    over_work_spec.budget.max_work = exact_work - 1;
    assert!(matches!(
        rollup_table(&table, &over_work_spec),
        Err(RollupError::BudgetExceeded(_))
    ));

    // Exact byte bound.
    let exact_bytes = ok.byte_size();
    let mut exact_bytes_spec = base.clone();
    exact_bytes_spec.budget.max_bytes = exact_bytes;
    assert!(rollup_table(&table, &exact_bytes_spec).is_ok());

    let mut over_bytes_spec = base;
    over_bytes_spec.budget.max_bytes = exact_bytes - 1;
    assert!(matches!(
        rollup_table(&table, &over_bytes_spec),
        Err(RollupError::BudgetExceeded(_))
    ));
}
