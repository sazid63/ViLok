#![forbid(unsafe_code)]

#[path = "../src/table_keyed_diff_prototype.rs"]
mod table_keyed_diff_prototype;

use table_keyed_diff_prototype::diff_tables;
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn ledger(rows: &[(&str, &str, bool)]) -> Table {
    let b = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: "id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "amount".into(),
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
    for &(id, amt, paid) in rows {
        t.add_row(
            vec![
                Cell::Text(id.into()),
                Cell::Number(amt.into()),
                Cell::Flag(paid),
            ],
            b,
        )
        .unwrap();
    }
    t
}

#[test]
fn empty_and_reorder_only_tables_produce_empty_diff() {
    let b = TableBudget::default();
    let empty = ledger(&[]);
    let empty_diff = diff_tables(&empty, &empty, "id", b, 10).unwrap();
    assert!(empty_diff.added.is_empty());
    assert!(empty_diff.removed.is_empty());
    assert!(empty_diff.changed.is_empty());

    let t1 = ledger(&[("a", "10.5", true), ("b", "2.00", false)]);
    let t2 = ledger(&[("b", "2", false), ("a", "10.50", true)]);
    let reordered = diff_tables(&t1, &t2, "id", b, 10).unwrap();
    assert!(reordered.added.is_empty());
    assert!(reordered.removed.is_empty());
    assert!(reordered.changed.is_empty());
}

#[test]
fn inserted_removed_and_changed_decimals_booleans_keep_order() {
    let b = TableBudget::default();
    let before = ledger(&[
        ("k1", "1.00", false),
        ("k2", "2.50", true),
        ("k3", "3.00", false),
        ("k4", "4.00", true),
    ]);
    let after = ledger(&[
        ("k5", "5.00", true),
        ("k4", "4", true),
        ("k2", "2.75", true),
        ("k1", "1", true),
        ("k6", "6.00", false),
    ]);

    let diff = diff_tables(&before, &after, "id", b, 10).unwrap();
    assert_eq!(
        diff.added,
        vec![Cell::Text("k5".into()), Cell::Text("k6".into())]
    );
    assert_eq!(diff.removed, vec![Cell::Text("k3".into())]);
    assert_eq!(
        diff.changed,
        vec![Cell::Text("k2".into()), Cell::Text("k1".into())]
    );
    assert!(diff.work_used > 0);
}

#[test]
fn rejects_duplicate_keys_and_incompatible_schemas() {
    let b = TableBudget::default();
    let dup = ledger(&[("k1", "1", true), ("k1", "2", false)]);
    let clean = ledger(&[("k1", "1", true)]);
    assert!(diff_tables(&dup, &clean, "id", b, 10).is_err());
    assert!(diff_tables(&clean, &dup, "id", b, 10).is_err());

    let other_schema = Table::empty(
        vec![Column {
            name: "id".into(),
            kind: ColumnKind::Number,
        }],
        b,
    )
    .unwrap();
    assert!(diff_tables(&clean, &other_schema, "id", b, 10).is_err());
    assert!(diff_tables(&clean, &clean, "missing", b, 10).is_err());

    // Exact numeric key canonicalization catches duplicate "2" and "2.0".
    let mut num_dup = Table::empty(
        vec![Column {
            name: "id".into(),
            kind: ColumnKind::Number,
        }],
        b,
    )
    .unwrap();
    num_dup.add_row(vec![Cell::Number("2".into())], b).unwrap();
    num_dup
        .add_row(vec![Cell::Number("2.0".into())], b)
        .unwrap();
    assert!(diff_tables(&num_dup, &num_dup, "id", b, 10).is_err());
}

#[test]
fn capacity_boundaries_fail_cleanly() {
    let before = ledger(&[("k1", "1", true), ("k2", "2", false)]);
    let after = ledger(&[("k3", "3", true), ("k4", "4", false)]);
    let b = TableBudget::default();

    assert!(diff_tables(&before, &after, "id", b, 3).is_err());
    assert!(diff_tables(&before, &after, "id", TableBudget { max_bytes: 5, ..b }, 10,).is_err());
    assert!(diff_tables(&before, &after, "id", TableBudget { max_work: 5, ..b }, 10,).is_err());
    assert!(diff_tables(&before, &after, "id", b, 4).is_ok());
}
