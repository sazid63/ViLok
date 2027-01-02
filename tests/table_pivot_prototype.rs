#![forbid(unsafe_code)]

#[path = "../src/table_pivot_prototype.rs"]
mod table_pivot_prototype;

use table_pivot_prototype::{PivotAgg, PivotLimits, pivot_table};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn sales_table(rows: &[(&str, &str, &str)]) -> Table {
    let b = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: "store".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "item".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "amount".into(),
                kind: ColumnKind::Number,
            },
        ],
        b,
    )
    .unwrap();
    for &(s, i, a) in rows {
        t.add_row(
            vec![
                Cell::Text(s.into()),
                Cell::Text(i.into()),
                Cell::Number(a.into()),
            ],
            b,
        )
        .unwrap();
    }
    t
}

#[test]
fn stable_order_duplicate_keys_missing_cells_and_exact_totals() {
    let t = sales_table(&[
        ("south", "tea", "1.25"),
        ("north", "coffee", "2.50"),
        ("south", "tea", "0.75"),
        ("north", "tea", "1.00"),
    ]);
    let limits = PivotLimits::default();
    let sum = pivot_table(&t, "store", "item", "amount", PivotAgg::Sum, limits).unwrap();
    assert_eq!(
        sum.schema()
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        vec!["store", "tea", "coffee"]
    );
    assert_eq!(
        sum.rows(),
        &[
            vec![
                Cell::Text("south".into()),
                Cell::Number("2".into()),
                Cell::Number("0".into()),
            ],
            vec![
                Cell::Text("north".into()),
                Cell::Number("1".into()),
                Cell::Number("2.5".into()),
            ],
        ]
    );

    let count = pivot_table(&t, "store", "item", "amount", PivotAgg::Count, limits).unwrap();
    assert_eq!(
        count.rows(),
        &[
            vec![
                Cell::Text("south".into()),
                Cell::Number("2".into()),
                Cell::Number("0".into()),
            ],
            vec![
                Cell::Text("north".into()),
                Cell::Number("1".into()),
                Cell::Number("1".into()),
            ],
        ]
    );
}

#[test]
fn empty_table_and_canonical_numeric_column_keys() {
    let limits = PivotLimits::default();
    let empty = sales_table(&[]);
    let out = pivot_table(&empty, "store", "item", "amount", PivotAgg::Sum, limits).unwrap();
    assert_eq!(out.row_count(), 0);
    assert_eq!(out.schema().len(), 1);
    assert_eq!(out.schema()[0].name, "store");

    // Numeric column keys "2" and "2.0" map to one column "2".
    let b = TableBudget::default();
    let mut num_cols = Table::empty(
        vec![
            Column {
                name: "k".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "bucket".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "val".into(),
                kind: ColumnKind::Number,
            },
        ],
        b,
    )
    .unwrap();
    num_cols
        .add_row(
            vec![
                Cell::Text("r1".into()),
                Cell::Number("2".into()),
                Cell::Number("1.5".into()),
            ],
            b,
        )
        .unwrap();
    num_cols
        .add_row(
            vec![
                Cell::Text("r1".into()),
                Cell::Number("2.0".into()),
                Cell::Number("2.5".into()),
            ],
            b,
        )
        .unwrap();
    // Numeric column keys "2" and "2.0" map to one valid identifier column "n_c".
    let pivoted = pivot_table(&num_cols, "k", "bucket", "val", PivotAgg::Sum, limits).unwrap();
    assert_eq!(pivoted.schema().len(), 2);
    assert_eq!(pivoted.cell(1, "n_c").unwrap(), &Cell::Number("4".into()));
}

#[test]
fn rejects_incompatible_kinds_and_budget_exhaustion() {
    let t = sales_table(&[
        ("south", "tea", "1"),
        ("north", "coffee", "2"),
        ("east", "juice", "3"),
    ]);
    let limits = PivotLimits::default();

    assert!(pivot_table(&t, "store", "item", "item", PivotAgg::Sum, limits).is_err());
    assert!(pivot_table(&t, "missing", "item", "amount", PivotAgg::Sum, limits).is_err());

    let key_cap = PivotLimits {
        max_unique_keys: 2,
        ..limits
    };
    assert!(pivot_table(&t, "store", "item", "amount", PivotAgg::Sum, key_cap).is_err());

    let cell_cap = PivotLimits {
        max_cells: 6,
        ..limits
    };
    assert!(pivot_table(&t, "store", "item", "amount", PivotAgg::Sum, cell_cap).is_err());

    let work_cap = PivotLimits {
        budget: TableBudget {
            max_work: 5,
            ..TableBudget::default()
        },
        ..limits
    };
    assert!(pivot_table(&t, "store", "item", "amount", PivotAgg::Sum, work_cap).is_err());
}
