#![forbid(unsafe_code)]

#[path = "../src/asof_join_prototype.rs"]
mod asof_join_prototype;

use asof_join_prototype::{AsOfDirection, AsOfError, AsOfSpec, TiePolicy, asof_join};
use vilok::decimal::Decimal;
use vilok::table_prototype::{Cell, Column, ColumnKind, Table, TableBudget};

fn observations_table(rows: &[(&str, &str)]) -> Table {
    let budget = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: "obs_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "obs_time".into(),
                kind: ColumnKind::Number,
            },
        ],
        budget,
    )
    .unwrap();
    for &(id, time) in rows {
        t.add_row(
            vec![Cell::Text(id.into()), Cell::Number(time.into())],
            budget,
        )
        .unwrap();
    }
    t
}

fn measurements_table(rows: &[(&str, &str, &str)]) -> Table {
    let budget = TableBudget::default();
    let mut t = Table::empty(
        vec![
            Column {
                name: "meas_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "meas_time".into(),
                kind: ColumnKind::Number,
            },
            Column {
                name: "reading".into(),
                kind: ColumnKind::Number,
            },
        ],
        budget,
    )
    .unwrap();
    for &(id, time, reading) in rows {
        t.add_row(
            vec![
                Cell::Text(id.into()),
                Cell::Number(time.into()),
                Cell::Number(reading.into()),
            ],
            budget,
        )
        .unwrap();
    }
    t
}

#[test]
fn backward_asof_exact_equal_duplicates_tolerance_and_no_match() {
    let obs = observations_table(&[
        ("o1", "10.0"),
        ("o2", "12.5"),
        ("o3", "15.0"),
        ("o4", "5.0"),
        ("o5", "20.0"),
    ]);
    let meas = measurements_table(&[
        ("m1", "10", "100"),
        ("m2", "10.0", "105"),
        ("m3", "14.0", "140"),
    ]);
    let obs_snap = obs.clone();
    let meas_snap = meas.clone();

    let res = asof_join(
        &obs,
        &meas,
        &AsOfSpec {
            left_key: "obs_time".into(),
            right_key: "meas_time".into(),
            matched_column: "matched".into(),
            direction: AsOfDirection::Backward,
            tie_policy: TiePolicy::Last,
            tolerance: Decimal::parse("2.5").unwrap(),
            require_presorted_right: false,
            budget: TableBudget::default(),
            max_cells: 100,
        },
    )
    .unwrap();

    assert_eq!(obs, obs_snap);
    assert_eq!(meas, meas_snap);
    // o1 (10.0) -> exact match with duplicate m1/m2, TiePolicy::Last picks m2 (idx 1)
    // o2 (12.5) -> 12.5 - 10.0 = 2.5 (exact tolerance boundary), picks m2 (idx 1)
    // o3 (15.0) -> 15.0 - 14.0 = 1.0 <= 2.5, picks m3 (idx 2)
    // o4 (5.0)  -> no right <= 5.0 -> None
    // o5 (20.0) -> 20.0 - 14.0 = 6.0 > 2.5 -> None
    assert_eq!(
        res.matched_right_rows,
        vec![Some(1), Some(1), Some(2), None, None]
    );
    assert_eq!(res.table.rows()[0][2], Cell::Flag(true));
    assert_eq!(res.table.rows()[0][3], Cell::Text("m2".into()));
    assert_eq!(res.table.rows()[3][2], Cell::Flag(false));
    assert_eq!(res.table.rows()[3][5], Cell::Number("0".into()));
}

#[test]
fn forward_asof_with_date_keys_and_first_tie_policy() {
    let budget = TableBudget::default();
    let mut left = Table::empty(
        vec![
            Column {
                name: "event".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "event_date".into(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();
    left.add_row(
        vec![Cell::Text("e1".into()), Cell::Text("2026-03-01".into())],
        budget,
    )
    .unwrap();
    left.add_row(
        vec![Cell::Text("e2".into()), Cell::Text("2026-03-10".into())],
        budget,
    )
    .unwrap();

    let mut right = Table::empty(
        vec![
            Column {
                name: "log_id".into(),
                kind: ColumnKind::Text,
            },
            Column {
                name: "log_date".into(),
                kind: ColumnKind::Text,
            },
        ],
        budget,
    )
    .unwrap();
    right
        .add_row(
            vec![Cell::Text("l1".into()), Cell::Text("2026-03-03".into())],
            budget,
        )
        .unwrap();
    right
        .add_row(
            vec![Cell::Text("l2".into()), Cell::Text("2026-03-03".into())],
            budget,
        )
        .unwrap();

    let res = asof_join(
        &left,
        &right,
        &AsOfSpec {
            left_key: "event_date".into(),
            right_key: "log_date".into(),
            matched_column: "matched".into(),
            direction: AsOfDirection::Forward,
            tie_policy: TiePolicy::First,
            tolerance: Decimal::parse("2").unwrap(),
            require_presorted_right: true,
            budget,
            max_cells: 50,
        },
    )
    .unwrap();

    assert_eq!(res.matched_right_rows, vec![Some(0), None]);
}

#[test]
fn invalid_schemas_and_cap_exhaustion() {
    let obs = observations_table(&[("o1", "10"), ("o2", "11")]);
    let meas = measurements_table(&[("m1", "10", "50")]);

    let missing = asof_join(
        &obs,
        &meas,
        &AsOfSpec {
            left_key: "missing".into(),
            right_key: "meas_time".into(),
            matched_column: "matched".into(),
            direction: AsOfDirection::Backward,
            tie_policy: TiePolicy::Last,
            tolerance: Decimal::ZERO,
            require_presorted_right: false,
            budget: TableBudget::default(),
            max_cells: 100,
        },
    )
    .unwrap_err();
    assert!(matches!(missing, AsOfError::MissingColumn { .. }));

    let cell_cap = asof_join(
        &obs,
        &meas,
        &AsOfSpec {
            left_key: "obs_time".into(),
            right_key: "meas_time".into(),
            matched_column: "matched".into(),
            direction: AsOfDirection::Backward,
            tie_policy: TiePolicy::Last,
            tolerance: Decimal::ZERO,
            require_presorted_right: false,
            budget: TableBudget::default(),
            max_cells: 2,
        },
    )
    .unwrap_err();
    assert!(matches!(cell_cap, AsOfError::BudgetExhausted(_)));
}
