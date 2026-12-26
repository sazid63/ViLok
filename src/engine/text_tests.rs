//! Tests for the text operations approved on 2026-12-26: `length of` text,
//! `contains`, `starts with`, `ends with`, `uppercase of` and `lowercase of`.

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

fn check_is(left: &str, op: &str, right: &str) -> bool {
    let source = format!("if {left} {op} {right}\nshow \"yes\"\notherwise\nshow \"no\"\nend if");
    match run(&source, "").as_str() {
        "yes\n" => true,
        "no\n" => false,
        other => panic!("{source}: {other}"),
    }
}

#[test]
fn length_of_counts_characters_not_bytes() {
    assert_eq!(run("show length of \"hello\"", ""), "5\n");
    assert_eq!(run("show length of \"café\"", ""), "4\n");
    assert_eq!(run("show length of \"\"", ""), "0\n");
    assert_eq!(run("set name to \"Maya\"\nshow length of name", ""), "4\n");
}

#[test]
fn length_of_still_counts_list_items() {
    let source = "set words to list of \"a\", \"bb\", \"ccc\"\nshow length of words\nshow length of item 3 of words";
    assert_eq!(run(source, ""), "3\n3\n");
}

#[test]
fn length_of_works_on_answers_fields_and_in_maths() {
    let source = "ask for text as answer\nset card to record\n    title: \"Hi\"\nend record\nshow length of answer + length of title of card";
    assert_eq!(run(source, "hello\n"), "answer: 7\n");
}

#[test]
fn contains_starts_and_ends_match_exactly() {
    assert!(check_is("\"holiday\"", "contains", "\"lid\""));
    assert!(!check_is("\"holiday\"", "contains", "\"LID\""));
    assert!(check_is("\"holiday\"", "starts with", "\"hol\""));
    assert!(!check_is("\"holiday\"", "starts with", "\"day\""));
    assert!(check_is("\"photo.jpg\"", "ends with", "\".jpg\""));
    assert!(!check_is("\"photo.jpg\"", "ends with", "\".JPG\""));
}

#[test]
fn empty_and_equal_text_follow_the_rules() {
    for op in ["contains", "starts with", "ends with"] {
        assert!(check_is("\"abc\"", op, "\"\""), "{op} empty");
        assert!(check_is("\"\"", op, "\"\""), "empty {op} empty");
        assert!(check_is("\"abc\"", op, "\"abc\""), "{op} itself");
        assert!(!check_is("\"ab\"", op, "\"abc\""), "{op} longer");
    }
}

#[test]
fn multi_byte_characters_match_whole() {
    assert!(check_is("\"café au lait\"", "contains", "\"é a\""));
    assert!(check_is("\"naïve\"", "starts with", "\"naï\""));
    assert!(check_is("\"日本語\"", "ends with", "\"語\""));
}

#[test]
fn case_changes_use_unicode_rules() {
    assert_eq!(run("show uppercase of \"Hello\"", ""), "HELLO\n");
    assert_eq!(run("show lowercase of \"Hello\"", ""), "hello\n");
    assert_eq!(run("show uppercase of \"straße\"", ""), "STRASSE\n");
    assert_eq!(run("show lowercase of \"ÉCOLE\"", ""), "école\n");
    assert_eq!(run("show uppercase of \"\"", ""), "\n");
}

#[test]
fn lowercase_of_ignores_capitals_in_a_check() {
    assert!(check_is(
        "lowercase of \"Holiday.JPG\"",
        "ends with",
        "\".jpg\""
    ));
}

#[test]
fn checks_join_with_and_or_and_not() {
    let source = "set name to \"Sam Lee\"\nif name starts with \"Sam\" and name ends with \"Lee\"\nshow \"both\"\nend if\nif name contains \"x\" or name contains \"L\"\nshow \"either\"\nend if\nif not name contains \"x\"\nshow \"not\"\nend if";
    assert_eq!(run(source, ""), "both\neither\nnot\n");
}

#[test]
fn checks_make_yes_no_values() {
    let source = "set file_name to \"cat.png\"\nset is_picture to file_name ends with \".png\"\nshow is_picture";
    assert_eq!(run(source, ""), "yes\n");
}

#[test]
fn operations_work_in_lists_records_and_tasks() {
    let source = "set names to list of \"ana\", \"bo\"\nadd uppercase of item 1 of names to names\nshow names\nset person to record\n    name: lowercase of \"MAYA\"\n    letters: length of \"Maya\"\nend record\nshow name of person with letters of person\nset shout to loud using \"hey\"\nshow shout\ntask loud using words as text\n    give back uppercase of words\nend task";
    assert_eq!(run(source, ""), "ana, bo, ANA\nmaya 4\nHEY\n");
}

#[test]
fn for_each_can_filter_with_a_text_check() {
    let source = "set files to list of \"a.jpg\", \"b.txt\", \"C.JPG\"\nset pictures to 0\nfor each file in files\n    if lowercase of file ends with \".jpg\"\n        set pictures to pictures + 1\n    end if\nend for\nshow pictures";
    assert_eq!(run(source, ""), "2\n");
}

#[test]
fn a_growing_case_change_stops_at_the_joined_text_budget() {
    let budgets = Budgets {
        value_bytes: 5,
        ..Budgets::default()
    };
    let source = "set word to uppercase of \"ßßß\"\nshow word";
    let mut out = Vec::new();
    let error = check(source)
        .unwrap()
        .run_with_budgets(&mut &b""[..], &mut out, &budgets)
        .unwrap_err();
    assert!(out.is_empty());
    assert!(
        error.starts_with("Line 1: The changed text is too large. Use shorter text."),
        "{error}"
    );
}

#[test]
fn the_case_budget_is_never_caught_by_try() {
    let budgets = Budgets {
        value_bytes: 4,
        ..Budgets::default()
    };
    let source = "try\n    show uppercase of \"ßßß\"\notherwise\n    show \"caught\"\nend try";
    let mut out = Vec::new();
    let error = check(source)
        .unwrap()
        .run_with_budgets(&mut &b""[..], &mut out, &budgets)
        .unwrap_err();
    assert!(!String::from_utf8(out).unwrap().contains("caught"));
    assert!(error.contains("changed text is too large"), "{error}");
}

#[test]
fn checks_refuse_numbers_and_lists() {
    rejects(
        "set price to 5\nif price contains \"5\"\nshow 1\nend if",
        "'contains' works on text. 'price' is a number; use 'text from price' first.",
    );
    rejects(
        "if \"a\" starts with 5\nshow 1\nend if",
        "'starts with' works on text. This value is a number.",
    );
    rejects(
        "set scores to list of 1, 2\nif scores ends with \"2\"\nshow 1\nend if",
        "'ends with' works on text. 'scores' is a list;",
    );
}

#[test]
fn case_and_length_refuse_other_kinds() {
    rejects(
        "show length of 5",
        "'length of' works on text or a list. 5 is a number.",
    );
    rejects(
        "show uppercase of 5",
        "'uppercase of' works on text. Use 'text from' to turn a number into text first.",
    );
    rejects(
        "show lowercase of",
        "Add text after 'lowercase of', like 'lowercase of \"Sam\"'.",
    );
    rejects(
        "show length of",
        "Write 'length of name' to count the letters in text or the items in a list.",
    );
}

#[test]
fn common_slips_get_the_right_word() {
    rejects(
        "set n to \"x\"\nif n begins with \"A\"\nshow 1\nend if",
        "Write 'starts with', like 'if name starts with \"A\"'.",
    );
    rejects(
        "set n to \"x\"\nif n has \"a\"\nshow 1\nend if",
        "Write 'contains', like 'if name contains \"a\"'.",
    );
    rejects(
        "set n to \"x\"\nif n starts \"A\"\nshow 1\nend if",
        "Write 'starts with', like 'if name starts with \"A\"'.",
    );
    rejects(
        "set n to \"x\"\nif n contains\nshow 1\nend if",
        "Add the text to look for, like 'if name contains \"a\"'.",
    );
    rejects("show upper case of \"x\"", "Write 'uppercase' as one word.");
    rejects(
        "set n to \"x\"\nif n contains \"a\" is \"b\"\nshow 1\nend if",
        "Compare two values in one check.",
    );
}

#[test]
fn the_new_words_are_reserved() {
    for word in ["contains", "starts", "ends", "uppercase", "lowercase"] {
        rejects(&format!("set {word} to 1"), "is a reserved word.");
    }
}
