use super::*;

fn run(source: &str, input: &str) -> String {
    let mut out = Vec::new();
    check(source)
        .unwrap()
        .run(&mut input.as_bytes(), &mut out)
        .unwrap();
    String::from_utf8(out).unwrap()
}

fn rejects(source: &str, message: &str) {
    let error = check(source).err().expect(source);
    assert!(
        error.contains(message) && error.contains("No steps ran"),
        "{source}: {error}"
    );
}

#[test]
fn misplaced_otherwise_keeps_line_number_across_blank_crlf_lines() {
    rejects(
        "show \"before\"\r\n\r\nask for text as name\r\notherwise\r\n",
        "Line 4: Check the matching 'if' or 'repeat'",
    );
}

#[test]
fn missing_end_if_inside_repeat_points_to_if() {
    rejects(
        "repeat 1 times\n if 1 is 1\n ask for text as name\nend repeat",
        "Line 2: Close this 'if' with 'end if'",
    );
}

#[test]
fn nested_value_set_on_only_one_path_is_rejected() {
    rejects(
        "if 1 is 1\nif 1 is 2\nset result to 1\notherwise\nshow \"no\"\nend if\notherwise\nshow \"outer no\"\nend if\nshow result",
        "Line 10: 'result' might have no value here",
    );
}

#[test]
fn nested_blocks_accept_blank_lines_and_crlf() {
    let source = "set n to 1\r\n\r\nrepeat n times\r\n    if n is 1\r\n        show \"nested\"\r\n    end if\r\nend repeat\r\n";
    assert_eq!(run(source, ""), "nested\n");
}

#[test]
fn price_example() {
    assert_eq!(run(include_str!("../../examples/price.vilok"), ""), "25\n");
}

#[test]
fn previous_values_and_windows_text() {
    let source = "\u{feff}set a to 1 + 2\r\n\r\n set b to a\r\nset a to a + b\r\nshow a\r\nshow b";
    assert_eq!(run(source, ""), "6\n3\n");
}

#[test]
fn rejects_invalid_lines_before_running() {
    for bad in [
        "set a is 1",
        "set 1 to 2",
        "set b to b + 1",
        "set a to 1 +",
        "set a to 1 + 2 + 3",
        "set a to 9223372036854775808",
        "set a to \"hi\"",
        "allow reading files",
        "show",
        "set a to 2 extra",
        "show \"open",
        "show \"x\"y",
        "show \"\x1b[31m\"",
        "run shell",
        "end if",
        "otherwise",
        "ask for name",
    ] {
        rejects(&format!("set a to 1\n\n{bad}"), "Line 3");
    }
}

#[test]
fn check_does_not_execute_addition() {
    let program = check("set a to 9223372036854775807\nset a to a + 1").unwrap();
    let error = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
    assert!(error.contains("Line 2") && error.contains("Steps completed: 1"));
}

#[test]
fn quoted_text_preserves_spaces_and_unicode() {
    assert_eq!(
        run("set a to \" Hi  +  বন্ধু \"\nshow a\nshow \"\"", ""),
        " Hi  +  বন্ধু \n\n"
    );
}

#[test]
fn smart_delimiters_suggest_straight_quotes_before_running() {
    for bad in [
        "show “Hello world”",
        "show “Hello\"",
        "show \"Hello”",
        "set greeting to ”Hello“",
        "if name is “Ada”",
        "show \"Hi” + 2",
    ] {
        let source = format!("ask for text as name\n\n{bad}");
        rejects(
            &source,
            "Line 3: Use straight double quotes, like \"Hello\".",
        );
    }
    rejects("show \"unfinished", "Close the text");
}

#[test]
fn smart_quotes_inside_text_are_preserved() {
    let source =
        "set reply to \"She said “yes”\"\nif reply is \"She said “yes”\"\nshow reply\nend if";
    assert_eq!(run(source, ""), "She said “yes”\n");
}

#[test]
fn retries_numbers_and_accepts_zero() {
    let output = run("ask for a number as age\nshow age", "-1\n2.5\nno\n0\r\n");
    assert_eq!(output.matches("age: ").count(), 4);
    assert!(output.ends_with("age: 0\n"));
}

#[test]
fn input_ending_stops_the_script() {
    let program = check("ask for text as name\nshow \"should never run\"").unwrap();
    let mut output = Vec::new();
    let error = program.run(&mut &b""[..], &mut output).unwrap_err();
    assert!(error.contains("Input ended"));
    assert_eq!(output, b"name: ");
}

#[test]
fn shopping_with_and_without_items() {
    let source = include_str!("../../examples/shopping.vilok");
    assert!(run(source, "Ada Lovelace\n2\n10\n5\n").ends_with("Total in dollars\n15\n"));
    assert!(run(source, "Lin\n0\n").ends_with("Your basket is empty.\n"));
}

#[test]
fn both_paths_define_the_result() {
    let source = "ask for text as answer\nif answer is \"yes\"\nset n to 1\notherwise\nset n to 2\nend if\nshow n";
    assert_eq!(run(source, "yes\n"), "answer: 1\n");
    assert_eq!(run(source, "no\n"), "answer: 2\n");
}

#[test]
fn nested_blocks_and_repeat_count_taken_once() {
    let source = "set n to 2\nrepeat n times\nset n to 0\nrepeat 3 times\nif n is 0\nshow 1\nend if\nend repeat\nend repeat";
    assert_eq!(run(source, ""), "1\n".repeat(6));
}

#[test]
fn checks_all_paths() {
    rejects("repeat 0 times\nset a to 2\nend repeat\nshow a", "Line 4");
    rejects("if 1 is 1\nset a to 2\nend if\nshow a", "Line 4");
    rejects(
        "if 1 is 1\nshow 1\notherwise\nshow missing\nend if",
        "Line 4",
    );
    rejects("if 1 is \"1\"\nend if", "Compare");
    rejects("repeat \"3\" times\nend repeat", "whole number");
    rejects("show \"1\" + 1", "Only numbers");
}

#[test]
fn explains_unmatched_blocks() {
    rejects("if 1 is 1\nshow 2", "end if");
    rejects("repeat 3 times\nend if", "end repeat");
    rejects("if 1 is 1\notherwise\notherwise\nend if", "end if");
    rejects(&"repeat 1 times\n".repeat(33), "32 levels");
}

#[test]
fn limits_even_empty_loops() {
    let program = check("repeat 9223372036854775807 times\nend repeat").unwrap();
    assert!(
        program
            .run(&mut &b""[..], &mut Vec::new())
            .unwrap_err()
            .contains("one million")
    );
}

#[test]
fn names_the_right_word_for_common_slips() {
    rejects("Show \"hi\"", "Commands are lowercase. Write 'show'.");
    rejects(
        "if 1 is 1\nshow 1\nelse\nshow 2\nend if",
        "Line 3: Use 'otherwise'",
    );
    rejects(
        "if 1 is 1\nshow 1\nend",
        "Line 3: Write 'end if' or 'end repeat'.",
    );
    rejects(
        "repeat 2 times\nendrepeat",
        "Write 'end repeat' as two words.",
    );
    rejects("# add prices", "ViLok has no notes yet.");
    rejects("print \"hi\"", "Use 'show'");
    rejects("set my name to \"Sam\"", "Try 'myname'.");
    rejects("ask for a number as my age", "Try 'myage'.");
    rejects(
        "set x to 5\nif x is not 5\nend if",
        "only checks if two things are the same",
    );
    rejects(
        "set x to 5\nif x > 3\nend if",
        "only checks if two things are the same",
    );
    rejects("set x to 5\nif x == 5\nend if", "Use 'is' to compare");
    rejects("set x to 10 - 2", "can only add");
    rejects("set x to 1 + 2 + 3", "Add two values at a time.");
    rejects("show \"Total \" + 1", "use two 'show' lines");
}
