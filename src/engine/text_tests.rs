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
    let source = "set names to list of \"ana\", \"bo\"\nadd uppercase of item 1 of names to names\nshow names\nset person to record\n    name: lowercase of \"MAYA\"\n    size: length of \"Maya\"\nend record\nshow name of person with size of person\nset shout to loud using \"hey\"\nshow shout\ntask loud using words as text\n    give back uppercase of words\nend task";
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

// --- Second slice: trimmed, replace every, split, joined by, letters ---

fn run_budget(source: &str, budgets: &Budgets) -> (String, Result<(), String>) {
    let mut out = Vec::new();
    let result = check(source)
        .unwrap()
        .run_with_budgets(&mut &b""[..], &mut out, budgets);
    (String::from_utf8(out).unwrap(), result)
}

#[test]
fn trimmed_removes_white_space_at_both_ends_only() {
    assert_eq!(
        run("show \"[\" with trimmed \"  a  b  \" with \"]\"", ""),
        "[ a  b ]\n"
    );
    assert_eq!(run("show length of trimmed \"\"", ""), "0\n");
    // A non-breaking space and an ideographic space are Unicode white space.
    assert_eq!(run("show length of trimmed \"\u{a0}x\u{3000}\"", ""), "1\n");
    let answer = "ask for text as name\nset name to trimmed name\nshow length of name";
    assert_eq!(run(answer, "   Sam   \n"), "name: 3\n");
}

#[test]
fn replace_every_changes_all_matches_in_one_pass() {
    let source = "set story to \"the cat sat on the cat mat\"\nreplace every \"cat\" with \"dog\" in story\nshow story";
    assert_eq!(run(source, ""), "the dog sat on the dog mat\n");
    let grow = "set s to \"aXa\"\nreplace every \"a\" with \"aa\" in s\nshow s";
    assert_eq!(run(grow, ""), "aaXaa\n");
    let none = "set s to \"\"\nreplace every \"x\" with \"y\" in s\nshow length of s";
    assert_eq!(run(none, ""), "0\n");
    let remove = "set s to \"a-b-c\"\nreplace every \"-\" with \"\" in s\nshow s";
    assert_eq!(run(remove, ""), "abc\n");
    let accents = "set s to \"café café\"\nreplace every \"é\" with \"e\" in s\nshow s";
    assert_eq!(run(accents, ""), "cafe cafe\n");
}

#[test]
fn replace_every_keeps_the_old_text_when_the_budget_stops_it() {
    let budgets = Budgets {
        value_bytes: 8,
        ..Budgets::default()
    };
    let source = "set s to \"aaaa\"\ntry\n    replace every \"a\" with \"bbb\" in s\notherwise\n    show \"caught\"\nend try\nshow s";
    let (out, result) = run_budget(source, &budgets);
    assert!(!out.contains("caught"));
    let error = result.unwrap_err();
    assert!(error.contains("The changed text is too large."), "{error}");
}

#[test]
fn an_empty_search_found_at_run_time_can_be_caught() {
    let source = "set nothing_here to \"\"\nset s to \"abc\"\ntry\n    replace every nothing_here with \"x\" in s\notherwise\n    show \"empty search\"\nend try\nshow s";
    assert_eq!(run(source, ""), "empty search\nabc\n");
}

#[test]
fn split_at_a_separator_keeps_empty_pieces() {
    let source = "set parts to split \",a,,b,\" at \",\"\nshow length of parts\nshow item 2 of parts\nshow length of item 3 of parts";
    assert_eq!(run(source, ""), "5\na\n0\n");
    let multi = "set parts to split \"x→y→z\" at \"→\"\nshow parts";
    assert_eq!(run(multi, ""), "x, y, z\n");
    let missing = "set parts to split \"abc\" at \",\"\nshow parts";
    assert_eq!(run(missing, ""), "abc\n");
}

#[test]
fn split_at_spaces_skips_runs_of_white_space() {
    let source =
        "set words to split \"  one   two three \" at spaces\nshow length of words\nshow words";
    assert_eq!(run(source, ""), "3\none, two, three\n");
}

#[test]
fn split_into_no_words_is_a_catchable_failure() {
    let source = "try\n    set words to split \"   \" at spaces\n    show words\notherwise\n    show \"no words\"\nend try";
    assert_eq!(run(source, ""), "no words\n");
    let sep = "set sep to \"\"\ntry\n    set parts to split \"ab\" at sep\n    show parts\notherwise\n    show \"empty separator\"\nend try";
    assert_eq!(run(sep, ""), "empty separator\n");
}

#[test]
fn split_stops_at_the_list_item_limit() {
    let source = format!(
        "try\n    set parts to split \"{}\" at \",\"\notherwise\n    show \"caught\"\nend try",
        ",".repeat(10_000)
    );
    let (out, result) = run_budget(&source, &Budgets::default());
    assert!(!out.contains("caught"));
    let error = result.unwrap_err();
    assert!(error.contains("at most 10000 items"), "{error}");
}

#[test]
fn a_split_list_works_like_any_list() {
    let source = "set words to split \"red green blue\" at spaces\nadd \"pink\" to words\nset count to 0\nfor each word in words\n    if word contains \"e\"\n        set count to count + 1\n    end if\nend for\nshow count\nshow words joined by \"/\"";
    assert_eq!(run(source, ""), "3\nred/green/blue/pink\n");
}

#[test]
fn joined_by_writes_numbers_like_show() {
    let source = "set prices to list of 1, 2.50, -3\nshow prices joined by \" + \"";
    assert_eq!(run(source, ""), "1 + 2.5 + -3\n");
    let single = "set one to list of \"only\"\nshow one joined by \", \"";
    assert_eq!(run(single, ""), "only\n");
}

#[test]
fn joined_by_stops_at_the_joined_text_budget() {
    let budgets = Budgets {
        value_bytes: 6,
        ..Budgets::default()
    };
    let source = "set words to list of \"abc\", \"def\"\nshow words joined by \", \"";
    let (out, result) = run_budget(source, &budgets);
    assert!(out.is_empty());
    let error = result.unwrap_err();
    assert!(error.contains("The joined text is too large."), "{error}");
}

#[test]
fn letter_forms_count_characters_from_one() {
    assert_eq!(run("show letter 1 of \"Maya\"", ""), "M\n");
    assert_eq!(run("show letter 4 of \"Maya\"", ""), "a\n");
    assert_eq!(run("show letters 2 through 3 of \"café\"", ""), "af\n");
    assert_eq!(run("show letters 2 through 2 of \"日本語\"", ""), "本\n");
    assert_eq!(run("show letters 1 through 2 of \"café\"", ""), "ca\n");
    assert_eq!(run("show letters 1 through 3 of \"abc\"", ""), "abc\n");
    // An accent typed as its own character counts as its own letter.
    assert_eq!(run("show length of \"e\u{301}\"", ""), "2\n");
    assert_eq!(run("show letter 1 of \"e\u{301}\"", ""), "e\n");
}

#[test]
fn letter_positions_out_of_range_are_catchable_failures() {
    for (expression, message) in [
        (
            "letter 5 of \"Maya\"",
            "This text has 4 letters, so there is no letter 5.",
        ),
        (
            "letter 0 of \"Maya\"",
            "Use a positive whole number for a letter number",
        ),
        (
            "letter -1 of \"Maya\"",
            "Use a positive whole number for a letter number",
        ),
        (
            "letter 1.5 of \"Maya\"",
            "Use a positive whole number for a letter number",
        ),
        (
            "letter 1 of \"\"",
            "This text has 0 letters, so there is no letter 1.",
        ),
        (
            "letters 3 through 2 of \"Maya\"",
            "Letters 3 through 2 run backwards.",
        ),
        ("letters 2 through 9 of \"Maya\"", "there is no letter 9."),
        (
            "letter 99999999999999999999 of \"Maya\"",
            "This number is too large",
        ),
    ] {
        let plain = format!("show {expression}");
        if let Ok(program) = check(&plain) {
            let error = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
            assert!(error.contains(message), "{expression}: {error}");
            let caught =
                format!("try\n    show {expression}\notherwise\n    show \"caught\"\nend try");
            assert_eq!(run(&caught, ""), "caught\n", "{expression}");
        } else {
            let error = check(&plain).err().unwrap();
            assert!(error.contains(message), "{expression}: {error}");
        }
    }
}

#[test]
fn candidate_first_and_last_letter_support_unicode() {
    assert_eq!(
        run(
            "show first letter of \"বাংলা\"\nshow last letter of \"Hi!\"\nshow last letter of \"A😀\"",
            ""
        ),
        "ব\n!\n😀\n",
    );
    let program = check("show first letter of \"\"").unwrap();
    let error = program.run(&mut &b""[..], &mut Vec::new()).unwrap_err();
    assert!(error.contains("This text is empty"), "{error}");
    rejects("show last letter of 5", "'last letter of' works on text");
}

#[test]
fn second_slice_works_in_tasks_and_records() {
    let source = "set tidy to clean using \"  Hello World  \"\nshow tidy\nset card to record\n    initial: letter 1 of \"Maya\"\n    rest: trimmed \" aya \"\nend record\nshow initial of card with rest of card\ntask clean using raw as text\n    set result to trimmed raw\n    replace every \" \" with \"_\" in result\n    give back lowercase of result\nend task";
    assert_eq!(run(source, ""), "hello_world\nM aya\n");
}

#[test]
fn second_slice_refuses_wrong_kinds_and_wording() {
    rejects("show trimmed 5", "'trimmed' works on text.");
    rejects("show split 5 at \",\"", "'split' works on text.");
    rejects("show split \"a\" \",\"", "Add 'at' and where to split");
    rejects("show split \"a\" at 5", "Split at text");
    rejects(
        "show split \"a\" at \"\"",
        "Split at something with at least one character",
    );
    rejects("set n to 5\nshow n joined by \",\"", "'n' is not a list.");
    rejects(
        "set flags to list of yes, no\nshow flags joined by \",\"",
        "'joined by' works on lists of text or numbers.",
    );
    rejects(
        "show letters 2 to 3 of \"Maya\"",
        "Write 'through' between the numbers",
    );
    rejects(
        "show letter \"a\" of \"Maya\"",
        "Use a whole number for the letter position",
    );
    rejects(
        "show letters 2 of \"Maya\"",
        "Write 'letters 2 through 4 of name'.",
    );
    rejects("show letter 1 of 5", "'letter' works on text.");
    rejects(
        "set n to 5\nreplace every \"a\" with \"b\" in n",
        "'replace every' changes text. 'n' is a number.",
    );
    rejects(
        "set s to \"x\"\nreplace every \"a\" in s",
        "Write 'replace every \"cat\" with \"dog\" in story'.",
    );
    rejects(
        "set s to \"x\"\nreplace every 1 with \"b\" in s",
        "Replace text with text",
    );
    rejects(
        "set s to \"x\"\nreplace every \"\" with \"b\" in s",
        "Look for at least one character to replace.",
    );
    rejects(
        "replace every \"a\" with \"b\" in missing",
        "'missing' might have no value here.",
    );
}

#[test]
fn the_second_slice_words_are_reserved() {
    for word in [
        "trimmed", "every", "split", "spaces", "joined", "letter", "letters", "through",
    ] {
        rejects(&format!("set {word} to 1"), "is a reserved word.");
    }
}
