//! Tests for the `try` ... `otherwise` ... `end try` block, approved on
//! 2026-12-26 (question 11 in `docs/design/decisions-needed.md`).

use super::*;

fn run(source: &str, input: &str) -> String {
    let mut out = Vec::new();
    check(source)
        .unwrap()
        .run(&mut input.as_bytes(), &mut out)
        .unwrap();
    String::from_utf8(out).unwrap()
}

fn run_err(source: &str, input: &str, budgets: &Budgets) -> (String, String) {
    let mut out = Vec::new();
    let error = check(source)
        .unwrap()
        .run_with_budgets(&mut input.as_bytes(), &mut out, budgets)
        .unwrap_err();
    (String::from_utf8(out).unwrap(), error)
}

fn rejects(source: &str, message: &str) {
    let error = check(source).err().expect(source);
    assert!(
        error.contains(message) && error.contains("No steps ran"),
        "{source}: {error}"
    );
}

#[test]
fn steps_run_normally_when_nothing_fails() {
    let source = "try\n    show \"one\"\n    show \"two\"\notherwise\n    show \"skipped\"\nend try\nshow \"after\"";
    assert_eq!(run(source, ""), "one\ntwo\nafter\n");
}

#[test]
fn division_by_zero_skips_the_rest_and_runs_otherwise() {
    let source = "set people to 0\ntry\n    show \"start\"\n    set share to 12 / people\n    show \"never\"\notherwise\n    show \"Nobody to share with.\"\nend try\nshow \"after\"";
    assert_eq!(run(source, ""), "start\nNobody to share with.\nafter\n");
}

#[test]
fn a_failed_step_does_not_change_its_target() {
    let source = "set share to 5\nset people to 0\ntry\n    set share to 12 / people\notherwise\n    show \"kept\" with share\nend try\nshow share";
    assert_eq!(run(source, ""), "kept 5\n5\n");
}

#[test]
fn completed_list_changes_stay_done() {
    let source = "set fruits to list of \"apple\", \"pear\"\ntry\n    add \"plum\" to fruits\n    remove item 9 from fruits\n    add \"never\" to fruits\notherwise\n    show \"No item 9.\"\nend try\nshow fruits";
    assert_eq!(run(source, ""), "No item 9.\napple, pear, plum\n");
}

#[test]
fn missing_item_read_overflow_and_bad_repeat_count_are_skippable() {
    for failing in [
        "show item 4 of scores",
        "replace item 0 of scores with 1",
        "set big to 9223372036854775807 + 1",
        "repeat 0 - 1 times\nshow \"x\"\nend repeat",
        "repeat 1 / 2 times\nshow \"x\"\nend repeat",
        "show remainder of 5 divided by 0",
        "show number from \"twelve\"",
        "show round (1 / 0) to 2 places",
    ] {
        let source = format!(
            "set scores to list of 1, 2\ntry\n{failing}\notherwise\nshow \"caught\"\nend try"
        );
        assert_eq!(run(&source, ""), "caught\n", "{failing}");
    }
}

#[test]
fn a_failure_inside_a_nested_block_is_caught() {
    let source = "set nums to list of 1, 0, 2\ntry\n    for each n in nums\n        if n is not 5\n            show 10 / n\n        end if\n    end for\notherwise\n    show \"stopped at zero\"\nend try";
    assert_eq!(run(source, ""), "10\nstopped at zero\n");
}

#[test]
fn a_task_failure_is_caught_and_the_caller_keeps_its_values() {
    let source = "set total to 7\ntry\n    set share to share_out using 10, 0\notherwise\n    show \"total is still\" with total\nend try\ntask share_out using amount as number, people as number\n    give back amount / people\nend task";
    assert_eq!(run(source, ""), "total is still 7\n");
}

#[test]
fn the_inner_try_handles_its_own_failure() {
    let source = "try\n    try\n        show 1 / 0\n    otherwise\n        show \"inner\"\n    end try\n    show \"outer goes on\"\notherwise\n    show \"outer\"\nend try";
    assert_eq!(run(source, ""), "inner\nouter goes on\n");
}

#[test]
fn a_failure_in_otherwise_goes_to_the_next_try_out() {
    let source = "try\n    try\n        show 1 / 0\n    otherwise\n        show 2 / 0\n    end try\notherwise\n    show \"outer caught it\"\nend try";
    assert_eq!(run(source, ""), "outer caught it\n");
}

#[test]
fn a_failure_in_otherwise_without_an_outer_try_stops_the_run() {
    let source = "try\n    show 1 / 0\notherwise\n    show \"handling\"\n    show 2 / 0\nend try";
    let (out, error) = run_err(source, "", &Budgets::default());
    assert_eq!(out, "handling\n");
    assert!(
        error.starts_with("Line 5: You cannot divide by zero."),
        "{error}"
    );
}

#[test]
fn the_otherwise_steps_run_at_most_once_per_failure() {
    let source = "set count to 0\nrepeat 3 times\n    try\n        show 1 / 0\n    otherwise\n        set count to count + 1\n    end try\nend repeat\nshow count";
    assert_eq!(run(source, ""), "3\n");
}

#[test]
fn the_step_limit_is_never_caught() {
    let source = "repeat 2000000 times\n    try\n        set x to 1\n    otherwise\n        show \"caught\"\n    end try\nend repeat";
    let (out, error) = run_err(source, "", &Budgets::default());
    assert!(!out.contains("caught"));
    assert!(error.contains("one million steps"), "{error}");
}

#[test]
fn a_closed_answer_box_is_never_caught() {
    let source = "try\n    ask for a number as age\notherwise\n    show \"caught\"\nend try";
    let (out, error) = run_err(source, "", &Budgets::default());
    assert!(!out.contains("caught"));
    assert!(error.contains("Input ended"), "{error}");
}

#[test]
fn the_output_budget_is_never_caught() {
    let budgets = Budgets {
        output_bytes: 8,
        ..Budgets::default()
    };
    let source = "try\n    show \"far too much output\"\notherwise\n    show \"caught\"\nend try";
    let (out, error) = run_err(source, "", &budgets);
    assert!(!out.contains("caught"));
    assert!(error.contains("more than"), "{error}");
}

#[test]
fn the_joined_text_budget_is_never_caught() {
    let budgets = Budgets {
        value_bytes: 4,
        ..Budgets::default()
    };
    let source =
        "try\n    set words to \"long\" with \"text\"\notherwise\n    show \"caught\"\nend try";
    let (out, error) = run_err(source, "", &budgets);
    assert!(!out.contains("caught"));
    assert!(error.contains("joined text is too large"), "{error}");
}

#[test]
fn steps_completed_counts_finished_try_and_otherwise_steps() {
    let source =
        "try\n    show \"a\"\n    show 1 / 0\notherwise\n    show \"b\"\nend try\nshow 1 / 0";
    let (_, error) = run_err(source, "", &Budgets::default());
    // show "a", show "b" and the finished try block itself.
    assert!(error.ends_with("Steps completed: 3."), "{error}");
}

#[test]
fn a_name_set_only_inside_try_may_have_no_value_after() {
    rejects(
        "try\n    set n to 1\notherwise\n    show \"no\"\nend try\nshow n",
        "Line 6: 'n' might have no value here",
    );
}

#[test]
fn otherwise_cannot_read_a_name_set_inside_try() {
    rejects(
        "try\n    set n to 1\notherwise\n    show n\nend try",
        "Line 4: 'n' might have no value here",
    );
}

#[test]
fn a_name_set_on_both_paths_is_usable_after() {
    let source = "try\n    set n to 10 / 0\notherwise\n    set n to 0\nend try\nshow n";
    assert_eq!(run(source, ""), "0\n");
}

#[test]
fn candidate_error_message_is_available_in_otherwise() {
    let output = run(
        "try\nset amount to number from \"ten\"\notherwise\nshow error message\nend try",
        "",
    );
    assert!(output.contains("This text is not a supported number"));

    let program = check("show error message").unwrap();
    let error = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
    assert!(error.contains("Use 'error message' only inside"));
}

#[test]
fn otherwise_is_required() {
    rejects(
        "try\n    show \"x\"\nend try",
        "Line 1: Add 'otherwise' and the steps to run if a step fails",
    );
}

#[test]
fn both_blocks_need_a_step() {
    rejects(
        "try\notherwise\n    show \"y\"\nend try",
        "Line 1: Put the steps to try between 'try' and 'otherwise'.",
    );
    rejects(
        "try\n    show \"x\"\notherwise\n    note nothing here\nend try",
        "Line 3: Add at least one step after 'otherwise'",
    );
}

#[test]
fn try_must_be_closed_and_have_one_otherwise() {
    rejects(
        "try\n    show \"x\"\notherwise\n    show \"y\"",
        "Line 1: Close this 'try' with 'end try' on its own line.",
    );
    rejects(
        "try\n    show \"x\"\notherwise\n    show \"y\"\notherwise\n    show \"z\"\nend try",
        "Line 5: Use 'otherwise' only once in a 'try'; close the block with 'end try'.",
    );
    rejects(
        "try\n    show \"x\"\notherwise\n    show \"y\"\nend if",
        "Line 1: Close this 'try' with 'end try' on its own line.",
    );
}

#[test]
fn try_stands_alone_and_is_reserved() {
    rejects(
        "try show \"x\"",
        "Line 1: Write 'try' on its own line, with the steps to try under it.",
    );
    rejects("set try to 4", "'try' is a reserved word.");
}

#[test]
fn try_counts_toward_the_block_depth_limit() {
    let mut source = String::new();
    for _ in 0..33 {
        source.push_str("try\n");
    }
    source.push_str("show \"deep\"\n");
    for _ in 0..33 {
        source.push_str("otherwise\nshow \"x\"\nend try\n");
    }
    rejects(&source, "Too many blocks inside each other.");
}

#[test]
fn hints_name_try_for_common_slips() {
    rejects(
        "Try\nshow 1\notherwise\nshow 2\nend try",
        "Commands are lowercase. Write 'try'.",
    );
    rejects("tyr", "Did you mean 'try'?");
    rejects(
        "show 1\nend",
        "Write 'end if', 'end repeat', 'end for' or 'end try'.",
    );
}
