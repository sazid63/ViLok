#![forbid(unsafe_code)]

#[path = "../src/definite_assignment_explain_prototype.rs"]
mod definite_assignment_explain_prototype;

use definite_assignment_explain_prototype::{
    Error, Limits, MAX_DEPTH, Read, ReadReport, Reason, Report, Span, Status, Stmt, Type, analyze,
};
use std::collections::{BTreeMap, BTreeSet};
use vilok::engine::check;

fn span(line: usize) -> Span {
    Span {
        start: line * 10,
        end: line * 10 + 5,
    }
}

fn reads(name: &str, line: usize) -> Vec<Read> {
    vec![Read {
        name: name.into(),
        span: span(line),
    }]
}

fn declare(name: &str, line: usize) -> Stmt {
    Stmt::Declare {
        name: name.into(),
        ty: Type::Number,
        span: span(line),
    }
}

fn assign(name: &str, line: usize) -> Stmt {
    Stmt::Assign {
        name: name.into(),
        ty: Type::Number,
        reads: vec![],
        span: span(line),
    }
}

fn show(name: &str, line: usize) -> Stmt {
    Stmt::Use {
        reads: reads(name, line),
        span: span(line),
    }
}

fn branch(then: Vec<Stmt>, otherwise: Vec<Stmt>, line: usize) -> Stmt {
    Stmt::Branch {
        reads: vec![],
        then,
        otherwise,
        span: span(line),
    }
}

fn repeat(body: Vec<Stmt>, line: usize) -> Stmt {
    Stmt::While {
        reads: vec![],
        body,
        span: span(line),
    }
}

fn until(body: Vec<Stmt>, line: usize) -> Stmt {
    Stmt::Until {
        body,
        reads: vec![],
        span: span(line),
    }
}

fn attempt(body: Vec<Stmt>, handler: Vec<Stmt>, line: usize) -> Stmt {
    Stmt::Try {
        body,
        handler,
        span: span(line),
    }
}

fn stop(line: usize) -> Stmt {
    Stmt::Exit {
        reads: vec![],
        span: span(line),
    }
}

fn run(program: &[Stmt]) -> Report {
    analyze(program, &Limits::default()).expect("valid program")
}

fn at(report: &Report, line: usize) -> &ReadReport {
    report
        .reads
        .iter()
        .find(|r| r.read == span(line))
        .expect("read")
}

/// The status of the read on `line`, with its reason and the line of its cause.
fn why(program: &[Stmt], line: usize) -> (Status, Option<Reason>, Option<usize>) {
    let report = run(program);
    let read = at(&report, line);
    (read.status, read.reason, read.cause.map(|c| c.start / 10))
}

const DEFINITE: (Status, Option<Reason>, Option<usize>) = (Status::Definite, None, None);

fn possibly(reason: Reason, line: usize) -> (Status, Option<Reason>, Option<usize>) {
    (Status::Possibly, Some(reason), Some(line))
}

#[test]
fn explains_the_invoice_with_a_missing_branch() {
    let program = [
        declare("total", 1),
        declare("price", 2),
        assign("price", 3),
        branch(
            vec![Stmt::Assign {
                name: "total".into(),
                ty: Type::Number,
                reads: reads("price", 5),
                span: span(5),
            }],
            vec![],
            4,
        ),
        show("total", 6),
    ];
    let report = run(&program);
    assert_eq!(at(&report, 5).status, Status::Definite);
    assert_eq!(
        *at(&report, 6),
        ReadReport {
            name: "total".into(),
            read: span(6),
            declared: span(1),
            status: Status::Possibly,
            reason: Some(Reason::MissingOnBranch),
            cause: Some(span(4)),
        }
    );
    assert_eq!(
        Reason::MissingOnBranch.explain(),
        "one side of this choice does not give it a value"
    );

    // The checker refuses the same shape, and this report does not relax that.
    let source = "set price to 5\nif price is 5\n    set total to price\nend if\nshow total\n";
    assert!(check(source).is_err());
}

#[test]
fn both_branches_or_an_exit_make_it_definite() {
    let both = [
        declare("x", 1),
        branch(vec![assign("x", 3)], vec![assign("x", 4)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&both, 5), DEFINITE);
    let leaves = [
        declare("x", 1),
        branch(vec![assign("x", 3)], vec![stop(4)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&leaves, 5), DEFINITE);
}

#[test]
fn a_read_before_any_assignment_is_uninitialized() {
    let program = [declare("x", 1), show("x", 2), assign("x", 3)];
    assert_eq!(
        why(&program, 2),
        (Status::Uninitialized, Some(Reason::NeverAssigned), None)
    );
}

#[test]
fn zero_iterations_of_loops_and_nested_loops() {
    let single = [
        declare("x", 1),
        repeat(vec![assign("x", 3), show("x", 4)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&single, 4), DEFINITE);
    assert_eq!(why(&single, 5), possibly(Reason::ZeroIterations, 2));

    let nested = [
        declare("x", 1),
        until(vec![repeat(vec![assign("x", 4)], 3)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&nested, 5), possibly(Reason::ZeroIterations, 3));

    let set_before = [
        declare("x", 1),
        assign("x", 2),
        repeat(vec![repeat(vec![assign("x", 5)], 4)], 3),
        show("x", 6),
    ];
    assert_eq!(why(&set_before, 6), DEFINITE);
}

#[test]
fn reads_in_a_loop_use_the_first_round() {
    let program = [
        declare("x", 1),
        Stmt::While {
            reads: reads("x", 2),
            body: vec![show("x", 3), assign("x", 4), show("x", 5)],
            span: span(2),
        },
    ];
    assert_eq!(why(&program, 2), possibly(Reason::FirstIteration, 2));
    assert_eq!(why(&program, 3), possibly(Reason::FirstIteration, 2));
    assert_eq!(why(&program, 5), DEFINITE);

    // A choice inside the loop is a better explanation than the round.
    let chosen = [
        declare("x", 1),
        repeat(
            vec![branch(vec![assign("x", 4)], vec![], 3), show("x", 5)],
            2,
        ),
    ];
    assert_eq!(why(&chosen, 5), possibly(Reason::MissingOnBranch, 3));
}

#[test]
fn repeat_until_runs_once_unless_left_early() {
    let runs = [
        declare("x", 1),
        Stmt::Until {
            body: vec![assign("x", 3)],
            reads: reads("x", 4),
            span: span(2),
        },
        show("x", 5),
    ];
    assert_eq!(why(&runs, 4), DEFINITE);
    assert_eq!(why(&runs, 5), DEFINITE);

    for leave in [
        Stmt::Break { span: span(4) },
        Stmt::Continue { span: span(4) },
    ] {
        let early = [
            declare("x", 1),
            until(vec![branch(vec![leave], vec![], 3), assign("x", 5)], 2),
            show("x", 6),
        ];
        assert_eq!(why(&early, 6), possibly(Reason::LoopExit, 2));
    }
}

#[test]
fn handler_entry_and_catch_paths() {
    let program = [
        declare("x", 1),
        attempt(
            vec![assign("x", 3), show("x", 4)],
            vec![show("x", 5), assign("x", 6)],
            2,
        ),
        show("x", 7),
    ];
    assert_eq!(why(&program, 4), DEFINITE);
    assert_eq!(why(&program, 5), possibly(Reason::HandlerEntry, 2));
    assert_eq!(why(&program, 7), DEFINITE);

    let only_body = [
        declare("x", 1),
        attempt(vec![assign("x", 3)], vec![], 2),
        show("x", 4),
    ];
    assert_eq!(why(&only_body, 4), possibly(Reason::HandlerPath, 2));

    let only_handler = [
        declare("x", 1),
        attempt(vec![], vec![assign("x", 3)], 2),
        show("x", 4),
    ];
    assert_eq!(why(&only_handler, 4), possibly(Reason::BodyPath, 2));
}

#[test]
fn handler_exits_are_preserved() {
    // The handler leaves, so only a finished body reaches the read.
    let leaves = [
        declare("x", 1),
        attempt(vec![assign("x", 3)], vec![stop(4)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&leaves, 5), DEFINITE);

    for leave in [
        Stmt::Break { span: span(5) },
        Stmt::Continue { span: span(5) },
    ] {
        let in_loop = [
            declare("x", 1),
            repeat(
                vec![attempt(vec![assign("x", 4)], vec![leave], 3), show("x", 6)],
                2,
            ),
            show("x", 7),
        ];
        assert_eq!(why(&in_loop, 6), DEFINITE);
        assert_eq!(why(&in_loop, 7), possibly(Reason::ZeroIterations, 2));
    }

    // Both ways leave, so nothing reaches the read.
    let never = [
        declare("x", 1),
        attempt(vec![stop(3)], vec![stop(4)], 2),
        show("x", 5),
    ];
    assert_eq!(why(&never, 5), (Status::NotReached, None, None));
}

#[test]
fn shadowing_declares_a_separate_variable() {
    let program = [
        declare("x", 1),
        branch(
            vec![declare("x", 3), assign("x", 4), show("x", 5)],
            vec![],
            2,
        ),
        show("x", 6),
    ];
    let report = run(&program);
    assert_eq!(at(&report, 5).declared, span(3));
    assert_eq!(at(&report, 5).status, Status::Definite);
    assert_eq!(at(&report, 6).declared, span(1));
    assert_eq!(at(&report, 6).status, Status::Uninitialized);

    // A declaration in a loop starts empty again on each round.
    let again = [repeat(
        vec![declare("y", 2), show("y", 3), assign("y", 4)],
        1,
    )];
    assert_eq!(at(&run(&again), 3).status, Status::Uninitialized);
}

#[test]
fn rejects_invalid_input_without_a_partial_report() {
    let fail = |program: &[Stmt]| analyze(program, &Limits::default()).unwrap_err();
    assert_eq!(fail(&[show("x", 1)]), Error::Undeclared(span(1)));
    assert_eq!(fail(&[assign("x", 1)]), Error::Undeclared(span(1)));
    assert_eq!(
        fail(&[branch(vec![declare("x", 2)], vec![], 1), show("x", 3)]),
        Error::Undeclared(span(3))
    );
    assert_eq!(
        fail(&[declare("x", 1), declare("x", 2)]),
        Error::Redeclared(span(2))
    );
    assert_eq!(fail(&[declare("", 1)]), Error::EmptyName(span(1)));
    let text = Stmt::Assign {
        name: "x".into(),
        ty: Type::Text,
        reads: vec![],
        span: span(2),
    };
    assert_eq!(fail(&[declare("x", 1), text]), Error::TypeMismatch(span(2)));
    let flag = Stmt::Declare {
        name: "done".into(),
        ty: Type::Boolean,
        span: span(1),
    };
    assert_eq!(
        fail(&[flag, assign("done", 2)]),
        Error::TypeMismatch(span(2))
    );
    let broken = Span { start: 2, end: 1 };
    assert_eq!(
        fail(&[Stmt::Break { span: broken }]),
        Error::InvalidSpan(broken)
    );
    assert_eq!(
        fail(&[Stmt::Break { span: span(1) }]),
        Error::OutsideLoop(span(1))
    );
    assert_eq!(
        fail(&[repeat(vec![], 1), Stmt::Continue { span: span(2) }]),
        Error::OutsideLoop(span(2))
    );
}

#[test]
fn node_depth_and_work_limits_are_inclusive() {
    let program = [
        declare("x", 1),
        repeat(
            vec![branch(
                vec![attempt(vec![assign("x", 5)], vec![], 4)],
                vec![],
                3,
            )],
            2,
        ),
        show("x", 6),
    ];
    let full = run(&program);
    let exact = Limits {
        max_nodes: full.nodes,
        max_depth: 3,
        max_work: full.work,
    };
    assert_eq!(analyze(&program, &exact), Ok(full.clone()));
    let short = |limits| analyze(&program, &limits).unwrap_err();
    assert_eq!(
        short(Limits {
            max_nodes: full.nodes - 1,
            ..exact
        }),
        Error::NodeLimit
    );
    assert_eq!(
        short(Limits {
            max_depth: 2,
            ..exact
        }),
        Error::DepthLimit
    );
    for max_work in 0..full.work {
        assert_eq!(short(Limits { max_work, ..exact }), Error::WorkLimit);
    }
}

#[test]
fn depth_has_a_hard_ceiling() {
    let nested = |levels| (0..levels).fold(Vec::new(), |inner, line| vec![repeat(inner, line)]);
    let unlimited = Limits {
        max_depth: usize::MAX,
        ..Limits::default()
    };
    // `levels` loops make block depths 0 to `levels`.
    assert!(analyze(&nested(MAX_DEPTH), &unlimited).is_ok());
    assert_eq!(
        analyze(&nested(MAX_DEPTH + 1), &unlimited),
        Err(Error::DepthLimit)
    );
}

/// The variables assigned so far on one concrete path, one bit each.
type Paths = BTreeSet<u8>;

#[derive(Default)]
struct Outcome {
    next: Paths,
    breaks: Paths,
    continues: Paths,
    /// Every point where a step could fail.
    failing: Paths,
}

fn bit(name: &str) -> u8 {
    if name == "x" { 1 } else { 2 }
}

fn look(reads: &[Read], paths: &Paths, seen: &mut BTreeMap<Span, BTreeSet<bool>>) {
    for read in reads {
        for path in paths {
            seen.entry(read.span)
                .or_default()
                .insert(path & bit(&read.name) != 0);
        }
    }
}

/// Runs every path through a block and records what each read saw.
fn execute(block: &[Stmt], mut paths: Paths, seen: &mut BTreeMap<Span, BTreeSet<bool>>) -> Outcome {
    let mut out = Outcome::default();
    for statement in block {
        out.failing.extend(&paths);
        match statement {
            Stmt::Declare { .. } => {}
            Stmt::Assign { name, .. } => paths = paths.iter().map(|p| p | bit(name)).collect(),
            Stmt::Use { reads, .. } => look(reads, &paths, seen),
            Stmt::Break { .. } => out.breaks.extend(std::mem::take(&mut paths)),
            Stmt::Continue { .. } => out.continues.extend(std::mem::take(&mut paths)),
            Stmt::Exit { .. } => paths.clear(),
            Stmt::Branch {
                then, otherwise, ..
            } => {
                let a = execute(then, paths.clone(), seen);
                let b = execute(otherwise, paths, seen);
                paths = a.next.union(&b.next).copied().collect();
                for side in [a, b] {
                    out.breaks.extend(side.breaks);
                    out.continues.extend(side.continues);
                    out.failing.extend(side.failing);
                }
            }
            Stmt::While { body, .. } | Stmt::Until { body, .. } => {
                // Repeat until no new path appears; there are only four.
                let mut head = paths.clone();
                loop {
                    let round = execute(body, head.clone(), seen);
                    let end: Paths = round.next.union(&round.continues).copied().collect();
                    let before = head.len();
                    head.extend(&end);
                    out.failing.extend(round.failing);
                    if head.len() == before {
                        paths = if matches!(statement, Stmt::While { .. }) {
                            head.union(&round.breaks).copied().collect()
                        } else {
                            end.union(&round.breaks).copied().collect()
                        };
                        break;
                    }
                }
            }
            Stmt::Try { body, handler, .. } => {
                let tried = execute(body, paths, seen);
                let mut failed = tried.failing;
                failed.extend(&tried.next);
                let caught = execute(handler, failed, seen);
                paths = tried.next.union(&caught.next).copied().collect();
                out.breaks.extend(tried.breaks);
                out.breaks.extend(caught.breaks);
                out.continues.extend(tried.continues);
                out.continues.extend(caught.continues);
                out.failing.extend(caught.failing);
            }
        }
        out.failing.extend(&paths);
    }
    out.next = paths;
    out
}

fn generate(seed: &mut u64, line: &mut usize, depth: usize, in_loop: bool) -> Vec<Stmt> {
    let mut random = |below: u64| {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed % below
    };
    let count = 1 + random(3);
    let choices: Vec<(u64, &str)> = (0..count)
        .map(|_| (random(10), if random(2) == 0 { "x" } else { "y" }))
        .collect();
    choices
        .into_iter()
        .map(|(kind, name)| {
            *line += 1;
            let here = *line;
            let mut block = |line: &mut usize, looping| generate(seed, line, depth + 1, looping);
            match kind {
                0 | 1 => assign(name, here),
                3 if depth < 3 => {
                    let then = block(line, in_loop);
                    branch(then, block(line, in_loop), here)
                }
                4 if depth < 3 => repeat(block(line, true), here),
                5 if depth < 3 => until(block(line, true), here),
                6 if depth < 3 => {
                    let body = block(line, in_loop);
                    attempt(body, block(line, in_loop), here)
                }
                7 if in_loop => Stmt::Break { span: span(here) },
                8 if in_loop => Stmt::Continue { span: span(here) },
                9 => stop(here),
                _ => show(name, here),
            }
        })
        .collect()
}

#[test]
fn never_claims_more_than_the_paths_allow() {
    let mut seed = 0x2545_f491_4f6c_dd1d;
    let mut judged = 0;
    for case in 0..5_000 {
        let mut line = 2;
        let mut program = vec![declare("x", 1), declare("y", 2)];
        program.extend(generate(&mut seed, &mut line, 0, false));
        let mut seen = BTreeMap::new();
        execute(&program, Paths::from([0]), &mut seen);
        for read in run(&program).reads {
            let paths = seen.get(&read.read);
            let reached = |assigned| paths.is_some_and(|p| p.contains(&assigned));
            let sound = match read.status {
                Status::Definite => !reached(false),
                Status::Uninitialized => !reached(true),
                Status::NotReached => paths.is_none(),
                Status::Possibly => true,
            };
            assert!(sound, "case {case}: {read:?} in {program:?}");
            let explained = matches!(read.status, Status::Possibly | Status::Uninitialized);
            assert_eq!(read.reason.is_some(), explained, "case {case}: {read:?}");
            assert!(
                read.status != Status::Possibly || read.reason != Some(Reason::NeverAssigned),
                "case {case}: {read:?}"
            );
            judged += 1;
        }
    }
    assert!(judged > 5_000, "only {judged} reads");
}
