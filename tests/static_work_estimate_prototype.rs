#![forbid(unsafe_code)]

#[path = "../src/static_work_estimate_prototype.rs"]
mod static_work_estimate_prototype;

use static_work_estimate_prototype::{
    CheckedProgram, EstimateError, EstimateLimits, RepeatBound, TaskDef, UpperBound, WorkInterval,
    WorkNode, estimate_node, estimate_program,
};

#[test]
fn fixed_and_sequential_composition() {
    let node = WorkNode::sequence(vec![
        WorkNode::fixed(3),
        WorkNode::fixed(5),
        WorkNode::sequence(vec![]),
        WorkNode::fixed(2),
    ]);
    let report = estimate_node(&node, EstimateLimits::default()).unwrap();
    assert_eq!(report.interval, WorkInterval::exact(10));
    assert_eq!(report.nodes_inspected, 5);
    assert_eq!(report.max_nesting_seen, 2);
}

#[test]
fn equal_and_unequal_branches() {
    let equal = WorkNode::branch(1, WorkNode::fixed(4), WorkNode::fixed(4));
    assert_eq!(
        estimate_node(&equal, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval::exact(5)
    );

    let unequal = WorkNode::branch(2, WorkNode::fixed(3), WorkNode::fixed(9));
    let report = estimate_node(&unequal, EstimateLimits::default()).unwrap();
    assert_eq!(
        report.interval,
        WorkInterval {
            min: 5,
            max: UpperBound::Exact(11),
        }
    );
    assert!(report.interval.contains(5));
    assert!(report.interval.contains(11));
    assert!(!report.interval.contains(4));
    assert!(!report.interval.contains(12));
}

#[test]
fn bounded_task_repetition_and_diamond_reuse() {
    let program = CheckedProgram::new(
        vec![
            TaskDef::new("leaf", WorkNode::fixed(4)),
            TaskDef::new(
                "left",
                WorkNode::sequence(vec![WorkNode::fixed(1), WorkNode::call_task(1, "leaf")]),
            ),
            TaskDef::new(
                "right",
                WorkNode::sequence(vec![WorkNode::fixed(2), WorkNode::call_task(1, "leaf")]),
            ),
        ],
        WorkNode::repeat(
            1,
            1,
            RepeatBound::range(1, 3),
            WorkNode::branch(
                1,
                WorkNode::call_task(1, "left"),
                WorkNode::call_task(1, "right"),
            ),
        ),
    );
    let report = estimate_program(&program, EstimateLimits::default()).unwrap();
    // leaf = 4; left = 6; right = 7; branch = 1 + [1+6, 1+7] = [8, 9]
    // repeat iter = 1 + [8, 9] = [9, 10]; loop = 1 + [9, 30] = [10, 31]
    assert_eq!(
        report.interval,
        WorkInterval {
            min: 10,
            max: UpperBound::Exact(31),
        }
    );
    // `leaf` body is evaluated once despite being called by both `left` and `right`.
    assert_eq!(report.tasks_evaluated, 3);
    assert_eq!(report.task_expansions, 4);
    assert_eq!(report.max_call_depth_seen, 2);
}

#[test]
fn nested_bounded_loops_and_zero_iterations() {
    let nested = WorkNode::repeat(
        1,
        1,
        RepeatBound::range(1, 4),
        WorkNode::repeat(2, 1, RepeatBound::range(0, 3), WorkNode::fixed(2)),
    );
    // inner: iter = 3, loop = 2 + [0, 9] = [2, 11]
    // outer: iter = 1 + [2, 11] = [3, 12], loop = 1 + [3, 48] = [4, 49]
    assert_eq!(
        estimate_node(&nested, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval {
            min: 4,
            max: UpperBound::Exact(49),
        }
    );

    let zero = WorkNode::repeat(3, 5, RepeatBound::exact(0), WorkNode::fixed(100));
    assert_eq!(
        estimate_node(&zero, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval::exact(3)
    );
}

#[test]
fn unknown_bounds_propagate_and_zero_iterations_resolve_unknown_body() {
    let unknown_repeat = WorkNode::repeat(1, 2, RepeatBound::at_least(3), WorkNode::fixed(4));
    let report = estimate_node(&unknown_repeat, EstimateLimits::default()).unwrap();
    // min = 1 + 3*(2+4) = 19, max = Unknown
    assert_eq!(
        report.interval,
        WorkInterval {
            min: 19,
            max: UpperBound::Unknown,
        }
    );
    assert!(report.interval.contains(19));
    assert!(report.interval.contains(u64::MAX));
    assert!(!report.interval.contains(18));

    // Propagates through Sequence and Branch.
    let in_branch = WorkNode::branch(1, WorkNode::fixed(2), unknown_repeat.clone());
    assert_eq!(
        estimate_node(&in_branch, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval {
            min: 3,
            max: UpperBound::Unknown,
        }
    );
    let in_seq = WorkNode::sequence(vec![WorkNode::fixed(5), unknown_repeat.clone()]);
    assert_eq!(
        estimate_node(&in_seq, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval {
            min: 24,
            max: UpperBound::Unknown,
        }
    );

    // Zero iterations with an unknown-upper body resolves upper bound to exact setup cost.
    let zero_with_unknown = WorkNode::repeat(4, 9, RepeatBound::exact(0), unknown_repeat);
    assert_eq!(
        estimate_node(&zero_with_unknown, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval::exact(4)
    );

    // Zero minimum with unknown maximum stays [setup, Unknown].
    let maybe_zero = WorkNode::repeat(2, 1, RepeatBound::unknown(), WorkNode::fixed(3));
    assert_eq!(
        estimate_node(&maybe_zero, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval {
            min: 2,
            max: UpperBound::Unknown,
        }
    );
}

#[test]
fn deterministic_repeated_estimation() {
    let node = WorkNode::repeat(
        1,
        1,
        RepeatBound::range(2, 5),
        WorkNode::branch(1, WorkNode::fixed(2), WorkNode::fixed(6)),
    );
    let first = estimate_node(&node, EstimateLimits::default()).unwrap();
    for _ in 0..5 {
        assert_eq!(
            estimate_node(&node, EstimateLimits::default()).unwrap(),
            first
        );
    }
    assert_eq!(first.interval.to_string(), "[9, 41]");
}

#[test]
fn rejects_invalid_bounds_tasks_and_cycles() {
    let bad_bound = WorkNode::repeat(0, 0, RepeatBound::range(5, 3), WorkNode::fixed(1));
    let err = estimate_node(&bad_bound, EstimateLimits::default()).unwrap_err();
    assert!(!err.is_uncatchable());
    assert_eq!(
        err,
        EstimateError::InvalidRepeatBound {
            min_iters: 5,
            max_iters: 3,
        }
    );

    // Invalid body inside a zero-iteration loop is still rejected.
    let zero_bad_body = WorkNode::repeat(
        0,
        0,
        RepeatBound::exact(0),
        WorkNode::call_task(0, "missing"),
    );
    assert_eq!(
        estimate_node(&zero_bad_body, EstimateLimits::default()).unwrap_err(),
        EstimateError::UnknownTask {
            task: "missing".to_owned()
        }
    );

    let dup_task = CheckedProgram::new(
        vec![
            TaskDef::new("t", WorkNode::fixed(1)),
            TaskDef::new("t", WorkNode::fixed(2)),
        ],
        WorkNode::fixed(0),
    );
    assert_eq!(
        estimate_program(&dup_task, EstimateLimits::default()).unwrap_err(),
        EstimateError::DuplicateTask {
            task: "t".to_owned()
        }
    );

    let empty_name = CheckedProgram::new(
        vec![TaskDef::new("", WorkNode::fixed(1))],
        WorkNode::fixed(0),
    );
    assert_eq!(
        estimate_program(&empty_name, EstimateLimits::default()).unwrap_err(),
        EstimateError::EmptyTaskName
    );

    let cycle = CheckedProgram::new(
        vec![
            TaskDef::new("a", WorkNode::call_task(1, "b")),
            TaskDef::new("b", WorkNode::call_task(1, "c")),
            TaskDef::new("c", WorkNode::call_task(1, "a")),
        ],
        WorkNode::call_task(1, "a"),
    );
    let cycle_err = estimate_program(&cycle, EstimateLimits::default()).unwrap_err();
    assert!(!cycle_err.is_uncatchable());
    assert_eq!(
        cycle_err,
        EstimateError::CycleDetected {
            path: vec![
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "a".to_owned(),
            ]
        }
    );
}

#[test]
fn distinguishes_arithmetic_overflow_from_unknown_upper() {
    let add_overflow = WorkNode::sequence(vec![WorkNode::fixed(u64::MAX), WorkNode::fixed(1)]);
    let err = estimate_node(&add_overflow, EstimateLimits::default()).unwrap_err();
    assert!(!err.is_uncatchable());
    assert!(matches!(err, EstimateError::ArithmeticOverflow { .. }));

    let mul_overflow = WorkNode::repeat(0, 0, RepeatBound::range(1, u64::MAX), WorkNode::fixed(2));
    let err = estimate_node(&mul_overflow, EstimateLimits::default()).unwrap_err();
    assert!(!err.is_uncatchable());
    assert!(matches!(err, EstimateError::ArithmeticOverflow { .. }));

    // Even when max is Unknown, lower-bound overflow is reported as ArithmeticOverflow.
    let min_overflow = WorkNode::repeat(0, 0, RepeatBound::at_least(u64::MAX), WorkNode::fixed(2));
    assert!(matches!(
        estimate_node(&min_overflow, EstimateLimits::default()).unwrap_err(),
        EstimateError::ArithmeticOverflow { .. }
    ));

    // When max is Unknown and min fits, result is Unknown (not overflow).
    let huge_unknown = WorkNode::sequence(vec![
        WorkNode::fixed(u64::MAX - 5),
        WorkNode::repeat(0, 0, RepeatBound::unknown(), WorkNode::fixed(10)),
    ]);
    assert_eq!(
        estimate_node(&huge_unknown, EstimateLimits::default())
            .unwrap()
            .interval,
        WorkInterval {
            min: u64::MAX - 5,
            max: UpperBound::Unknown,
        }
    );
}

#[test]
fn large_repetition_counts_do_not_expand() {
    let huge = WorkNode::repeat(
        1,
        1,
        RepeatBound::range(1_000_000_000, 2_000_000_000),
        WorkNode::fixed(3),
    );
    let report = estimate_node(&huge, EstimateLimits::default()).unwrap();
    assert_eq!(report.nodes_inspected, 2);
    assert_eq!(
        report.interval,
        WorkInterval {
            min: 4_000_000_001,
            max: UpperBound::Exact(8_000_000_001),
        }
    );
}

#[test]
fn exact_resource_budget_boundaries_and_one_over() {
    let program = CheckedProgram::new(
        vec![
            TaskDef::new("helper", WorkNode::fixed(2)),
            TaskDef::new("caller", WorkNode::call_task(1, "helper")),
        ],
        WorkNode::sequence(vec![WorkNode::call_task(1, "caller"), WorkNode::fixed(1)]),
    );
    let base = estimate_program(&program, EstimateLimits::default()).unwrap();
    let total_bytes = "helper".len() + "caller".len();
    let exact = EstimateLimits {
        max_nodes: base.nodes_inspected,
        max_nesting_depth: base.max_nesting_seen,
        max_tasks: 2,
        max_task_expansions: base.task_expansions,
        max_call_depth: base.max_call_depth_seen,
        max_name_bytes: 6,
        max_total_name_bytes: total_bytes,
    };
    assert!(estimate_program(&program, exact).is_ok());

    let checks = [
        (
            EstimateLimits {
                max_nodes: base.nodes_inspected - 1,
                ..exact
            },
            EstimateError::NodeLimitExceeded {
                count: base.nodes_inspected,
                max: base.nodes_inspected - 1,
            },
        ),
        (
            EstimateLimits {
                max_nesting_depth: base.max_nesting_seen - 1,
                ..exact
            },
            EstimateError::NestingDepthExceeded {
                depth: base.max_nesting_seen,
                max: base.max_nesting_seen - 1,
            },
        ),
        (
            EstimateLimits {
                max_tasks: 1,
                ..exact
            },
            EstimateError::TaskLimitExceeded { count: 2, max: 1 },
        ),
        (
            EstimateLimits {
                max_task_expansions: base.task_expansions - 1,
                ..exact
            },
            EstimateError::TaskExpansionLimitExceeded {
                count: base.task_expansions,
                max: base.task_expansions - 1,
            },
        ),
        (
            EstimateLimits {
                max_call_depth: base.max_call_depth_seen - 1,
                ..exact
            },
            EstimateError::CallDepthExceeded {
                depth: base.max_call_depth_seen,
                max: base.max_call_depth_seen - 1,
            },
        ),
        (
            EstimateLimits {
                max_name_bytes: 5,
                ..exact
            },
            EstimateError::NameByteLimitExceeded { len: 6, max: 5 },
        ),
        (
            EstimateLimits {
                max_total_name_bytes: total_bytes - 1,
                ..exact
            },
            EstimateError::TotalNameByteLimitExceeded {
                total: total_bytes,
                max: total_bytes - 1,
            },
        ),
    ];

    for (limits, expected) in checks {
        let err = estimate_program(&program, limits).unwrap_err();
        assert!(err.is_uncatchable(), "expected uncatchable error: {err}");
        assert_eq!(err, expected);
    }
}

#[test]
fn excessive_nesting_is_rejected_without_stack_overflow() {
    let mut node = WorkNode::fixed(1);
    for _ in 0..80 {
        node = WorkNode::sequence(vec![node]);
    }
    let err = estimate_node(&node, EstimateLimits::default()).unwrap_err();
    assert!(err.is_uncatchable());
    assert_eq!(
        err,
        EstimateError::NestingDepthExceeded { depth: 65, max: 64 }
    );
}

#[derive(Clone, Copy)]
enum SkuOutcome {
    Stocked,
    ReorderNormal,
    ReorderUrgent,
}

/// Independent synthetic execution trace runner for the inventory-report fixture.
/// Counts logical steps directly as each simulated step executes, never consulting
/// `estimate_program`'s output.
fn trace_inventory_run(warehouses: &[Vec<SkuOutcome>]) -> u64 {
    let mut steps = 0u64;
    // Entry setup
    steps += 3;
    // Outer warehouse loop setup
    steps += 1;
    for skus in warehouses {
        // Outer per-iter overhead
        steps += 2;
        // Inner SKU loop setup
        steps += 1;
        for &outcome in skus {
            // Inner per-iter overhead
            steps += 1;
            // Reorder condition check
            steps += 1;
            match outcome {
                SkuOutcome::Stocked => {
                    steps += 2;
                }
                SkuOutcome::ReorderNormal => {
                    steps += 2; // reorder alert
                    steps += 1; // call format_reorder_line
                    steps += 4; // task body work
                    steps += 1; // urgency check
                    steps += 1; // normal branch
                }
                SkuOutcome::ReorderUrgent => {
                    steps += 2; // reorder alert
                    steps += 1; // call format_reorder_line
                    steps += 4; // task body work
                    steps += 1; // urgency check
                    steps += 3; // urgent branch
                }
            }
        }
        // Call warehouse_summary
        steps += 1;
        steps += 3;
    }
    // Entry footer
    steps += 2;
    steps
}

fn inventory_program(sku_bound: RepeatBound) -> CheckedProgram {
    CheckedProgram::new(
        vec![
            TaskDef::new(
                "format_reorder_line",
                WorkNode::sequence(vec![
                    WorkNode::fixed(4),
                    WorkNode::branch(1, WorkNode::fixed(3), WorkNode::fixed(1)),
                ]),
            ),
            TaskDef::new("warehouse_summary", WorkNode::fixed(3)),
        ],
        WorkNode::sequence(vec![
            WorkNode::fixed(3),
            WorkNode::repeat(
                1,
                2,
                RepeatBound::range(1, 3),
                WorkNode::sequence(vec![
                    WorkNode::repeat(
                        1,
                        1,
                        sku_bound,
                        WorkNode::branch(
                            1,
                            WorkNode::sequence(vec![
                                WorkNode::fixed(2),
                                WorkNode::call_task(1, "format_reorder_line"),
                            ]),
                            WorkNode::fixed(2),
                        ),
                    ),
                    WorkNode::call_task(1, "warehouse_summary"),
                ]),
            ),
            WorkNode::fixed(2),
        ]),
    )
}

#[test]
fn inventory_report_fixture_bounds_independent_observed_traces() {
    let bounded = inventory_program(RepeatBound::range(0, 5));
    let report = estimate_program(&bounded, EstimateLimits::default()).unwrap();
    // Hand-verified exact interval: [13, 222]
    assert_eq!(
        report.interval,
        WorkInterval {
            min: 13,
            max: UpperBound::Exact(222),
        }
    );

    let min_trace = trace_inventory_run(&[vec![]]);
    assert_eq!(min_trace, 13);

    let max_trace = trace_inventory_run(&[
        vec![SkuOutcome::ReorderUrgent; 5],
        vec![SkuOutcome::ReorderUrgent; 5],
        vec![SkuOutcome::ReorderUrgent; 5],
    ]);
    assert_eq!(max_trace, 222);

    let mixed_traces = [
        trace_inventory_run(&[vec![SkuOutcome::Stocked, SkuOutcome::ReorderNormal]]),
        trace_inventory_run(&[
            vec![
                SkuOutcome::Stocked,
                SkuOutcome::ReorderUrgent,
                SkuOutcome::Stocked,
            ],
            vec![],
        ]),
        trace_inventory_run(&[
            vec![SkuOutcome::ReorderNormal; 3],
            vec![SkuOutcome::Stocked; 5],
            vec![SkuOutcome::ReorderUrgent, SkuOutcome::ReorderNormal],
        ]),
    ];

    for observed in [min_trace, max_trace].into_iter().chain(mixed_traces) {
        assert!(
            report.interval.contains(observed),
            "observed {observed} fell outside estimated interval {}",
            report.interval
        );
    }

    // With an unknown SKU upper bound, min stays exact and max becomes Unknown.
    let dynamic = inventory_program(RepeatBound::at_least(0));
    let dyn_report = estimate_program(&dynamic, EstimateLimits::default()).unwrap();
    assert_eq!(
        dyn_report.interval,
        WorkInterval {
            min: 13,
            max: UpperBound::Unknown,
        }
    );
    for observed in [min_trace, max_trace].into_iter().chain(mixed_traces) {
        assert!(dyn_report.interval.contains(observed));
    }
}

#[test]
fn cached_task_cannot_bypass_max_call_depth() {
    // `short` calls `leaf` (subtree depth 1).
    // Calling `short` directly first caches it at depth 2.
    // Later calling `deep1 -> deep2 -> short` reaches call depth 4 (deep1, deep2, short, leaf).
    let program = CheckedProgram::new(
        vec![
            TaskDef::new("leaf", WorkNode::fixed(1)),
            TaskDef::new("short", WorkNode::call_task(1, "leaf")),
            TaskDef::new("deep2", WorkNode::call_task(1, "short")),
            TaskDef::new("deep1", WorkNode::call_task(1, "deep2")),
        ],
        WorkNode::sequence(vec![
            WorkNode::call_task(1, "short"),
            WorkNode::call_task(1, "deep1"),
        ]),
    );

    let exact_depth = EstimateLimits {
        max_call_depth: 4,
        ..EstimateLimits::default()
    };
    let report = estimate_program(&program, exact_depth).unwrap();
    assert_eq!(report.max_call_depth_seen, 4);
    assert_eq!(report.task_expansions, 5);
    assert_eq!(report.tasks_evaluated, 4);

    // One below exact depth must reject even though `short` was already cached.
    let too_shallow = EstimateLimits {
        max_call_depth: 3,
        ..EstimateLimits::default()
    };
    let err = estimate_program(&program, too_shallow).unwrap_err();
    assert!(err.is_uncatchable());
    assert_eq!(err, EstimateError::CallDepthExceeded { depth: 4, max: 3 });

    // Task declaration order must not change the result.
    let mut reversed_tasks = program.tasks.clone();
    reversed_tasks.reverse();
    let reversed = CheckedProgram::new(reversed_tasks, program.entry.clone());
    assert_eq!(estimate_program(&reversed, exact_depth).unwrap(), report);
    assert_eq!(estimate_program(&reversed, too_shallow).unwrap_err(), err);
}

#[test]
fn cached_task_hits_count_toward_task_expansions() {
    let program = CheckedProgram::new(
        vec![TaskDef::new("helper", WorkNode::fixed(2))],
        WorkNode::sequence(vec![
            WorkNode::call_task(1, "helper"),
            WorkNode::call_task(1, "helper"),
            WorkNode::call_task(1, "helper"),
        ]),
    );
    let exact = EstimateLimits {
        max_task_expansions: 3,
        ..EstimateLimits::default()
    };
    let report = estimate_program(&program, exact).unwrap();
    assert_eq!(report.task_expansions, 3);
    assert_eq!(report.tasks_evaluated, 1);

    let too_low = EstimateLimits {
        max_task_expansions: 2,
        ..EstimateLimits::default()
    };
    assert_eq!(
        estimate_program(&program, too_low).unwrap_err(),
        EstimateError::TaskExpansionLimitExceeded { count: 3, max: 2 }
    );
}

#[test]
fn print_evidence_summary() {
    // Emit deterministic, computed values for manual verification / PR evidence.
    let bounded = inventory_program(RepeatBound::range(0, 5));
    let bounded_report = estimate_program(&bounded, EstimateLimits::default()).unwrap();
    let dynamic = inventory_program(RepeatBound::at_least(0));
    let dynamic_report = estimate_program(&dynamic, EstimateLimits::default()).unwrap();

    let min_trace = trace_inventory_run(&[vec![]]);
    let max_trace = trace_inventory_run(&[
        vec![SkuOutcome::ReorderUrgent; 5],
        vec![SkuOutcome::ReorderUrgent; 5],
        vec![SkuOutcome::ReorderUrgent; 5],
    ]);
    let mix_a = trace_inventory_run(&[vec![SkuOutcome::Stocked, SkuOutcome::ReorderNormal]]);
    let mix_b = trace_inventory_run(&[
        vec![
            SkuOutcome::Stocked,
            SkuOutcome::ReorderUrgent,
            SkuOutcome::Stocked,
        ],
        vec![],
    ]);
    let mix_c = trace_inventory_run(&[
        vec![SkuOutcome::ReorderNormal; 3],
        vec![SkuOutcome::Stocked; 5],
        vec![SkuOutcome::ReorderUrgent, SkuOutcome::ReorderNormal],
    ]);

    println!(
        "INVENTORY_BOUNDED={} MIN_TRACE={} MAX_TRACE={} MIX_A={} MIX_B={} MIX_C={} INVENTORY_DYNAMIC={}",
        bounded_report.interval, min_trace, max_trace, mix_a, mix_b, mix_c, dynamic_report.interval
    );
    assert!(bounded_report.interval.contains(min_trace));
    assert!(bounded_report.interval.contains(max_trace));
    assert!(bounded_report.interval.contains(mix_a));
    assert!(bounded_report.interval.contains(mix_b));
    assert!(bounded_report.interval.contains(mix_c));
    assert!(dynamic_report.interval.contains(max_trace));
}
