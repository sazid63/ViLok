#![forbid(unsafe_code)]

#[path = "../src/rank_prototype.rs"]
mod rank_prototype;

use rank_prototype::{
    Decimal, InputRow, KeyValue, OrderKey, RankError, RankLimits, SortDirection, TiePolicy,
    compute_ranks,
};
use std::collections::BTreeMap;

fn dec(m: i128, s: u32) -> KeyValue {
    KeyValue::Decimal(Decimal::new(m, s).unwrap())
}

fn txt(s: &str) -> KeyValue {
    KeyValue::Text(s.to_string())
}

fn row(pairs: Vec<(&str, KeyValue)>) -> InputRow {
    let mut values = BTreeMap::new();
    for (k, v) in pairs {
        values.insert(k.to_string(), v);
    }
    InputRow { values }
}

#[test]
fn empty_input_returns_empty_result_with_explicit_policy() {
    let res = compute_ranks(
        &[],
        &["dept".to_string()],
        &[OrderKey {
            name: "score".to_string(),
            direction: SortDirection::Desc,
        }],
        &RankLimits::default(),
    )
    .unwrap();
    assert_eq!(res.tie_policy, TiePolicy::StableInputIndex);
    assert!(res.rows.is_empty());
    assert_eq!(res.partition_count, 0);
    assert_eq!(res.comparisons, 0);
}

#[test]
fn ties_all_equal_and_negative_exact_decimals_preserve_input_order() {
    let rows = vec![
        row(vec![("dept", txt("A")), ("score", dec(-150, 2))]), // -1.50
        row(vec![("dept", txt("A")), ("score", dec(-20, 1))]),  // -2.0 (lowest)
        row(vec![("dept", txt("A")), ("score", dec(-15, 1))]),  // -1.5 (ties row 0)
        row(vec![("dept", txt("A")), ("score", dec(300, 2))]),  // 3.00 (highest)
    ];

    let res = compute_ranks(
        &rows,
        &["dept".to_string()],
        &[OrderKey {
            name: "score".to_string(),
            direction: SortDirection::Asc,
        }],
        &RankLimits::default(),
    )
    .unwrap();
    assert_eq!(res.partition_count, 1);
    assert!(res.comparisons > 0);
    assert_eq!(res.rows[0].input_index, 0);
    assert_eq!((res.rows[0].rank, res.rows[0].dense_rank), (2, 2));
    assert_eq!((res.rows[1].rank, res.rows[1].dense_rank), (1, 1));
    assert_eq!((res.rows[2].rank, res.rows[2].dense_rank), (2, 2));
    assert_eq!((res.rows[3].rank, res.rows[3].dense_rank), (4, 3));

    // All-equal values
    let equal_rows = vec![
        row(vec![("name", txt("x"))]),
        row(vec![("name", txt("x"))]),
        row(vec![("name", txt("x"))]),
    ];
    let eq_res = compute_ranks(
        &equal_rows,
        &[],
        &[OrderKey {
            name: "name".to_string(),
            direction: SortDirection::Desc,
        }],
        &RankLimits::default(),
    )
    .unwrap();
    assert!(eq_res.rows.iter().all(|r| r.rank == 1 && r.dense_rank == 1));
}

#[test]
fn multiple_partitions_interleaved_preserve_original_row_order() {
    let rows = vec![
        row(vec![("dept", txt("eng")), ("score", dec(100, 0))]),
        row(vec![("dept", txt("ops")), ("score", dec(50, 0))]),
        row(vec![("dept", txt("eng")), ("score", dec(200, 0))]),
        row(vec![("dept", txt("ops")), ("score", dec(50, 0))]),
    ];
    let res = compute_ranks(
        &rows,
        &["dept".to_string()],
        &[OrderKey {
            name: "score".to_string(),
            direction: SortDirection::Desc,
        }],
        &RankLimits::default(),
    )
    .unwrap();
    assert_eq!(res.partition_count, 2);
    assert_eq!((res.rows[0].rank, res.rows[0].dense_rank), (2, 2));
    assert_eq!((res.rows[1].rank, res.rows[1].dense_rank), (1, 1));
    assert_eq!((res.rows[2].rank, res.rows[2].dense_rank), (1, 1));
    assert_eq!((res.rows[3].rank, res.rows[3].dense_rank), (1, 1));
}

#[test]
fn rejects_missing_keys_kind_mismatches_and_limits() {
    let mismatch = vec![row(vec![("k", dec(1, 0))]), row(vec![("k", txt("one"))])];
    assert_eq!(
        compute_ranks(
            &mismatch,
            &[],
            &[OrderKey {
                name: "k".to_string(),
                direction: SortDirection::Asc,
            }],
            &RankLimits::default(),
        ),
        Err(RankError::KeyKindMismatch {
            key: "k".to_string(),
            expected: "decimal",
            found: "text",
        })
    );

    let missing = vec![row(vec![("other", dec(1, 0))])];
    assert_eq!(
        compute_ranks(&missing, &["k".to_string()], &[], &RankLimits::default()),
        Err(RankError::MissingKey {
            row: 0,
            key: "k".to_string(),
        })
    );

    let many = vec![
        row(vec![("p", txt("a")), ("k", dec(1, 0))]),
        row(vec![("p", txt("b")), ("k", dec(2, 0))]),
    ];
    assert_eq!(
        compute_ranks(
            &many,
            &["p".to_string()],
            &[OrderKey {
                name: "k".to_string(),
                direction: SortDirection::Asc,
            }],
            &RankLimits {
                max_rows: 1,
                ..RankLimits::default()
            },
        ),
        Err(RankError::RowLimitExceeded {
            found: 2,
            max_rows: 1,
        })
    );
    assert_eq!(
        compute_ranks(
            &many,
            &["p".to_string()],
            &[OrderKey {
                name: "k".to_string(),
                direction: SortDirection::Asc,
            }],
            &RankLimits {
                max_partitions: 1,
                ..RankLimits::default()
            },
        ),
        Err(RankError::PartitionLimitExceeded { max_partitions: 1 })
    );

    let work_rows = vec![
        row(vec![("k", dec(3, 0))]),
        row(vec![("k", dec(2, 0))]),
        row(vec![("k", dec(1, 0))]),
    ];
    assert_eq!(
        compute_ranks(
            &work_rows,
            &[],
            &[OrderKey {
                name: "k".to_string(),
                direction: SortDirection::Asc,
            }],
            &RankLimits {
                max_comparisons: 1,
                ..RankLimits::default()
            },
        ),
        Err(RankError::WorkLimitExceeded { max_comparisons: 1 })
    );
}

#[test]
fn tie_detection_and_fallible_sort_share_comparison_budget() {
    let rows = vec![row(vec![("k", dec(2, 0))]), row(vec![("k", dec(1, 0))])];
    let order_keys = vec![OrderKey {
        name: "k".to_string(),
        direction: SortDirection::Asc,
    }];

    // 2 rows: 1 merge-sort comparison + 1 tie-detection comparison = 2 exact comparisons.
    let exact = compute_ranks(
        &rows,
        &[],
        &order_keys,
        &RankLimits {
            max_comparisons: 2,
            ..RankLimits::default()
        },
    )
    .unwrap();
    assert_eq!(exact.comparisons, 2);

    // Budget of 1 finishes the sort comparison but fails cleanly on tie detection.
    assert_eq!(
        compute_ranks(
            &rows,
            &[],
            &order_keys,
            &RankLimits {
                max_comparisons: 1,
                ..RankLimits::default()
            },
        ),
        Err(RankError::WorkLimitExceeded { max_comparisons: 1 })
    );
}
