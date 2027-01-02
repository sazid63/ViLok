#![forbid(unsafe_code)]

#[path = "../src/table_anti_join_prototype.rs"]
mod table_anti_join_prototype;

use table_anti_join_prototype::anti_join;
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn num_text_table(key: &str, name: &str, rows: &[(&str, &str)]) -> Table {
    let b = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: key.into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: name.into(),
                kind: ColumnKind::Text,
            },
        ],
        b,
    )
    .unwrap();
    for &(k, v) in rows {
        t.add_row(vec![Cell::Number(k.into()), Cell::Text(v.into())], b)
            .unwrap();
    }
    t
}

#[test]
fn unmatched_rows_preserve_left_order_and_exact_decimal_duplicates() {
    let left = num_text_table(
        "id",
        "item",
        &[
            ("2", "A"),
            ("1", "B"),
            ("2.0", "C"),
            ("4", "D"),
            ("4.00", "E"),
            ("3", "F"),
        ],
    );
    let right = num_text_table("customer", "item", &[("1", "x"), ("2.00", "y"), ("2", "z")]);

    let out = anti_join(&left, "id", &right, "customer", TableBudget::default(), 20).unwrap();
    let items: Vec<_> = out.rows().iter().map(|r| &r[1]).collect();
    assert_eq!(
        items,
        vec![
            &Cell::Text("D".into()),
            &Cell::Text("E".into()),
            &Cell::Text("F".into()),
        ]
    );
    assert_eq!(out.schema(), left.schema());
    assert_eq!(left.row_count(), 6);
    assert_eq!(right.row_count(), 3);
}

#[test]
fn empty_tables_and_text_flag_keys() {
    let empty_left = num_text_table("id", "item", &[]);
    let empty_right = num_text_table("customer", "name", &[]);
    let non_empty = num_text_table("id", "item", &[("1", "a"), ("2", "b")]);
    let b = TableBudget::default();

    assert_eq!(
        anti_join(&empty_left, "id", &empty_right, "customer", b, 0)
            .unwrap()
            .row_count(),
        0
    );
    assert_eq!(
        anti_join(&empty_left, "id", &non_empty, "id", b, 10)
            .unwrap()
            .row_count(),
        0
    );
    let kept = anti_join(&non_empty, "id", &empty_right, "customer", b, 10).unwrap();
    assert_eq!(kept, non_empty);

    // Exact text matching (no case folding)
    let text_left = num_text_table("id", "tag", &[("1", "x"), ("2", "X")]);
    let text_right = num_text_table("id", "label", &[("3", "x")]);
    let text_out = anti_join(&text_left, "tag", &text_right, "label", b, 10).unwrap();
    assert_eq!(text_out.row_count(), 1);
    assert_eq!(text_out.cell(1, "tag").unwrap(), &Cell::Text("X".into()));

    // Flag keys
    let mut flag_left = Table::empty(
        vec![Column {
            name: "ok".into(),
            kind: ColumnKind::Flag,
        }],
        b,
    )
    .unwrap();
    flag_left.add_row(vec![Cell::Flag(true)], b).unwrap();
    flag_left.add_row(vec![Cell::Flag(false)], b).unwrap();
    let mut flag_right = Table::empty(
        vec![Column {
            name: "done".into(),
            kind: ColumnKind::Flag,
        }],
        b,
    )
    .unwrap();
    flag_right.add_row(vec![Cell::Flag(true)], b).unwrap();
    let flag_out = anti_join(&flag_left, "ok", &flag_right, "done", b, 10).unwrap();
    assert_eq!(flag_out.row_count(), 1);
    assert_eq!(flag_out.cell(1, "ok").unwrap(), &Cell::Flag(false));
}

#[test]
fn incompatible_schemas_and_invalid_number_keys_fail() {
    let left = num_text_table("id", "item", &[("1", "a")]);
    let right = num_text_table("customer", "name", &[("1", "b")]);
    let b = TableBudget::default();

    for (lk, rk) in [("missing", "customer"), ("id", "missing"), ("id", "name")] {
        assert!(anti_join(&left, lk, &right, rk, b, 10).is_err());
    }

    let large = num_text_table("id", "item", &[("999999999999999999999", "large")]);
    assert!(anti_join(&large, "id", &right, "customer", b, 10).is_err());
}

#[test]
fn budget_stops_leave_inputs_unchanged() {
    let left = num_text_table(
        "id",
        "item",
        &[("1", "alpha"), ("2", "bravo"), ("3", "charlie")],
    );
    let right = num_text_table("id", "name", &[("3", "charlie")]);
    let b = TableBudget::default();

    for (cap, cells) in [
        (TableBudget { max_rows: 1, ..b }, 20),
        (b, 3),
        (TableBudget { max_bytes: 12, ..b }, 20),
        (TableBudget { max_work: 5, ..b }, 20),
    ] {
        assert!(anti_join(&left, "id", &right, "id", cap, cells).is_err());
        assert_eq!(left.row_count(), 3);
        assert_eq!(right.row_count(), 1);
    }
}
