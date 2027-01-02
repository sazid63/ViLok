#![forbid(unsafe_code)]

#[path = "../src/trace_checkpoint_replay_prototype.rs"]
mod trace_checkpoint_replay_prototype;

use std::collections::BTreeMap;
use trace_checkpoint_replay_prototype::{
    Checkpoint, CheckpointRetention, InterpreterState, ReplayError, ReplayLimits, ReplayLog,
    StateDelta, StateValue, StepRecord, ValueType,
};

fn build_loop_fixture(
    iterations: i64,
    checkpoint_every: i64,
    limits: ReplayLimits,
    retention: CheckpointRetention,
) -> (ReplayLog, Vec<(u64, InterpreterState)>) {
    let mut log = ReplayLog::new(0, InterpreterState::empty(), limits, retention).unwrap();
    let mut snapshots = vec![(0, InterpreterState::empty())];
    let mut step = 0u64;

    step += 1;
    let st = log
        .append_step(
            step,
            StateDelta::Declare {
                name: "total".into(),
                value: StateValue::Int(0),
            },
            false,
        )
        .unwrap();
    snapshots.push((step, st));

    step += 1;
    let st = log
        .append_step(
            step,
            StateDelta::Declare {
                name: "i".into(),
                value: StateValue::Int(0),
            },
            true,
        )
        .unwrap();
    snapshots.push((step, st));

    let mut total = 0i64;
    for i in 1..=iterations {
        total += i * 10;
        step += 1;
        let st = log
            .append_step(
                step,
                StateDelta::Assign {
                    name: "i".into(),
                    value: StateValue::Int(i),
                },
                false,
            )
            .unwrap();
        snapshots.push((step, st));

        step += 1;
        let save = checkpoint_every > 0 && i % checkpoint_every == 0;
        let st = log
            .append_step(
                step,
                StateDelta::Assign {
                    name: "total".into(),
                    value: StateValue::Int(total),
                },
                save,
            )
            .unwrap();
        snapshots.push((step, st));
    }

    (log, snapshots)
}

#[test]
fn loop_fixture_rewind_forward_and_checkpoint_consistency() {
    let limits = ReplayLimits::default();
    let (log, snapshots) = build_loop_fixture(6, 2, limits, CheckpointRetention::RejectWhenFull);

    // Every step matches direct execution when replaying forward.
    for (step, expected_state) in &snapshots {
        let res = log
            .compare_checkpoint(&Checkpoint {
                step: *step,
                state: expected_state.clone(),
            })
            .unwrap();
        assert_eq!(res.state, *expected_state);
    }

    // Rewind from final step (14) -> step 5 -> forward to step 14 -> rewind to step 2.
    let final_step = snapshots.last().unwrap().0;
    let direct_final = log.replay_to(final_step).unwrap();
    let rewound = log.replay_to(5).unwrap();
    assert_eq!(rewound.state.get("total"), Some(&StateValue::Int(10)));
    assert_eq!(rewound.state.get("i"), Some(&StateValue::Int(2)));

    let forward_again = log.replay_to(final_step).unwrap();
    assert_eq!(forward_again.state, direct_final.state);
    assert_eq!(
        forward_again.state.get("total"),
        Some(&StateValue::Int(210))
    );

    // Tampered checkpoint state fails consistency verification cleanly.
    let mut tampered = snapshots.last().unwrap().1.clone();
    tampered.scopes[0].insert("total".into(), StateValue::Int(999));
    let err = log
        .compare_checkpoint(&Checkpoint {
            step: final_step,
            state: tampered,
        })
        .unwrap_err();
    assert!(matches!(err, ReplayError::CheckpointMismatch { step, .. } if step == final_step));
}

#[test]
fn rejects_invalid_deltas_and_non_monotonic_steps_without_corrupting_log() {
    let mut log = ReplayLog::new(
        10,
        InterpreterState::empty(),
        ReplayLimits::default(),
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();

    // Non-monotonic step (equal and smaller).
    assert_eq!(
        log.append_step(
            10,
            StateDelta::Declare {
                name: "x".into(),
                value: StateValue::Int(1),
            },
            false,
        ),
        Err(ReplayError::NonMonotonicStep {
            previous: 10,
            got: 10,
        })
    );
    assert_eq!(
        log.append_step(
            9,
            StateDelta::Declare {
                name: "x".into(),
                value: StateValue::Int(1),
            },
            false,
        ),
        Err(ReplayError::NonMonotonicStep {
            previous: 10,
            got: 9,
        })
    );

    // Invalid identifiers.
    assert_eq!(
        log.append_step(
            11,
            StateDelta::Declare {
                name: String::new(),
                value: StateValue::Int(1),
            },
            false,
        ),
        Err(ReplayError::EmptyIdentifier)
    );
    assert_eq!(
        log.append_step(
            11,
            StateDelta::Declare {
                name: "bad name".into(),
                value: StateValue::Int(1),
            },
            false,
        ),
        Err(ReplayError::InvalidIdentifier {
            name: "bad name".into(),
        })
    );

    // Valid declare followed by duplicate declare, wrong-type assign, missing remove, pop root.
    log.append_step(
        11,
        StateDelta::Declare {
            name: "count".into(),
            value: StateValue::Int(4),
        },
        false,
    )
    .unwrap();
    assert_eq!(
        log.append_step(
            12,
            StateDelta::Declare {
                name: "count".into(),
                value: StateValue::Int(5),
            },
            false,
        ),
        Err(ReplayError::DuplicateBinding {
            name: "count".into(),
        })
    );
    assert_eq!(
        log.append_step(
            12,
            StateDelta::Assign {
                name: "count".into(),
                value: StateValue::Text("four".into()),
            },
            false,
        ),
        Err(ReplayError::TypeMismatch {
            name: "count".into(),
            expected: ValueType::Int,
            got: ValueType::Text,
        })
    );
    assert_eq!(
        log.append_step(
            12,
            StateDelta::Remove {
                name: "missing".into(),
            },
            false,
        ),
        Err(ReplayError::MissingBinding {
            name: "missing".into(),
        })
    );
    assert_eq!(
        log.append_step(12, StateDelta::PopScope, false),
        Err(ReplayError::CannotPopRootScope)
    );

    // Previous failed calls did not alter log count or committed state.
    assert_eq!(log.step_count(), 1);
    assert_eq!(log.current_state().get("count"), Some(&StateValue::Int(4)));
}

#[test]
fn handles_sparse_steps_and_missing_checkpoints() {
    let limits = ReplayLimits::default();
    let mut log = ReplayLog::new(
        100,
        InterpreterState::empty(),
        limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    log.append_step(
        150,
        StateDelta::Declare {
            name: "sum".into(),
            value: StateValue::Int(10),
        },
        false,
    )
    .unwrap();
    log.append_step(
        420,
        StateDelta::Assign {
            name: "sum".into(),
            value: StateValue::Int(35),
        },
        false,
    )
    .unwrap();

    // Exact sparse step succeeds; gap step fails cleanly.
    let res = log.replay_to(420).unwrap();
    assert_eq!(res.base_checkpoint_step, 100);
    assert_eq!(res.deltas_replayed, 2);
    assert_eq!(res.state.get("sum"), Some(&StateValue::Int(35)));
    assert_eq!(
        log.replay_to(200),
        Err(ReplayError::TargetStepOutOfRange { target_step: 200 })
    );

    // Missing checkpoint prior to target fails with MissingCheckpoint.
    let err = log.replay_to(50).unwrap_err();
    assert_eq!(err, ReplayError::MissingCheckpoint { target_step: 50 });

    // Constructing sparse log without a checkpoint before step 10 returns MissingCheckpoint.
    let sparse = ReplayLog::from_parts(
        vec![StepRecord {
            step: 10,
            delta: StateDelta::PushScope,
        }],
        BTreeMap::new(),
        limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    assert_eq!(
        sparse.replay_to(10),
        Err(ReplayError::MissingCheckpoint { target_step: 10 })
    );
}

#[test]
fn enforces_exact_replay_work_boundary_and_other_budgets() {
    // 1. Exact replay-work boundary: 5 deltas from root checkpoint (step 0 -> step 5).
    let exact_limits = ReplayLimits {
        max_replay_work: 5,
        ..ReplayLimits::default()
    };
    let mut exact_log = ReplayLog::new(
        0,
        InterpreterState::empty(),
        exact_limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    exact_log
        .append_step(
            1,
            StateDelta::Declare {
                name: "acc".into(),
                value: StateValue::Int(1),
            },
            false,
        )
        .unwrap();
    for s in 2..=6u64 {
        exact_log
            .append_step(
                s,
                StateDelta::Assign {
                    name: "acc".into(),
                    value: StateValue::Int(s as i64),
                },
                false,
            )
            .unwrap();
    }

    // Exactly at budget (5 deltas) -> succeeds.
    let ok = exact_log.replay_to(5).unwrap();
    assert_eq!(ok.deltas_replayed, 5);
    assert_eq!(ok.state.get("acc"), Some(&StateValue::Int(5)));

    // One delta over budget (step 6 needs 6 deltas, limit 5) -> fails cleanly.
    assert_eq!(
        exact_log.replay_to(6),
        Err(ReplayError::ReplayWorkExhausted {
            limit: 5,
            failed_at_step: 6,
        })
    );

    // 2. Complete budget exhaustion: max_replay_work = 0 allows only checkpoint hits.
    let zero_work_limits = ReplayLimits {
        max_replay_work: 0,
        ..ReplayLimits::default()
    };
    let mut zero_log = ReplayLog::new(
        0,
        InterpreterState::empty(),
        zero_work_limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    zero_log
        .append_step(
            1,
            StateDelta::Declare {
                name: "only".into(),
                value: StateValue::Bool(true),
            },
            false,
        )
        .unwrap();
    assert_eq!(zero_log.replay_to(0).unwrap().deltas_replayed, 0);
    assert_eq!(
        zero_log.replay_to(1),
        Err(ReplayError::ReplayWorkExhausted {
            limit: 0,
            failed_at_step: 1,
        })
    );

    // 3. Checkpoint retention: RejectWhenFull vs EvictOldest.
    let cp_limits = ReplayLimits {
        max_checkpoints: 2,
        ..ReplayLimits::default()
    };
    let mut strict = ReplayLog::new(
        0,
        InterpreterState::empty(),
        cp_limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    strict.append_step(1, StateDelta::PushScope, true).unwrap();
    assert_eq!(
        strict.append_step(2, StateDelta::PushScope, true),
        Err(ReplayError::CheckpointLimitExceeded { limit: 2 })
    );

    let mut evicting = ReplayLog::new(
        0,
        InterpreterState::empty(),
        cp_limits,
        CheckpointRetention::EvictOldest,
    )
    .unwrap();
    evicting
        .append_step(1, StateDelta::PushScope, true)
        .unwrap();
    evicting
        .append_step(2, StateDelta::PushScope, true)
        .unwrap();
    assert_eq!(evicting.checkpoint_steps(), vec![1, 2]);
    // Root checkpoint at 0 was evicted, so replaying to 0 fails cleanly.
    assert_eq!(
        evicting.replay_to(0),
        Err(ReplayError::MissingCheckpoint { target_step: 0 })
    );
    assert_eq!(evicting.replay_to(2).unwrap().base_checkpoint_step, 2);

    // 4. Deep nested state and entry/scope/step/text bounds.
    let deep_limits = ReplayLimits {
        max_depth: 3,
        max_scopes: 2,
        max_entries: 1,
        max_text_bytes: 4,
        max_steps: 2,
        ..ReplayLimits::default()
    };
    let mut deep_log = ReplayLog::new(
        0,
        InterpreterState::empty(),
        deep_limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    let depth_3 = StateValue::List(vec![StateValue::List(vec![StateValue::Int(7)])]);
    let depth_4 = StateValue::List(vec![depth_3.clone()]);
    assert_eq!(
        deep_log.append_step(
            1,
            StateDelta::Declare {
                name: "too_deep".into(),
                value: depth_4,
            },
            false,
        ),
        Err(ReplayError::DepthLimitExceeded {
            limit: 3,
            actual: 4,
        })
    );
    assert_eq!(
        deep_log.append_step(
            1,
            StateDelta::Declare {
                name: "too_long".into(),
                value: StateValue::Text("abcde".into()),
            },
            false,
        ),
        Err(ReplayError::TextLimitExceeded {
            limit: 4,
            actual: 5,
        })
    );
    deep_log
        .append_step(
            1,
            StateDelta::Declare {
                name: "ok".into(),
                value: depth_3,
            },
            false,
        )
        .unwrap();
    assert_eq!(
        deep_log.append_step(
            2,
            StateDelta::Declare {
                name: "second".into(),
                value: StateValue::Int(0),
            },
            false,
        ),
        Err(ReplayError::EntryLimitExceeded {
            limit: 1,
            actual: 2,
        })
    );
    deep_log
        .append_step(2, StateDelta::PushScope, false)
        .unwrap();
    assert_eq!(
        deep_log.append_step(3, StateDelta::PushScope, false),
        Err(ReplayError::StepLimitExceeded { limit: 2 })
    );
}

#[test]
fn scopes_shadowing_and_scope_limit() {
    let limits = ReplayLimits {
        max_scopes: 2,
        ..ReplayLimits::default()
    };
    let mut log = ReplayLog::new(
        0,
        InterpreterState::empty(),
        limits,
        CheckpointRetention::RejectWhenFull,
    )
    .unwrap();
    log.append_step(
        1,
        StateDelta::Declare {
            name: "x".into(),
            value: StateValue::Int(1),
        },
        false,
    )
    .unwrap();
    log.append_step(2, StateDelta::PushScope, false).unwrap();
    assert_eq!(
        log.append_step(3, StateDelta::PushScope, false),
        Err(ReplayError::ScopeLimitExceeded {
            limit: 2,
            actual: 3,
        })
    );
    log.append_step(
        3,
        StateDelta::Declare {
            name: "x".into(),
            value: StateValue::Int(20),
        },
        false,
    )
    .unwrap();
    assert_eq!(
        log.replay_to(3).unwrap().state.get("x"),
        Some(&StateValue::Int(20))
    );
    log.append_step(4, StateDelta::PopScope, false).unwrap();
    assert_eq!(
        log.replay_to(4).unwrap().state.get("x"),
        Some(&StateValue::Int(1))
    );
}
