#![forbid(unsafe_code)]

#[path = "../src/table_batch_update_prototype.rs"]
mod table_batch_update_prototype;

use table_batch_update_prototype::{CellUpdate, DuplicatePolicy, batch_update};
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn sample_table() -> Table {
    let b = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: "item".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "price".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "paid".into(),
                kind: ColumnKind::Flag,
            },
        ],
        b,
    )
    .unwrap();
    t.add_row(
        vec![
            Cell::Text("coffee".into()),
            Cell::Number("2.50".into()),
            Cell::Flag(false),
        ],
        b,
    )
    .unwrap();
    t.add_row(
        vec![
            Cell::Text("tea".into()),
            Cell::Number("1.75".into()),
            Cell::Flag(true),
        ],
        b,
    )
    .unwrap();
    t
}

#[test]
fn mixed_validity_batch_is_all_or_nothing() {
    let mut t = sample_table();
    let before = t.clone();
    let b = TableBudget::default();

    let bad_batches = [
        vec![
            CellUpdate {
                row: 1,
                column: "paid",
                value: Cell::Flag(true),
            },
            CellUpdate {
                row: 3,
                column: "paid",
                value: Cell::Flag(false),
            },
        ],
        vec![
            CellUpdate {
                row: 1,
                column: "item",
                value: Cell::Text("latte".into()),
            },
            CellUpdate {
                row: 2,
                column: "missing",
                value: Cell::Text("x".into()),
            },
        ],
        vec![
            CellUpdate {
                row: 1,
                column: "price",
                value: Cell::Number("3.00".into()),
            },
            CellUpdate {
                row: 2,
                column: "price",
                value: Cell::Text("not-num".into()),
            },
        ],
    ];

    for batch in bad_batches {
        assert!(batch_update(&mut t, &batch, DuplicatePolicy::Reject, b).is_err());
        assert_eq!(t, before);
    }
}

#[test]
fn duplicate_target_policies_and_exact_decimals() {
    let mut t = sample_table();
    let before = t.clone();
    let b = TableBudget::default();

    let dup = [
        CellUpdate {
            row: 1,
            column: "price",
            value: Cell::Number("3.00".into()),
        },
        CellUpdate {
            row: 1,
            column: "price",
            value: Cell::Number("3.25".into()),
        },
    ];
    assert!(batch_update(&mut t, &dup, DuplicatePolicy::Reject, b).is_err());
    assert_eq!(t, before);

    // Earlier invalid duplicate still fails even under LastWriteWins.
    let invalid_first = [
        CellUpdate {
            row: 1,
            column: "price",
            value: Cell::Number("1e3".into()),
        },
        CellUpdate {
            row: 1,
            column: "price",
            value: Cell::Number("3.25".into()),
        },
    ];
    assert!(batch_update(&mut t, &invalid_first, DuplicatePolicy::LastWriteWins, b).is_err());
    assert_eq!(t, before);

    let work = batch_update(&mut t, &dup, DuplicatePolicy::LastWriteWins, b).unwrap();
    assert!(work > 0);
    assert_eq!(t.cell(1, "price").unwrap(), &Cell::Number("3.25".into()));

    // Out-of-range exact decimal is rejected atomically.
    let too_big = [CellUpdate {
        row: 2,
        column: "price",
        value: Cell::Number("9223372036854775808".into()),
    }];
    let snapshot = t.clone();
    assert!(batch_update(&mut t, &too_big, DuplicatePolicy::Reject, b).is_err());
    assert_eq!(t, snapshot);
}

#[test]
fn near_limit_retained_rows_and_budget_accounting() {
    let mut t = sample_table();
    // Retained bytes: 13 schema + 19 cell = 32 bytes.
    let tight = TableBudget {
        max_bytes: 33,
        max_cell_bytes: 8,
        max_work: 200,
        ..TableBudget::default()
    };

    // Shrinks row 1 ("coffee" -> "chai", -2) and grows row 2 ("tea" -> "matcha", +3): net 33 bytes.
    let swap = [
        CellUpdate {
            row: 1,
            column: "item",
            value: Cell::Text("chai".into()),
        },
        CellUpdate {
            row: 2,
            column: "item",
            value: Cell::Text("matcha".into()),
        },
    ];
    let used = batch_update(&mut t, &swap, DuplicatePolicy::Reject, tight).unwrap();
    assert!(used <= tight.max_work);
    assert_eq!(t.cell(1, "item").unwrap(), &Cell::Text("chai".into()));
    assert_eq!(t.cell(2, "item").unwrap(), &Cell::Text("matcha".into()));

    let snapshot = t.clone();
    // Exceeds max_bytes (21 > 20), max_cell_bytes (9 > 8), and max_work (5 < retained scan).
    for (budget, val) in [
        (tight, "matchaa"),
        (tight, "too-long!"),
        (
            TableBudget {
                max_work: 5,
                ..tight
            },
            "ok",
        ),
    ] {
        let fail = [CellUpdate {
            row: 2,
            column: "item",
            value: Cell::Text(val.into()),
        }];
        assert!(batch_update(&mut t, &fail, DuplicatePolicy::Reject, budget).is_err());
        assert_eq!(t, snapshot);
    }
}
