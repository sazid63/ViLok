#![forbid(unsafe_code)]

#[path = "../src/full_outer_join_prototype.rs"]
mod full_outer_join_prototype;

use full_outer_join_prototype::{
    CellValue, CollisionPolicy, ColumnDef, JoinError, JoinLimits, MatchState, ScalarKind, Table,
    full_outer_join,
};

fn col(name: &str, kind: ScalarKind) -> ColumnDef {
    ColumnDef {
        name: name.to_string(),
        kind,
    }
}

fn txt(s: &str) -> CellValue {
    CellValue::Text(s.to_string())
}

#[test]
fn handles_empty_left_empty_right_and_both_empty() {
    let left_empty = Table {
        columns: vec![col("id", ScalarKind::Int), col("lname", ScalarKind::Text)],
        rows: vec![],
    };
    let right_empty = Table {
        columns: vec![col("id", ScalarKind::Int), col("rflag", ScalarKind::Bool)],
        rows: vec![],
    };
    let right_one = Table {
        columns: vec![col("id", ScalarKind::Int), col("rflag", ScalarKind::Bool)],
        rows: vec![vec![CellValue::Int(1), CellValue::Bool(true)]],
    };
    let left_one = Table {
        columns: vec![col("id", ScalarKind::Int), col("lname", ScalarKind::Text)],
        rows: vec![vec![CellValue::Int(2), txt("b")]],
    };

    let both = full_outer_join(
        &left_empty,
        &right_empty,
        "id",
        CollisionPolicy::Reject,
        &JoinLimits::default(),
    )
    .unwrap();
    assert!(both.rows.is_empty());
    assert_eq!(both.projected_rows, 0);
    assert_eq!(both.projected_cells, 0);
    assert_eq!(both.projected_text_bytes, 0);

    let only_right = full_outer_join(
        &left_empty,
        &right_one,
        "id",
        CollisionPolicy::Reject,
        &JoinLimits::default(),
    )
    .unwrap();
    assert_eq!(only_right.rows.len(), 1);
    assert_eq!(only_right.rows[0].left, MatchState::Missing);
    assert!(matches!(only_right.rows[0].right, MatchState::Present(_)));

    let only_left = full_outer_join(
        &left_one,
        &right_empty,
        "id",
        CollisionPolicy::Reject,
        &JoinLimits::default(),
    )
    .unwrap();
    assert_eq!(only_left.rows.len(), 1);
    assert!(matches!(only_left.rows[0].left, MatchState::Present(_)));
    assert_eq!(only_left.rows[0].right, MatchState::Missing);
}

#[test]
fn duplicate_groups_disjoint_keys_and_order_preservation() {
    let left = Table {
        columns: vec![col("id", ScalarKind::Int), col("lval", ScalarKind::Text)],
        rows: vec![
            vec![CellValue::Int(1), txt("L1a")],
            vec![CellValue::Int(3), txt("L3")],
            vec![CellValue::Int(1), txt("L1b")],
        ],
    };
    let right = Table {
        columns: vec![col("id", ScalarKind::Int), col("rval", ScalarKind::Text)],
        rows: vec![
            vec![CellValue::Int(2), txt("R2")],
            vec![CellValue::Int(1), txt("R1a")],
            vec![CellValue::Int(1), txt("R1b")],
        ],
    };

    let res = full_outer_join(
        &left,
        &right,
        "id",
        CollisionPolicy::Reject,
        &JoinLimits::default(),
    )
    .unwrap();

    // Expected order:
    // (L1a, R1a), (L1a, R1b), (L3, Missing), (L1b, R1a), (L1b, R1b), (Missing, R2)
    assert_eq!(res.projected_rows, 6);
    assert_eq!(res.rows.len(), 6);
    assert!(res.projected_cells > 0);
    assert!(res.projected_text_bytes > 0);
    assert!(res.work_units > 0);
    assert_eq!(res.rows[0].key, CellValue::Int(1));
    assert_eq!(res.rows[2].key, CellValue::Int(3));
    assert_eq!(res.rows[2].right, MatchState::Missing);
    assert_eq!(res.rows[5].key, CellValue::Int(2));
    assert_eq!(res.rows[5].left, MatchState::Missing);
}

#[test]
fn schema_collision_policies_and_exact_key_kind_validation() {
    let left = Table {
        columns: vec![col("id", ScalarKind::Int), col("val", ScalarKind::Text)],
        rows: vec![vec![CellValue::Int(1), txt("a")]],
    };
    let right = Table {
        columns: vec![col("id", ScalarKind::Int), col("val", ScalarKind::Text)],
        rows: vec![vec![CellValue::Int(1), txt("b")]],
    };

    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits::default(),
        ),
        Err(JoinError::SchemaCollision {
            column: "val".to_string(),
        })
    );

    let prefixed = full_outer_join(
        &left,
        &right,
        "id",
        CollisionPolicy::PrefixSides,
        &JoinLimits::default(),
    )
    .unwrap();
    assert_eq!(prefixed.schema.left_columns[1].name, "left.val");
    assert_eq!(prefixed.schema.right_columns[1].name, "right.val");
    assert_eq!(prefixed.schema.join_key, "id");
    assert_eq!(prefixed.schema.key_kind, ScalarKind::Int);

    let right_text_key = Table {
        columns: vec![col("id", ScalarKind::Text)],
        rows: vec![vec![txt("1")]],
    };
    assert_eq!(
        full_outer_join(
            &left,
            &right_text_key,
            "id",
            CollisionPolicy::PrefixSides,
            &JoinLimits::default(),
        ),
        Err(JoinError::JoinKeyKindMismatch {
            left_kind: ScalarKind::Int,
            right_kind: ScalarKind::Text,
        })
    );
}

#[test]
fn enforces_pre_expansion_output_input_and_work_budgets() {
    let left = Table {
        columns: vec![col("id", ScalarKind::Int)],
        rows: vec![
            vec![CellValue::Int(1)],
            vec![CellValue::Int(1)],
            vec![CellValue::Int(1)],
        ],
    };
    let right = Table {
        columns: vec![col("id", ScalarKind::Int)],
        rows: vec![vec![CellValue::Int(1)], vec![CellValue::Int(1)]],
    };

    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits {
                max_output_rows: 4,
                ..JoinLimits::default()
            },
        ),
        Err(JoinError::OutputRowLimitExceeded {
            projected_rows: 6,
            max_output_rows: 4,
        })
    );

    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits {
                max_input_rows: 2,
                ..JoinLimits::default()
            },
        ),
        Err(JoinError::InputRowLimitExceeded {
            side: "left",
            found: 3,
            max_input_rows: 2,
        })
    );

    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits {
                max_work_units: 2,
                ..JoinLimits::default()
            },
        ),
        Err(JoinError::WorkLimitExceeded { max_work_units: 2 })
    );
}

#[test]
fn enforces_exact_output_cell_and_text_byte_boundaries() {
    // 2 left rows x 2 right rows matching on id=1 -> 4 matched output rows.
    // Matched row width = 2 (left) + 2 (right) = 4 cells -> 16 total copied cells.
    // Text bytes per left row = 3 ("abc"); per right row = 2 ("xy").
    // Total copied text bytes = 2 * (3 * 2 + (2 + 2)) = 20 bytes.
    let left = Table {
        columns: vec![col("id", ScalarKind::Int), col("ltxt", ScalarKind::Text)],
        rows: vec![
            vec![CellValue::Int(1), txt("abc")],
            vec![CellValue::Int(1), txt("abc")],
        ],
    };
    let right = Table {
        columns: vec![col("id", ScalarKind::Int), col("rtxt", ScalarKind::Text)],
        rows: vec![
            vec![CellValue::Int(1), txt("xy")],
            vec![CellValue::Int(1), txt("xy")],
        ],
    };

    // Exact boundary succeeds.
    let exact = full_outer_join(
        &left,
        &right,
        "id",
        CollisionPolicy::Reject,
        &JoinLimits {
            max_output_cells: 16,
            max_output_text_bytes: 20,
            ..JoinLimits::default()
        },
    )
    .unwrap();
    assert_eq!(exact.projected_rows, 4);
    assert_eq!(exact.projected_cells, 16);
    assert_eq!(exact.projected_text_bytes, 20);

    // One cell below boundary fails before expansion.
    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits {
                max_output_cells: 15,
                max_output_text_bytes: 20,
                ..JoinLimits::default()
            },
        ),
        Err(JoinError::OutputCellLimitExceeded {
            projected_cells: 16,
            max_output_cells: 15,
        })
    );

    // One text byte below boundary fails before expansion.
    assert_eq!(
        full_outer_join(
            &left,
            &right,
            "id",
            CollisionPolicy::Reject,
            &JoinLimits {
                max_output_cells: 16,
                max_output_text_bytes: 19,
                ..JoinLimits::default()
            },
        ),
        Err(JoinError::OutputTextByteLimitExceeded {
            projected_text_bytes: 20,
            max_output_text_bytes: 19,
        })
    );
}
