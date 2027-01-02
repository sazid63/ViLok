#![forbid(unsafe_code)]

#[path = "../src/edit_distance_prototype.rs"]
mod edit_distance_prototype;

use edit_distance_prototype::{
    EditCosts, EditDistanceError, EditLimits, EditOp, edit_distance, edit_distance_with_alignment,
    replay_alignment,
};

#[test]
fn empty_strings_and_identical_sequences() {
    let costs = EditCosts::default();
    let limits = EditLimits::default();

    let empty = edit_distance_with_alignment("", "", costs, limits).unwrap();
    assert_eq!(empty.distance, 0);
    assert!(empty.ops.is_empty());
    assert_eq!(
        replay_alignment(&empty.ops, costs).unwrap(),
        (String::new(), String::new(), 0)
    );

    let ins_only = edit_distance_with_alignment("", "abc", costs, limits).unwrap();
    assert_eq!(ins_only.distance, 3);
    assert_eq!(
        ins_only.ops,
        vec![
            EditOp::Insert('a'),
            EditOp::Insert('b'),
            EditOp::Insert('c')
        ]
    );
    assert_eq!(
        replay_alignment(&ins_only.ops, costs).unwrap(),
        (String::new(), "abc".to_string(), 3)
    );

    let del_only = edit_distance_with_alignment("xyz", "", costs, limits).unwrap();
    assert_eq!(del_only.distance, 3);
    assert_eq!(
        del_only.ops,
        vec![
            EditOp::Delete('x'),
            EditOp::Delete('y'),
            EditOp::Delete('z')
        ]
    );
    assert_eq!(
        replay_alignment(&del_only.ops, costs).unwrap(),
        ("xyz".to_string(), String::new(), 3)
    );
}

#[test]
fn unicode_scalars_without_normalization() {
    let costs = EditCosts::default();
    let limits = EditLimits::default();

    // Precomposed 'é' (U+00E9) vs decomposed 'e' + U+0301 must not normalize.
    let precomposed = "café";
    let decomposed = "cafe\u{0301}";
    let res = edit_distance_with_alignment(precomposed, decomposed, costs, limits).unwrap();
    assert_eq!(res.distance, 2);
    assert_eq!(
        res.ops,
        vec![
            EditOp::Match('c'),
            EditOp::Match('a'),
            EditOp::Match('f'),
            EditOp::Insert('e'),
            EditOp::Substitute {
                from: 'é',
                to: '\u{0301}'
            },
        ]
    );
    assert_eq!(
        replay_alignment(&res.ops, costs).unwrap(),
        (precomposed.to_string(), decomposed.to_string(), 2)
    );

    // Multi-byte emoji and Devanagari scalars count by scalar, not UTF-8 byte.
    let emoji = edit_distance_with_alignment("🚀आ", "🚀इ!", costs, limits).unwrap();
    assert_eq!(emoji.distance, 2);
    assert_eq!(
        replay_alignment(&emoji.ops, costs).unwrap(),
        ("🚀आ".to_string(), "🚀इ!".to_string(), 2)
    );
}

#[test]
fn deterministic_tie_breaking_prefers_substitute_over_delete_insert() {
    let costs = EditCosts {
        insert: 1,
        delete: 1,
        substitute: 2,
    };
    let limits = EditLimits::default();

    // Substitute (cost 2) ties with Delete+Insert (cost 2); diagonal wins.
    let res = edit_distance_with_alignment("a", "b", costs, limits).unwrap();
    assert_eq!(res.distance, 2);
    assert_eq!(res.ops, vec![EditOp::Substitute { from: 'a', to: 'b' }]);
    assert_eq!(
        replay_alignment(&res.ops, costs).unwrap(),
        ("a".to_string(), "b".to_string(), 2)
    );

    // Distance-only and alignment-producing paths must agree.
    assert_eq!(
        edit_distance("kitten", "sitting", costs, limits).unwrap(),
        5
    );
    let ks = edit_distance_with_alignment("kitten", "sitting", costs, limits).unwrap();
    assert_eq!(ks.distance, 5);
    assert_eq!(
        replay_alignment(&ks.ops, costs).unwrap(),
        ("kitten".to_string(), "sitting".to_string(), 5)
    );
}

#[test]
fn asymmetric_costs_and_alignment_replay() {
    let costs = EditCosts {
        insert: 2,
        delete: 5,
        substitute: 3,
    };
    let limits = EditLimits::default();

    let res = edit_distance_with_alignment("abc", "axyd", costs, limits).unwrap();
    // 'a' match (0), 'b'->'x' sub (3), 'c'->'y' sub (3), insert 'd' (2) => 8.
    assert_eq!(res.distance, 8);
    assert_eq!(
        edit_distance("abc", "axyd", costs, limits).unwrap(),
        res.distance
    );
    assert_eq!(
        replay_alignment(&res.ops, costs).unwrap(),
        ("abc".to_string(), "axyd".to_string(), 8)
    );
}

#[test]
fn enforces_char_cell_work_and_cost_limits() {
    let costs = EditCosts::default();

    let char_err = edit_distance(
        "abcd",
        "ab",
        costs,
        EditLimits {
            max_chars: 3,
            ..EditLimits::default()
        },
    )
    .unwrap_err();
    assert!(matches!(
        char_err,
        EditDistanceError::InputTooLong { side: "source", .. }
    ));

    let cell_err = edit_distance_with_alignment(
        "abcd",
        "efgh",
        costs,
        EditLimits {
            max_chars: 10,
            max_cells: 24,
            max_work: 100,
        },
    )
    .unwrap_err();
    assert_eq!(
        cell_err,
        EditDistanceError::CellLimitExceeded {
            needed: 25,
            max: 24
        }
    );

    let work_err = edit_distance(
        "abcd",
        "efgh",
        costs,
        EditLimits {
            max_chars: 10,
            max_cells: 100,
            max_work: 24,
        },
    )
    .unwrap_err();
    assert_eq!(
        work_err,
        EditDistanceError::WorkLimitExceeded {
            needed: 25,
            max: 24
        }
    );

    let overflow_err = edit_distance_with_alignment(
        "a",
        "b",
        EditCosts {
            insert: u64::MAX,
            delete: u64::MAX,
            substitute: u64::MAX,
        },
        EditLimits::default(),
    )
    .unwrap_err();
    assert_eq!(overflow_err, EditDistanceError::CostOverflow);
}
