#![forbid(unsafe_code)]

#[path = "../src/contextual_completion_prototype.rs"]
mod contextual_completion_prototype;

use contextual_completion_prototype::{
    CandidateKind, Completion, Context, Error, Input, Limits, Span, Symbol, SymbolKind, complete,
};
use vilok::engine::check;

fn symbol(name: &str, kind: SymbolKind) -> Symbol<'_> {
    Symbol {
        name,
        kind,
        constant: false,
    }
}

const PREAMBLE: &str = "set total to 0\nset name to \"a\"\nset ready to no\n\
                        set scores to list of 1, 2\nset tags to list of \"x\"\nkeep limit to 5\n";

fn symbols() -> Vec<Symbol<'static>> {
    let mut all = vec![
        symbol("total", SymbolKind::Number),
        symbol("name", SymbolKind::Text),
        symbol("ready", SymbolKind::Boolean),
        symbol("scores", SymbolKind::NumberList),
        symbol("tags", SymbolKind::TextList),
    ];
    all.push(Symbol {
        name: "limit",
        kind: SymbolKind::Number,
        constant: true,
    });
    all
}

/// `|` marks the cursor.
fn at(marked: &str) -> Completion {
    let offset = marked.find('|').expect("cursor mark");
    let source = format!("{}{}", &marked[..offset], &marked[offset + 1..]);
    complete(&source, offset, &symbols(), &Limits::default()).expect("completion")
}

fn texts(completion: &Completion) -> Vec<&str> {
    completion
        .candidates
        .iter()
        .map(|c| c.text.as_str())
        .collect()
}

#[test]
fn completes_incomplete_calculator_statements() {
    assert_eq!(texts(&at("se|")), ["set"]);
    assert_eq!(texts(&at("set total |")), ["to"]);
    assert_eq!(texts(&at("set total to tot|")), ["total"]);
    assert_eq!(texts(&at("set total to total |")), ["+", "-", "*", "/"]);
    // Mixed signs need brackets, so only the same sign continues the line.
    assert_eq!(texts(&at("set total to total + 1 |")), ["+"]);
    assert_eq!(texts(&at("set total to total + |")), ["limit", "total"]);
    assert_eq!(at("set total to total + |").accepts, [Input::Number]);
    assert!(!at("set total to total + |").can_end);
    assert!(at("set total to total + 1 |").can_end);
}

#[test]
fn completes_incomplete_list_statements() {
    assert_eq!(texts(&at("add total to |")), ["scores"]);
    assert_eq!(texts(&at("add name to |")), ["tags"]);
    assert_eq!(texts(&at("remove item 1 from |")), ["scores", "tags"]);
    assert_eq!(texts(&at("replace item 1 of tags with |")), ["name"]);
    assert_eq!(texts(&at("for each score in |")), ["scores", "tags"]);
    assert_eq!(texts(&at("set total to item 1 of |")), ["scores"]);
}

#[test]
fn completes_incomplete_loop_statements() {
    assert_eq!(
        texts(&at("repeat |")),
        ["limit", "total", "each", "while", "until"]
    );
    assert_eq!(texts(&at("repeat 3 |")), ["times"]);
    assert_eq!(texts(&at("repeat each place from 1 |")), ["to", "down"]);
    assert_eq!(
        texts(&at("repeat while total is |"))[2..],
        ["not", "more", "less", "at"]
    );
    assert_eq!(
        texts(&at("repeat until ready is |")),
        ["ready", "yes", "no", "not"]
    );
    assert_eq!(texts(&at("repeat 2 times\n    br|")), ["break"]);
    assert_eq!(at("br|").context, Context::Invalid);
    assert_eq!(texts(&at("repeat 2 times\nend |")), ["repeat"]);
    assert_eq!(texts(&at("if ready is yes\noth|")), ["otherwise"]);
    assert_eq!(
        at("if ready is yes\notherwise\noth|").context,
        Context::Invalid
    );
}

#[test]
fn reports_exact_unicode_and_crlf_spans() {
    let source = "show \"café 😀\"\r\nshow \"né\" with na\r\nshow total";
    let cursor = source.rfind("na").unwrap() + 2;
    let found = complete(source, cursor, &symbols(), &Limits::default()).unwrap();
    assert_eq!(texts(&found), ["name"]);
    let span = found.candidates[0].replace;
    assert_eq!(
        span,
        Span {
            start: cursor - 2,
            end: cursor
        }
    );
    assert_eq!(&source[span.start..span.end], "na");

    // The whole word at the cursor is replaced, including characters after it.
    let source = "set total to toé𝛼 + 1";
    let start = source.find("toé").unwrap();
    let found = complete(source, start + 2, &symbols(), &Limits::default()).unwrap();
    let span = found.candidates[0].replace;
    assert_eq!(&source[span.start..span.end], "toé𝛼");
    let mut applied = source.to_string();
    applied.replace_range(span.start..span.end, &found.candidates[0].text);
    assert_eq!(applied, "set total to total + 1");

    // A byte order mark stays outside the first word.
    let found = complete("\u{feff}sh", 5, &symbols(), &Limits::default()).unwrap();
    assert_eq!(found.candidates[0].replace, Span { start: 3, end: 5 });
    let found = complete("\u{feff}", 0, &symbols(), &Limits::default()).unwrap();
    assert_eq!(found.candidates[0].replace, Span { start: 3, end: 3 });
}

#[test]
fn rejects_invalid_offsets() {
    for (source, offset) in [("show", 5), ("é", 1), ("😀", 2), ("a\r\nb", 2)] {
        assert_eq!(
            complete(source, offset, &[], &Limits::default()),
            Err(Error::InvalidOffset),
            "{source:?} at {offset}"
        );
    }
    for offset in [0, 1, 3, 4] {
        assert!(complete("a\r\nb", offset, &[], &Limits::default()).is_ok());
    }
}

#[test]
fn offers_nothing_in_comments_text_or_unmodelled_forms() {
    for marked in ["note set |", "    note|", "|note hi"] {
        assert_eq!(at(marked).context, Context::Comment, "{marked}");
    }
    for marked in [
        "show \"set |\"",
        "show \"ab|",
        "show \"ab\"|",
        "show |\"ab\"",
    ] {
        assert_eq!(at(marked).context, Context::Text, "{marked}");
    }
    for marked in ["set total to (|", "set item to record\n    pri|"] {
        assert_eq!(at(marked).context, Context::Unsupported, "{marked}");
    }
    for marked in ["note a|", "show \"a|", "set total to (1 |"] {
        assert!(at(marked).candidates.is_empty(), "{marked}");
    }
}

#[test]
fn separates_incomplete_from_invalid_partial_source() {
    for marked in [
        "|",
        "set |",
        "set new_na|",
        "set total to 4|",
        "ask for a number as |",
        "if name contains |",
    ] {
        assert_eq!(at(marked).context, Context::Statement, "{marked}");
    }
    for marked in [
        "show show |",
        "set limit |",
        "set total to name |",
        "set Bad |",
        "set total to total + name |",
        "add ready to |",
        "if total is 1 and total is 2 or |",
        "shw|",
        "end repeat\n|",
        "repeat 2 times\nend if\n|",
    ] {
        let found = at(marked);
        assert_eq!(found.context, Context::Invalid, "{marked}");
        assert!(found.candidates.is_empty(), "{marked}");
    }
}

#[test]
fn rejects_duplicate_and_invalid_names() {
    let number = SymbolKind::Number;
    let twice = [symbol("a", number), symbol("a", SymbolKind::Text)];
    assert_eq!(
        complete("", 0, &twice, &Limits::default()),
        Err(Error::DuplicateSymbol(1))
    );
    for bad in ["", "Total", "a__b", "_a", "a_", "né", "set", "letters"] {
        assert_eq!(
            complete("", 0, &[symbol(bad, number)], &Limits::default()),
            Err(Error::InvalidSymbol(0)),
            "{bad:?}"
        );
    }
}

#[test]
fn symbol_order_does_not_change_the_result_and_words_are_approved_only() {
    let forward = complete("show ", 5, &symbols(), &Limits::default()).unwrap();
    let mut reversed = symbols();
    reversed.reverse();
    assert_eq!(
        forward,
        complete("show ", 5, &reversed, &Limits::default()).unwrap()
    );
    assert_eq!(forward.candidates[0].kind, CandidateKind::Symbol);
    let start = at("|");
    for proposal in ["insert", "clear", "fail", "count", "stop", "skip", "do"] {
        assert!(!texts(&start).contains(&proposal), "{proposal}");
    }
    assert!(!texts(&at("if name |")).contains(&"matches"));
    assert_eq!(
        at("if total is |")
            .candidates
            .iter()
            .filter(|c| c.text == "between")
            .count(),
        0
    );
}

#[test]
fn every_limit_is_inclusive() {
    let names = symbols();
    let source = "repeat 2 times\n    show ";
    let full = complete(source, source.len(), &names, &Limits::default()).unwrap();
    let exact = Limits {
        max_source_bytes: source.len(),
        max_symbols: names.len(),
        max_name_bytes: "scores".len(),
        max_depth: 1,
        max_work: full.work,
        max_candidates: full.candidates.len(),
    };
    let run = |limits: Limits| complete(source, source.len(), &names, &limits);
    assert_eq!(run(exact), Ok(full.clone()));
    let less = |change: fn(&mut Limits)| {
        let mut limits = exact;
        change(&mut limits);
        run(limits)
    };
    assert_eq!(less(|l| l.max_source_bytes -= 1), Err(Error::SourceLimit));
    assert_eq!(less(|l| l.max_symbols -= 1), Err(Error::SymbolLimit));
    assert_eq!(less(|l| l.max_name_bytes -= 1), Err(Error::NameLimit));
    assert_eq!(less(|l| l.max_depth -= 1), Err(Error::DepthLimit));
    assert_eq!(less(|l| l.max_work -= 1), Err(Error::WorkLimit));
    let capped = less(|l| l.max_candidates -= 1).unwrap();
    assert!(capped.truncated);
    assert_eq!(
        capped.candidates,
        full.candidates[..full.candidates.len() - 1]
    );
    for max_work in 0..full.work {
        assert_eq!(run(Limits { max_work, ..exact }), Err(Error::WorkLimit));
    }
}

/// Finishes a line with the blocks it needs, so the real checker can judge it.
fn program(line: &str) -> String {
    let close = |kind: &str| format!("{PREAMBLE}{line}\n    show 1\nend {kind}\n");
    match line.split_whitespace().next() {
        Some("if") => close("if"),
        Some("repeat") => close("repeat"),
        Some("for") => close("for"),
        Some("try") => format!("{PREAMBLE}try\n    show 1\notherwise\n    show 2\nend try\n"),
        _ => format!("{PREAMBLE}{line}\n"),
    }
}

/// Follows every candidate, and one sample of each typed input, for a few words.
fn walk(line: &str, depth: usize, checked: &mut usize) {
    let source = format!("{line} ");
    let source = if line.is_empty() { "" } else { &source };
    let found = complete(source, source.len(), &symbols(), &Limits::default()).unwrap();
    assert_eq!(found.context, Context::Statement, "dead end after {line:?}");
    if found.can_end {
        let program = program(line);
        if let Err(problem) = check(&program) {
            panic!("offered a line the checker rejects: {line:?}: {problem}");
        }
        *checked += 1;
    }
    if depth == 0 {
        return;
    }
    let mut next: Vec<&str> = texts(&found);
    for input in &found.accepts {
        next.push(match input {
            Input::NewName => "fresh",
            Input::Number => "1",
            Input::QuotedText => "\"y\"",
        });
    }
    for word in next {
        // `note` starts a comment, and block words need an open block.
        if word != "note" {
            walk(format!("{line} {word}").trim_start(), depth - 1, checked);
        }
    }
}

#[test]
fn every_offered_statement_passes_the_real_checker() {
    let mut checked = 0;
    walk("", 9, &mut checked);
    assert!(checked > 1_000, "only {checked} statements were checked");
}
