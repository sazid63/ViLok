use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use vilok::engine;
use vilok::web::content::{self, EXAMPLES, LESSONS};
use vilok::web::find::{self, Direction, Match};
use vilok::web::highlight::{highlight_html, tokenize_line, tokenize_line_json};
use vilok::web::lesson_progress::{
    ProgramSelection, clear_progress, count_completed, lesson_nav, plan_startup, resume_lesson_id,
    toggle_lesson,
};
use vilok::web::markdown::render_markdown;
use vilok::web::play::{self, PLAYGROUND_OUTPUT_LIMIT, PLAYGROUND_OUTPUT_LIMIT_MESSAGE};
use vilok::web::site;
use vilok::web::verify;

fn run(source: &str, input: &str) -> play::PlayResult {
    play::run(source, input, PLAYGROUND_OUTPUT_LIMIT)
}

fn temp_dir(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vilok-web-test-{name}-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn gallery_examples_pass_check_and_run_with_expected_output() {
    for example in EXAMPLES {
        assert!(
            engine::check(example.code).is_ok(),
            "example '{}' failed check",
            example.id
        );
        let result = run(example.code, example.default_input);
        assert!(
            result.ok,
            "example '{}' failed run: {}",
            example.id, result.message
        );
    }

    let greeting = run(
        EXAMPLES.iter().find(|e| e.id == "greeting").unwrap().code,
        "Sam",
    );
    let greeting_text = String::from_utf8(greeting.output).unwrap();
    assert!(greeting_text.contains("What is your name?\n"));
    assert!(greeting_text.contains("Welcome! Sam\n"));

    let shopping = run(
        EXAMPLES.iter().find(|e| e.id == "shopping").unwrap().code,
        "Sam\n2\n10\n15",
    );
    let shopping_text = String::from_utf8(shopping.output).unwrap();
    assert!(shopping_text.contains("Total in dollars: 25\n"));

    let discount = run(
        EXAMPLES.iter().find(|e| e.id == "discount").unwrap().code,
        "120\n2",
    );
    let discount_text = String::from_utf8(discount.output).unwrap();
    assert!(discount_text.contains("Subtotal: 240\n"));
    assert!(discount_text.contains("Discount: 10\n"));
    assert!(discount_text.contains("Total: 230\n"));
    let no_discount = run(
        EXAMPLES.iter().find(|e| e.id == "discount").unwrap().code,
        "120\n1",
    );
    assert!(
        String::from_utf8(no_discount.output)
            .unwrap()
            .contains("No discount.")
    );

    let lists = run(EXAMPLES.iter().find(|e| e.id == "lists").unwrap().code, "");
    assert!(lists.ok, "{}", lists.message);
    assert_eq!(
        String::from_utf8(lists.output).unwrap(),
        "Items: 3\nFirst: milk\nmilk, wholegrain bread, apples\n"
    );
}

#[test]
fn lessons_verify_with_intentional_error_in_lesson_nine() {
    assert_eq!(LESSONS.len(), 10);
    for lesson in LESSONS {
        let checked = engine::check(lesson.code);
        if lesson.id == 9 {
            let message = checked.err().expect("lesson 9 should start with an error");
            assert!(message.contains("end if"), "{message}");
        } else {
            if let Err(message) = checked {
                panic!("lesson {} failed check: {message}", lesson.id);
            }
            let result = run(lesson.code, lesson.default_input);
            assert!(
                result.ok,
                "lesson {} failed run: {}",
                lesson.id, result.message
            );
        }
    }
}

#[test]
fn playground_behaviour_cases_match_browser_contract() {
    // Invalid numeric input retries.
    let quiz = EXAMPLES.iter().find(|e| e.id == "quiz").unwrap();
    let retry = run(quiz.code, "abc\n15\n");
    assert!(retry.ok, "{}", retry.message);
    let retry_text = String::from_utf8(retry.output).unwrap();
    assert!(retry_text.contains("Enter a number, like 5, -3 or 2.50."));
    assert!(retry_text.contains("Correct!"));

    // Unicode output and HTML-like text remain literal bytes.
    let uni = run("show \"Hello — বাংলা <script>alert(1)</script>\"", "");
    assert!(uni.ok);
    assert_eq!(
        String::from_utf8(uni.output).unwrap().trim(),
        "Hello — বাংলা <script>alert(1)</script>"
    );

    let type_check = run(
        "set ready to boolean from \"yes\"\n\
show type of ready\n\
if ready is a boolean\n\
show \"Ready\"\n\
end if",
        "",
    );
    assert!(type_check.ok, "{}", type_check.message);
    assert_eq!(
        String::from_utf8(type_check.output).unwrap(),
        "boolean\nReady\n"
    );

    // Smart quotes diagnostic.
    let smart = run("show “hi”", "");
    assert!(!smart.ok);
    assert!(smart.message.contains("straight double quotes"));

    // Empty program.
    let empty_check = run("", "");
    assert!(empty_check.ok);
    assert!(empty_check.output.is_empty());

    // Undefined variable.
    let undefined = run("show missingvar", "");
    assert!(!undefined.ok);
    assert!(undefined.message.contains("missingvar"));

    // Nested conditions and zero repeats.
    let nested = run(
        "set a to 1\nset b to 2\nif a is 1\n    if b is 2\n        show \"nested ok\"\n    end if\nend if\nrepeat 0 times\n    show \"never\"\nend repeat",
        "",
    );
    assert!(nested.ok);
    assert_eq!(
        String::from_utf8(nested.output).unwrap().trim(),
        "nested ok"
    );

    // Unexpected end of input.
    let eof = run("ask for text as name", "");
    assert!(!eof.ok);
    assert!(eof.message.contains("Input ended"));

    // Overflow does not corrupt later runs.
    let overflow = run("set big to 9223372036854775807\nset boom to big + 1", "");
    assert!(!overflow.ok);
    assert!(overflow.message.contains("too large"));
    let recovered = run("show \"recovered\"", "");
    assert!(recovered.ok);
    assert_eq!(
        String::from_utf8(recovered.output).unwrap().trim(),
        "recovered"
    );

    // 256 KiB output cap and recovery.
    let big = run(
        "repeat 30000 times\n    show \"0123456789\"\nend repeat",
        "",
    );
    assert!(!big.ok);
    assert!(big.message.contains("256 KB"), "{}", big.message);
    assert_eq!(big.message, PLAYGROUND_OUTPUT_LIMIT_MESSAGE);
    let after_big = run("show \"clean\"", "");
    assert!(after_big.ok);
    assert_eq!(String::from_utf8(after_big.output).unwrap().trim(), "clean");

    // CRLF line endings.
    let crlf = run("set x to 10\r\nset x to x + 5\r\nshow x\r\n", "");
    assert!(crlf.ok);
    assert_eq!(String::from_utf8(crlf.output).unwrap().trim(), "15");
}

#[test]
fn playground_joined_text_budget_stops_doubling() {
    let source = "set total to \"abcdefgh\"\nrepeat 17 times\nset total to total with total\nend repeat\nshow total";
    let result = run(source, "");
    assert!(!result.ok);
    assert!(result.output.is_empty());
    assert!(
        result.message.contains("joined text is too large"),
        "{}",
        result.message
    );
}

#[test]
fn highlighter_is_declarative_and_string_safe() {
    let tokens = tokenize_line("show \"if repeat end if otherwise\"");
    assert_eq!(tokens[0].kind, "cmd");
    assert_eq!(tokens[1].kind, "plain");
    assert_eq!(tokens[2].kind, "string");
    assert_eq!(tokens[2].text, "\"if repeat end if otherwise\"");

    let note = tokenize_line("    note buy milk");
    assert_eq!(note[0].kind, "plain");
    assert_eq!(note[1].kind, "comment");
    assert_eq!(note[1].text, "note buy milk");

    let if_line = tokenize_line("if subtotal is at least 100 and quantity is more than 1");
    assert_eq!(if_line[0].kind, "block");
    assert!(if_line.iter().any(|t| t.kind == "op" && t.text == "and"));
    assert!(if_line.iter().any(|t| t.kind == "op" && t.text == "at"));
    assert!(if_line.iter().any(|t| t.kind == "op" && t.text == "least"));
    assert!(if_line.iter().any(|t| t.kind == "num" && t.text == "100"));

    let closing = tokenize_line("end repeat");
    assert_eq!(closing.len(), 1);
    assert_eq!(closing[0].kind, "block");
    assert_eq!(closing[0].text, "end repeat");

    let record = tokenize_line("set product to record");
    assert!(
        record
            .iter()
            .any(|token| token.kind == "kw" && token.text == "record")
    );
    let record_close = tokenize_line("end record");
    assert_eq!(record_close.len(), 1);
    assert_eq!(record_close[0].kind, "block");

    let negative = tokenize_line("set total to a * -2");
    assert!(negative.iter().any(|t| t.kind == "op" && t.text == "*"));
    assert!(negative.iter().any(|t| t.kind == "num" && t.text == "-2"));

    let list = tokenize_line("set scores to list of 80, 91.5\n");
    assert!(list.iter().any(|t| t.kind == "kw" && t.text == "list"));
    assert!(list.iter().any(|t| t.kind == "kw" && t.text == "of"));
    assert!(list.iter().any(|t| t.kind == "num" && t.text == "91.5"));
    let update = tokenize_line("replace item 1 of scores with 95");
    assert!(
        update
            .iter()
            .any(|t| t.kind == "cmd" && t.text == "replace")
    );

    let html = highlight_html("note <tag> \"x\"\nshow \"<b>\"");
    assert!(html.contains("<span class=\"tok-comment\">note &lt;tag&gt; &quot;x&quot;</span>"));
    assert!(html.contains("<span class=\"tok-cmd\">show</span>"));
    assert!(html.contains("<span class=\"tok-str\">&quot;&lt;b&gt;&quot;</span>"));
    assert!(!html.contains("<tag>"));
    assert!(!html.contains("<b>"));
    assert!(!html.contains("<span class=\"tok-blk\">note</span>"));

    let json = tokenize_line_json("show \"x\"");
    assert_eq!(
        json,
        "[[\"cmd\",\"show\"],[\"plain\",\" \"],[\"string\",\"\\\"x\\\"\"]]"
    );
}

#[test]
fn indent_helper_handles_zero_point_three_blocks() {
    assert!(content::should_indent_after(
        "if a is at least 13 and a is at most 19"
    ));
    assert!(content::should_indent_after("    if x is 1"));
    assert!(content::should_indent_after("otherwise"));
    assert!(content::should_indent_after("  otherwise  "));
    assert!(content::should_indent_after("repeat 5 times"));
    assert!(content::should_indent_after("repeat count times"));
    assert!(!content::should_indent_after("repeat times"));
    assert!(!content::should_indent_after("repeat 5"));
    assert!(!content::should_indent_after("if"));
    assert!(!content::should_indent_after("end if"));
    assert!(!content::should_indent_after("show \"if a is b\""));
    assert!(!content::should_indent_after("note if this is only a note"));
}

#[test]
fn playground_json_contains_all_examples_lessons_and_prompt() {
    let raw = content::playground_json();
    assert!(raw.starts_with("{\"examples\":["));
    assert!(raw.ends_with("]}"));
    assert!(raw.contains("\"aiPrompt\":"));
    assert!(raw.contains("\"aiTips\":["));
    for example in EXAMPLES {
        assert!(raw.contains(&format!("\"id\":\"{}\"", example.id)));
        assert!(raw.contains(&format!(
            "\"defaultInput\":{}",
            json_like(example.default_input)
        )));
    }
    for lesson in LESSONS {
        assert!(raw.contains(&format!("\"id\":{}", lesson.id)));
        assert!(raw.contains(&format!("\"title\":{}", json_like(lesson.title))));
    }
    assert!(raw.contains("\\n"));
}

fn json_like(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[test]
fn engine_errors_still_pass_through_plain_runner() {
    assert!(engine::check("show \"ok\"").is_ok());
    let result = run("show missingvar", "");
    assert!(!result.ok);
    assert!(result.message.contains("No steps ran"));
    let runtime = run(
        "repeat 0 times\n    show \"never\"\nend repeat\nask for a number as x",
        "",
    );
    assert!(!runtime.ok);
    assert!(runtime.message.contains("Input ended"));
}

#[test]
fn markdown_renderer_escapes_html_and_builds_docs() {
    let rendered = render_markdown(
        "# Title\n\n## Getting started\n\nUse `<b>code</b>` and **bold** and *italic*.\n\n- one\n- [Guide](./guide.md)\n\n1. first\n2. second\n\n> quote\n\n---\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```vilok\nshow \"<hello>\"\n```\n\n<script>alert(1)</script>\n",
    );
    assert!(rendered.html.contains("<h1 id=\"title\">Title"));
    assert!(
        rendered
            .html
            .contains("<h2 id=\"getting-started\">Getting started")
    );
    assert!(rendered.html.contains("&lt;b&gt;code&lt;/b&gt;"));
    assert!(rendered.html.contains("<strong>bold</strong>"));
    assert!(rendered.html.contains("<em>italic</em>"));
    assert!(rendered.html.contains("<a href=\"/docs/guide/\">Guide</a>"));
    assert!(rendered.html.contains("<ul>"));
    assert!(rendered.html.contains("<ol>"));
    assert!(rendered.html.contains("<blockquote>quote</blockquote>"));
    assert!(rendered.html.contains("<hr>"));
    assert!(rendered.html.contains("<table>"));
    assert!(rendered.html.contains("data-lang=\"vilok\""));
    assert!(rendered.html.contains("show &quot;&lt;hello&gt;&quot;"));
    assert!(
        rendered
            .html
            .contains("&lt;script&gt;alert(1)&lt;/script&gt;")
    );
    assert!(!rendered.html.contains("<script>alert(1)</script>"));
    assert_eq!(rendered.toc.len(), 1);
    assert_eq!(rendered.toc[0].id, "getting-started");
    assert_eq!(rendered.toc[0].level, 2);
}

#[test]
fn markdown_links_rewrite_and_external_links_get_safe_attributes() {
    let rendered = render_markdown(
        "[guide](guide.md) [contrib](../CONTRIBUTING.md) [site](https://example.com/a?b=1&c=2) [quiz](../examples/quiz.vilok) [other](notes.md)",
    );
    assert!(rendered.html.contains("<a href=\"/docs/guide/\">guide</a>"));
    assert!(
        rendered
            .html
            .contains("<a href=\"/contribute/\">contrib</a>")
    );
    assert!(rendered.html.contains(
        "<a href=\"https://example.com/a?b=1&amp;c=2\" target=\"_blank\" rel=\"noopener noreferrer\">site</a>"
    ));
    assert!(
        rendered
            .html
            .contains("<a href=\"/examples/#quiz\">quiz</a>")
    );
    assert!(
        rendered
            .html
            .contains("https://github.com/sazid63/ViLok/blob/main/docs/notes.md")
    );
}

#[test]
fn site_and_playground_build_and_verify_in_fresh_directories() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let work = temp_dir("site");
    let dist = work.join("dist");
    let wasm = work.join("ui-bundle");
    fs::create_dir_all(&wasm).unwrap();
    fs::write(wasm.join("vilok_ui_bg.wasm"), b"\0asm-test").unwrap();
    for file in ["vilok_ui.js", "ui-page.js", "ui-worker.js"] {
        fs::write(
            wasm.join(file),
            "// fixture; actual bindings are tested by browser build",
        )
        .unwrap();
    }

    let playground_dist = work.join("playground-dist");
    let stats = site::build_playground(&root, &playground_dist, &wasm).unwrap();
    assert!(stats.wasm_bytes > 0);
    assert_eq!(
        verify::verify_playground_dist(&playground_dist).unwrap(),
        stats.wasm_bytes
    );

    let built = site::build_site(&root, &dist, Some(&wasm)).unwrap();
    assert!(built.has_wasm);
    assert_eq!(built.routes, 20);
    assert!(built.total_bytes > 0);
    let checked = verify::verify_site(&dist).unwrap();
    assert_eq!(checked.required_artifacts, 28);
    // The approved feature-selected gallery programs each add one searchable entry and
    // one Try in Playground link, including independently enabled builds.
    let promoted_examples = [
        ("pure-library", cfg!(feature = "candidate-library")),
        (
            "fixed-collections",
            cfg!(feature = "candidate-fixed-collections"),
        ),
        (
            "matrix-arithmetic",
            cfg!(feature = "candidate-fixed-collections"),
        ),
        (
            "nested-values",
            cfg!(feature = "candidate-nested-collections"),
        ),
        ("big-decimal", cfg!(feature = "candidate-big-decimal")),
        ("dictionary", cfg!(feature = "candidate-dictionaries")),
        ("typed-table", cfg!(feature = "candidate-tables")),
        ("fixed-tuples", cfg!(feature = "candidate-tuples")),
        ("ordered-set", cfg!(feature = "candidate-sets")),
        ("bounded-queues", cfg!(feature = "candidate-queues")),
    ];
    let added = promoted_examples
        .iter()
        .filter(|(_, enabled)| *enabled)
        .count();
    assert_eq!(checked.search_entries, 32 + added);
    assert_eq!(checked.query_links, 25 + added);
    assert!(checked.checked_links > 600);

    let home = fs::read_to_string(dist.join("index.html")).unwrap();
    assert!(home.contains("note Ask and greet"));
    assert!(home.contains("tok-comment"));
    assert!(home.contains("&quot;Welcome!&quot;"));
    assert!(home.contains("approved 0.3 language rules"));
    assert!(!home.contains("content.js"));
    assert!(!home.contains("highlighter.js"));

    let docs_state = fs::read_to_string(dist.join("docs/state/index.html")).unwrap();
    assert!(docs_state.contains("approved 0.3 language rules"));
    assert!(!docs_state.contains("node website/build.mjs"));

    let examples = fs::read_to_string(dist.join("examples/index.html")).unwrap();
    assert!(examples.contains("id=\"discount\""));
    assert!(examples.contains("/playground/?example=discount"));
    assert!(examples.contains("data-download-code data-filename=\"discount.vilok\""));
    let search = fs::read_to_string(dist.join("search-index.json")).unwrap();
    for (id, enabled) in promoted_examples {
        assert_eq!(
            EXAMPLES.iter().any(|example| example.id == id),
            enabled,
            "{id}: gallery registry"
        );
        assert_eq!(
            examples.contains(&format!("id=\"{id}\"")),
            enabled,
            "{id}: card"
        );
        assert_eq!(
            examples.contains(&format!("/playground/?example={id}")),
            enabled,
            "{id}: try link"
        );
        assert_eq!(
            examples.contains(&format!("data-filename=\"{id}.vilok\"")),
            enabled,
            "{id}: download"
        );
        assert_eq!(
            search.contains(&format!("/examples/#{id}\"")),
            enabled,
            "{id}: search entry"
        );
    }

    let playground_page = fs::read_to_string(dist.join("playground/index.html")).unwrap();
    assert!(playground_page.contains("/playground-app/index.html"));

    let dist_no_wasm = work.join("dist-no-wasm");
    let built_without_wasm = site::build_site(&root, &dist_no_wasm, None).unwrap();
    assert!(!built_without_wasm.has_wasm);
    assert!(
        !dist_no_wasm
            .join("playground-app/src/vilok_ui_bg.wasm")
            .exists()
    );
    let page_without_wasm = fs::read_to_string(dist_no_wasm.join("playground/index.html")).unwrap();
    assert!(page_without_wasm.contains("cargo run --bin vilok-web -- website-build"));
    assert!(!page_without_wasm.contains("node website/build.mjs"));

    cleanup(&work);
}

#[test]
fn site_verifier_rejects_broken_links_trackers_and_non_playground_wasm() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let work = temp_dir("verify");
    let wasm = work.join("ui-bundle");
    fs::create_dir_all(&wasm).unwrap();
    fs::write(wasm.join("vilok_ui_bg.wasm"), b"\0asm-test").unwrap();
    for file in ["vilok_ui.js", "ui-page.js", "ui-worker.js"] {
        fs::write(
            wasm.join(file),
            "// fixture; actual bindings are tested by browser build",
        )
        .unwrap();
    }

    let dist = work.join("dist-a");
    site::build_site(&root, &dist, Some(&wasm)).unwrap();
    let faq_path = dist.join("faq/index.html");
    let mut faq = fs::read_to_string(&faq_path).unwrap();
    faq = faq.replace("</main>", "<a href=\"/missing-page/\">bad</a></main>");
    fs::write(&faq_path, faq).unwrap();
    let error = verify::verify_site(&dist).unwrap_err();
    assert!(error.contains("Broken internal link"), "{error}");

    let dist_b = work.join("dist-b");
    site::build_site(&root, &dist_b, Some(&wasm)).unwrap();
    let faq_path = dist_b.join("faq/index.html");
    let faq = fs::read_to_string(&faq_path).unwrap();
    fs::write(
        &faq_path,
        faq.replace("</main>", "<!-- google-analytics --></main>"),
    )
    .unwrap();
    let error = verify::verify_site(&dist_b).unwrap_err();
    assert!(error.contains("Tracker pattern"), "{error}");

    let dist_c = work.join("dist-c");
    site::build_site(&root, &dist_c, Some(&wasm)).unwrap();
    let faq_path = dist_c.join("faq/index.html");
    let faq = fs::read_to_string(&faq_path).unwrap();
    fs::write(
        &faq_path,
        faq.replace("</main>", "<script src=\"/vilok.wasm\"></script></main>"),
    )
    .unwrap();
    let error = verify::verify_site(&dist_c).unwrap_err();
    assert!(error.contains("Unexpected WASM reference"), "{error}");

    cleanup(&work);
}

#[test]
fn playground_host_budgets_reject_oversized_batches_and_recover() {
    use vilok::budget::Budgets;

    let budgets = Budgets::default();
    assert_eq!(budgets.source_bytes, 1_048_576);
    assert_eq!(budgets.answer_bytes, 65_536);
    assert_eq!(budgets.total_input_bytes, 1_048_576);
    let source = "show \"ok\"";
    let too_large = " ".repeat(budgets.source_bytes + 1);
    let result = run(&too_large, "");
    assert!(!result.ok);
    assert!(result.output.is_empty());
    assert!(result.message.contains("larger than 1 MiB"));
    assert!(result.message.contains("No steps ran"));

    let batch = "a".repeat(budgets.total_input_bytes + 1);
    let result = run(source, &batch);
    assert!(!result.ok);
    assert!(result.output.is_empty());
    assert!(
        result
            .message
            .contains("Answers are larger than 1 MiB in total")
    );

    let too_long = format!("{}\n", "a".repeat(budgets.answer_bytes + 1));
    let result = run("ask for text as name\nshow \"after\"", &too_long);
    assert!(!result.ok);
    assert_eq!(result.output, b"name: ");
    assert!(result.message.contains("This answer is longer than 64 KiB"));

    let exact = format!("{}\r\n", "\u{e9}".repeat(budgets.answer_bytes / 2));
    let result = run("ask for text as name\nshow \"ok\"", &exact);
    assert!(result.ok, "{}", result.message);
    assert!(String::from_utf8(result.output).unwrap().ends_with("ok\n"));

    let result = run(source, "");
    assert!(result.ok);
    assert_eq!(result.output, b"ok\n");
}

#[test]
fn try_blocks_are_highlighted_and_indented() {
    let opener = tokenize_line("try");
    assert_eq!(opener.len(), 1);
    assert_eq!(opener[0].kind, "block");

    let closing = tokenize_line("end try");
    assert_eq!(closing.len(), 1);
    assert_eq!(closing[0].kind, "block");
    assert_eq!(closing[0].text, "end try");

    assert!(content::should_indent_after("try"));
    assert!(content::should_indent_after("    try"));
    assert!(!content::should_indent_after("set tries to 1"));
}

#[test]
fn text_operations_are_highlighted() {
    let check = tokenize_line("if lowercase of photo ends with \".jpg\"");
    assert!(
        check
            .iter()
            .any(|t| t.kind == "kw" && t.text == "lowercase")
    );
    assert!(check.iter().any(|t| t.kind == "op" && t.text == "ends"));
    assert!(check.iter().any(|t| t.kind == "op" && t.text == "with"));
    let contains = tokenize_line("if name contains \"a\" or name starts with \"B\"");
    assert!(
        contains
            .iter()
            .any(|t| t.kind == "op" && t.text == "contains")
    );
    assert!(
        contains
            .iter()
            .any(|t| t.kind == "op" && t.text == "starts")
    );
    let shout = tokenize_line("show uppercase of name");
    assert!(
        shout
            .iter()
            .any(|t| t.kind == "kw" && t.text == "uppercase")
    );
}

#[test]
fn second_text_slice_is_highlighted() {
    let split = tokenize_line("set words to split story at spaces");
    assert!(split.iter().any(|t| t.kind == "kw" && t.text == "split"));
    assert!(split.iter().any(|t| t.kind == "op" && t.text == "spaces"));
    let joined = tokenize_line("show words joined by \", \"");
    assert!(joined.iter().any(|t| t.kind == "op" && t.text == "joined"));
    let replace = tokenize_line("replace every \"a\" with \"b\" in story");
    assert!(
        replace
            .iter()
            .any(|t| t.kind == "cmd" && t.text == "replace")
    );
    assert!(replace.iter().any(|t| t.kind == "op" && t.text == "every"));
    let letters = tokenize_line("show letters 2 through 4 of trimmed name");
    assert!(
        letters
            .iter()
            .any(|t| t.kind == "kw" && t.text == "letters")
    );
    assert!(
        letters
            .iter()
            .any(|t| t.kind == "op" && t.text == "through")
    );
    assert!(
        letters
            .iter()
            .any(|t| t.kind == "kw" && t.text == "trimmed")
    );
}

#[test]
fn lesson_navigation_bounds_and_explicit_completion() {
    use std::collections::BTreeSet;

    let mut done = BTreeSet::new();
    let first = lesson_nav(1, &done).expect("lesson 1 exists");
    assert_eq!(first.position, 1);
    assert_eq!(first.total, LESSONS.len());
    assert_eq!(first.prev_id, None);
    assert_eq!(first.next_id, Some(2));
    assert!(!first.is_done);
    assert_eq!(first.completed, 0);

    let last_id = LESSONS.last().unwrap().id;
    let last = lesson_nav(last_id, &done).expect("last lesson exists");
    assert_eq!(last.position, LESSONS.len());
    assert_eq!(last.prev_id, Some(last_id - 1));
    assert_eq!(last.next_id, None);
    assert!(!last.is_done);

    assert_eq!(lesson_nav(999, &done), None);

    // Invalid IDs cannot inflate completed count or enter progress.
    done.insert(999);
    assert_eq!(count_completed(&done), 0);
    assert!(!toggle_lesson(&mut done, 999));

    // Only explicit toggling marks/unmarks a lesson complete.
    assert!(toggle_lesson(&mut done, 1));
    assert!(done.contains(&1));
    assert_eq!(count_completed(&done), 1);
    let nav_after_toggle = lesson_nav(2, &done).unwrap();
    assert!(!nav_after_toggle.is_done);
    assert_eq!(nav_after_toggle.completed, 1);
    assert!(!toggle_lesson(&mut done, 1));
    assert_eq!(count_completed(&done), 0);

    toggle_lesson(&mut done, 1);
    toggle_lesson(&mut done, 3);
    assert_eq!(resume_lesson_id(&done, None), 2);
    assert_eq!(resume_lesson_id(&done, Some(5)), 5);
    assert_eq!(resume_lesson_id(&done, Some(999)), 2);

    clear_progress(&mut done);
    assert_eq!(count_completed(&done), 0);
    assert_eq!(resume_lesson_id(&done, None), 1);
}

#[test]
fn playground_program_selection_reload_and_free_editor_switching() {
    let lesson_three = ProgramSelection::Lesson(&LESSONS[2]);
    let encoded = lesson_three.encode();
    assert_eq!(encoded, "lesson:3");
    assert_eq!(ProgramSelection::decode(&encoded), Some(lesson_three));
    assert_eq!(lesson_three.file_stem(), "lesson-3");

    let free = ProgramSelection::Free;
    assert_eq!(free.encode(), "free");
    assert_eq!(ProgramSelection::decode("free"), Some(free));
    assert_eq!(free.code(), "");
    assert_eq!(free.default_input(), "");
    assert_eq!(free.file_stem(), "free-editor");

    assert_eq!(ProgramSelection::decode("lesson:999"), None);
    assert_eq!(ProgramSelection::decode("example:missing"), None);
    assert_eq!(ProgramSelection::decode("corrupt"), None);

    // Query link wins over stored session state and restores clean starter.
    let from_query = plan_startup(
        None,
        Some("4"),
        Some("free"),
        true,
        Some("show \"free draft\""),
    );
    assert_eq!(from_query.selection, ProgramSelection::Lesson(&LESSONS[3]));
    assert!(!from_query.dirty);
    assert!(!from_query.from_saved_draft);
    assert_eq!(from_query.code, LESSONS[3].code);
    assert_eq!(from_query.input, LESSONS[3].default_input);

    // Reloading a lesson restores edited draft and keeps starter default input.
    let reload_edited_lesson = plan_startup(
        None,
        None,
        Some("lesson:5"),
        true,
        Some("show \"custom greeting\""),
    );
    assert_eq!(
        reload_edited_lesson.selection,
        ProgramSelection::Lesson(&LESSONS[4])
    );
    assert!(reload_edited_lesson.dirty);
    assert!(reload_edited_lesson.from_saved_draft);
    assert_eq!(reload_edited_lesson.code, "show \"custom greeting\"");
    assert_eq!(reload_edited_lesson.input, LESSONS[4].default_input);

    // Reloading an unedited lesson does not mark dirty.
    let reload_clean_lesson =
        plan_startup(None, None, Some("lesson:5"), true, Some(LESSONS[4].code));
    assert_eq!(
        reload_clean_lesson.selection,
        ProgramSelection::Lesson(&LESSONS[4])
    );
    assert!(!reload_clean_lesson.dirty);
    assert!(!reload_clean_lesson.from_saved_draft);

    // Reloading free editor keeps blank or edited code cleanly.
    let reload_blank_free = plan_startup(None, None, Some("free"), true, Some(""));
    assert_eq!(reload_blank_free.selection, ProgramSelection::Free);
    assert_eq!(reload_blank_free.code, "");
    assert_eq!(reload_blank_free.input, "");
    assert!(!reload_blank_free.dirty);

    let reload_edited_free = plan_startup(None, None, Some("free"), true, Some("show 42"));
    assert_eq!(reload_edited_free.selection, ProgramSelection::Free);
    assert_eq!(reload_edited_free.code, "show 42");
    assert!(reload_edited_free.dirty);
    assert!(reload_edited_free.from_saved_draft);

    // Disabling autosave ignores saved draft while keeping mode selection.
    let reload_no_autosave = plan_startup(
        None,
        None,
        Some("lesson:2"),
        false,
        Some("show \"ignored\""),
    );
    assert_eq!(
        reload_no_autosave.selection,
        ProgramSelection::Lesson(&LESSONS[1])
    );
    assert_eq!(reload_no_autosave.code, LESSONS[1].code);
    assert!(!reload_no_autosave.dirty);
}

#[test]
fn contribute_page_guides_first_contribution_with_static_links_and_boundaries() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let work = temp_dir("contribute");
    let dist = work.join("dist");
    site::build_site(&root, &dist, None).unwrap();
    let html = fs::read_to_string(dist.join("contribute/index.html")).unwrap();

    // Accessible step navigation and matching landmark sections.
    assert!(html.contains("<nav class=\"card-actions\" aria-label=\"First contribution steps\">"));
    assert!(html.contains(
        "<nav class=\"card-actions\" aria-label=\"Difficulty labels and project board\">"
    ));
    assert!(html.contains("<h2 id=\"ai-workflow-heading\">4. AI-assisted workflow</h2>"));
    assert!(html.contains("<h3>Copyable AI prompt</h3>"));
    assert!(html.contains("<h3>Using AI on contributions</h3>"));
    for id in [
        "choose-track",
        "assignment-review",
        "boundaries",
        "ai-workflow",
    ] {
        assert!(
            html.contains(&format!("href=\"#{id}\"")),
            "missing jump link #{id}"
        );
        assert!(
            html.contains(&format!("id=\"{id}\"")),
            "missing section #{id}"
        );
    }

    // Anchored sections clear the sticky header when jumped to via fragment links.
    let css = fs::read_to_string(dist.join("assets/styles.css")).unwrap();
    assert!(css.contains("scroll-margin-block-start: 76px"));

    // Track cards and existing GitHub issue list links (static, no API calls).
    for expected in [
        "Docs &amp; guides",
        "Examples",
        "Website &amp; Rust UI",
        "https://github.com/sazid63/ViLok/issues?q=is%3Aissue%20is%3Aopen%20label%3Adocumentation",
        "https://github.com/sazid63/ViLok/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22",
        "https://github.com/sazid63/ViLok/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22help%20wanted%22",
        "https://github.com/sazid63/ViLok/issues?q=is%3Aissue%20is%3Aopen%20label%3Aaccessibility",
        "https://github.com/sazid63/ViLok/labels/level%201",
        "https://github.com/sazid63/ViLok/labels/level%202",
        "https://github.com/sazid63/ViLok/labels/level%203",
        "https://github.com/sazid63/ViLok/blob/main/CONTRIBUTING.md",
        "https://github.com/users/sazid63/projects/2/views/1",
        "href=\"/docs/guide/\"",
        "href=\"/docs/state/\"",
        "href=\"/docs/decisions/\"",
        "href=\"/examples/\"",
        "href=\"/playground/\"",
    ] {
        assert!(
            html.contains(expected),
            "missing expected content: {expected}"
        );
    }

    // Assignment/review flow, boundaries, AI prompt preserved, and forbidden patterns absent.
    assert!(html.contains("no point guarantees"));
    assert!(html.contains("role=\"note\""));
    assert!(html.contains("No tracked JavaScript/TypeScript"));
    assert!(html.contains("Copyable AI prompt"));
    assert!(html.contains("cargo test --locked"));
    assert!(!html.contains("api.github.com"));
    assert!(!html.contains("vilok.wasm"));

    let _ = fs::remove_dir_all(&work);
}

fn utf16_slice(text: &str, start: u32, end: u32) -> String {
    let units = text
        .encode_utf16()
        .skip(start as usize)
        .take((end - start) as usize)
        .collect::<Vec<_>>();
    String::from_utf16(&units).unwrap()
}

fn match_ranges(text: &str, query: &str) -> Vec<(u32, u32, usize)> {
    find::matches(text, query)
        .into_iter()
        .map(|m| (m.start, m.end, m.line))
        .collect()
}

#[test]
fn find_matches_empty_and_single_match_cases() {
    assert!(find::matches("", "a").is_empty());
    assert!(find::matches("", "").is_empty());
    assert!(find::matches("some text", "").is_empty());
    assert!(find::matches("some text", "missing").is_empty());
    for (text, query, expected) in [
        ("", "a", vec![]),
        ("some text", "", vec![]),
        ("some text", "missing", vec![]),
        ("only one", "one", vec![(5, 8, 1)]),
        ("one", "one", vec![(0, 3, 1)]),
        ("abc", "abcd", vec![]),
    ] {
        assert_eq!(match_ranges(text, query), expected, "{text:?} / {query:?}");
    }
    let single = find::matches("only one", "one");
    for direction in [Direction::Next, Direction::Previous] {
        let selection = find::navigate(&single, None, direction).unwrap();
        assert_eq!(
            (
                selection.index,
                selection.total,
                selection.start,
                selection.end
            ),
            (0, 1, 5, 8)
        );
        assert_eq!(selection.label(), "1 of 1 · Line 1");
        let active = find::navigate(&single, Some(5), direction).unwrap();
        assert_eq!((active.index, active.start, active.end), (0, 5, 8));
    }
    assert!(find::navigate(&[], None, Direction::Next).is_none());
    assert!(find::navigate(&[], Some(0), Direction::Previous).is_none());
}

#[test]
fn find_matches_multiple_overlapping_and_case_insensitive() {
    for (text, query, expected) in [
        (
            "apple banana apple orange apple",
            "apple",
            vec![(0, 5, 1), (13, 18, 1), (26, 31, 1)],
        ),
        (
            "Apple apple APPLE",
            "aPpLe",
            vec![(0, 5, 1), (6, 11, 1), (12, 17, 1)],
        ),
        ("banana", "ana", vec![(1, 4, 1), (3, 6, 1)]),
        ("aaaa", "aa", vec![(0, 2, 1), (1, 3, 1), (2, 4, 1)]),
        (
            "aaaaa",
            "aa",
            vec![(0, 2, 1), (1, 3, 1), (2, 4, 1), (3, 5, 1)],
        ),
    ] {
        assert_eq!(match_ranges(text, query), expected, "{text:?} / {query:?}");
        let matches = find::matches(text, query);
        for found in &matches {
            assert_eq!(
                utf16_slice(text, found.start, found.end).to_lowercase(),
                query.to_lowercase()
            );
        }
    }
    let repeated = find::matches("apple apple", "apple");
    assert_eq!(repeated, find::matches("apple apple", "apple"));
}

#[test]
fn find_navigation_wraps_both_directions_and_handles_stale_state() {
    let matches = find::matches("apple banana apple orange apple", "apple");
    let mut current = None;
    let mut labels = Vec::new();
    for direction in [
        Direction::Next,
        Direction::Next,
        Direction::Next,
        Direction::Next,
        Direction::Previous,
        Direction::Previous,
        Direction::Previous,
        Direction::Previous,
    ] {
        let selection = find::navigate(&matches, current, direction).unwrap();
        current = Some(selection.start);
        labels.push(selection.label());
    }
    assert_eq!(
        labels,
        [
            "1 of 3 · Line 1",
            "2 of 3 · Line 1",
            "3 of 3 · Line 1",
            "1 of 3 · Line 1",
            "3 of 3 · Line 1",
            "2 of 3 · Line 1",
            "1 of 3 · Line 1",
            "3 of 3 · Line 1",
        ]
    );

    // Previous before any active match selects the last; next selects the first.
    assert_eq!(
        find::navigate(&matches, None, Direction::Previous)
            .unwrap()
            .start,
        26
    );
    assert_eq!(
        find::navigate(&matches, None, Direction::Next)
            .unwrap()
            .start,
        0
    );

    // Alternating next and previous stays on a single match.
    let first = find::navigate(&matches, None, Direction::Next).unwrap();
    let second = find::navigate(&matches, Some(first.start), Direction::Next).unwrap();
    let back = find::navigate(&matches, Some(second.start), Direction::Previous).unwrap();
    assert_eq!((back.start, back.label()), (0, "1 of 3 · Line 1".into()));

    // A stale offset that no longer identifies a match behaves as no active match.
    assert_eq!(
        find::navigate(&matches, Some(999), Direction::Next)
            .unwrap()
            .start,
        0
    );
    assert_eq!(
        find::navigate(&matches, Some(999), Direction::Previous)
            .unwrap()
            .start,
        26
    );

    // Overlapping matches navigate in order and wrap.
    let overlap = find::matches("banana", "ana");
    let first = find::navigate(&overlap, None, Direction::Next).unwrap();
    let second = find::navigate(&overlap, Some(first.start), Direction::Next).unwrap();
    let wrapped = find::navigate(&overlap, Some(second.start), Direction::Next).unwrap();
    assert_eq!((first.index, first.start, first.end), (0, 1, 4));
    assert_eq!((second.index, second.start, second.end), (1, 3, 6));
    assert_eq!((wrapped.index, wrapped.start, wrapped.end), (0, 1, 4));
}

#[test]
fn find_matches_preserve_unicode_utf16_offsets() {
    for (text, query, expected, slices) in [
        (
            "नमस्ते दुनिया नमस्ते",
            "नमस्ते",
            vec![(0, 6, 1), (14, 20, 1)],
            vec!["नमस्ते", "नमस्ते"],
        ),
        (
            "😀 apple 🚀 apple",
            "apple",
            vec![(3, 8, 1), (12, 17, 1)],
            vec!["apple", "apple"],
        ),
        ("a😀a", "a😀a", vec![(0, 4, 1)], vec!["a😀a"]),
        (
            "日本語 日本",
            "日本",
            vec![(0, 2, 1), (4, 6, 1)],
            vec!["日本", "日本"],
        ),
        (
            "first\napple\nlast apple",
            "apple",
            vec![(6, 11, 2), (17, 22, 3)],
            vec!["apple", "apple"],
        ),
        ("xa\nby", "a\nb", vec![(1, 4, 1)], vec!["a\nb"]),
        ("\u{0130}", "i\u{0307}", vec![(0, 1, 1)], vec!["\u{0130}"]),
        ("\u{0130}", "i", vec![], vec![]),
        ("\u{1E9E}", "ß", vec![(0, 1, 1)], vec!["\u{1E9E}"]),
    ] {
        let found = find::matches(text, query);
        assert_eq!(
            found
                .iter()
                .map(|m| (m.start, m.end, m.line))
                .collect::<Vec<_>>(),
            expected,
            "{text:?} / {query:?}"
        );
        for (found, expected_text) in found.iter().zip(slices) {
            assert_eq!(utf16_slice(text, found.start, found.end), expected_text);
            assert!(found.start < found.end);
        }
    }
    let emoji = find::matches("😀 apple 🚀 apple", "apple");
    let second = find::navigate(&emoji, Some(emoji[0].start), Direction::Next).unwrap();
    assert_eq!(
        utf16_slice("😀 apple 🚀 apple", second.start, second.end),
        "apple"
    );
    assert_eq!(second.start, 12);
    assert_eq!(second.label(), "2 of 2 · Line 1");
}

#[test]
fn find_matches_treat_regex_characters_literally_and_handle_edits() {
    let text = "a.b*c+d?[e](f){g}$h";
    for query in [".", "*", "+", "?", "[", "]", "(", ")", "{", "}", "$"] {
        let found = find::matches(text, query);
        assert_eq!(found.len(), 1, "{query:?}");
        let only = found[0];
        assert_eq!(utf16_slice(text, only.start, only.end), query);
    }
    assert_eq!(
        find::matches(text, "a.b*")
            .into_iter()
            .map(|m| utf16_slice(text, m.start, m.end))
            .collect::<Vec<_>>(),
        ["a.b*"]
    );
    assert!(find::matches(text, ".*").is_empty());

    // Query changes use a fresh match set; stale active state is ignored.
    let apples = find::matches("apple banana apple", "apple");
    let active = find::navigate(&apples, None, Direction::Next).unwrap();
    let bananas = find::matches("apple banana apple", "banana");
    let changed = find::navigate(&bananas, Some(active.start), Direction::Next).unwrap();
    assert_eq!((changed.start, changed.end), (6, 12));
    assert_eq!(changed.label(), "1 of 1 · Line 1");

    // Editing away the matched text yields no matches and no invalid selection.
    let edited_text = "hello";
    let edited = find::matches(edited_text, "apple");
    assert!(edited.is_empty());
    assert!(find::navigate(&edited, Some(active.start), Direction::Next).is_none());

    // Editing text invalidates offsets: the same old offset no longer matches.
    let edited = find::matches("new apple", "apple");
    let found = find::navigate(&edited, Some(999), Direction::Next).unwrap();
    assert_eq!(utf16_slice("new apple", found.start, found.end), "apple");
    assert_eq!(found.start, 4);
}

#[test]
fn find_navigation_distinguishes_valid_and_stale_offsets_without_panicking() {
    let matches: Vec<Match> = find::matches("aaaa", "aa");
    assert_eq!(matches.len(), 3);
    for (current, direction, index, start) in [
        (Some(0), Direction::Next, 1, 1),
        (Some(0), Direction::Previous, 2, 2),
        (Some(1), Direction::Next, 2, 2),
        (Some(1), Direction::Previous, 0, 0),
        (Some(2), Direction::Next, 0, 0),
        (Some(2), Direction::Previous, 1, 1),
    ] {
        let selection = find::navigate(&matches, current, direction).unwrap();
        assert_eq!(
            (
                selection.index,
                selection.total,
                selection.start,
                selection.end
            ),
            (index, 3, start, start + 2)
        );
        assert_eq!(selection.label(), format!("{} of 3 · Line 1", index + 1));
    }
    for direction in [Direction::Next, Direction::Previous] {
        let (index, start, end) = match direction {
            Direction::Next => (0, 0, 2),
            Direction::Previous => (2, 2, 4),
        };
        for stale in [None, Some(3), Some(999), Some(u32::MAX)] {
            let selection = find::navigate(&matches, stale, direction).unwrap();
            assert_eq!(
                (
                    selection.index,
                    selection.total,
                    selection.start,
                    selection.end
                ),
                (index, 3, start, end)
            );
            assert_eq!(selection.label(), format!("{} of 3 · Line 1", index + 1));
        }
    }
}

#[test]
fn playground_output_wrap_control_and_long_line_styles() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let html = fs::read_to_string(root.join("playground/index.html")).unwrap();
    let css = fs::read_to_string(root.join("playground/src/styles.css")).unwrap();
    let ui = fs::read_to_string(root.join("web-ui/src/playground.rs")).unwrap();

    // Explicit accessible toggle wired to #terminal without replacing Copy/Clear.
    assert!(html.contains("id=\"wrapOutputBtn\""));
    assert!(html.contains("aria-pressed=\"true\""));
    assert!(html.contains("aria-controls=\"terminal\""));
    assert!(html.contains("id=\"copyOutputBtn\""));
    assert!(html.contains("id=\"clearOutputBtn\""));

    // Terminal stays horizontally contained on desktop and narrow/mobile widths.
    let term_block = css
        .split(".terminal {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    assert!(term_block.contains("min-width: 0;"));
    assert!(term_block.contains("overflow-x: auto;"));
    assert!(term_block.contains("overflow-y: auto;"));

    let line_block = css
        .split(".term-line {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    assert!(line_block.contains("white-space: pre-wrap;"));
    assert!(line_block.contains("overflow-wrap: anywhere;"));

    let nowrap_block = css
        .split(".terminal.no-wrap .term-line {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    assert!(nowrap_block.contains("white-space: pre;"));
    assert!(nowrap_block.contains("word-break: normal;"));
    assert!(nowrap_block.contains("overflow-wrap: normal;"));
    assert!(nowrap_block.contains("width: max-content;"));

    // Handler only toggles CSS class & button state; copy history remains exact.
    assert!(ui.contains("event_id(\"wrapOutputBtn\", \"click\""));
    assert!(ui.contains("toggle(&terminal, \"no-wrap\", !wrap)"));
    assert!(ui.contains("s.borrow().history.join(\"\\n\")"));

    // Exact long unbroken ASCII and Unicode output is preserved in plain text.
    let long_ascii = "a".repeat(240);
    let long_unicode = "मुंबई-प्रवास-😀".repeat(20);
    let res = run(
        &format!("show \"{long_ascii}\"\nshow \"{long_unicode}\""),
        "",
    );
    assert!(res.ok, "{}", res.message);
    let text = String::from_utf8(res.output).unwrap();
    assert_eq!(text, format!("{long_ascii}\n{long_unicode}\n"));
}

#[test]
fn playground_shortcuts_panel_exposes_existing_shortcuts_and_dismissal() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let html = fs::read_to_string(root.join("playground/index.html")).unwrap();
    let css = fs::read_to_string(root.join("playground/src/styles.css")).unwrap();
    let ui = fs::read_to_string(root.join("web-ui/src/playground.rs")).unwrap();

    // Accessible trigger and collapsible region matching existing settings pattern.
    assert!(html.contains("id=\"shortcutsBtn\""));
    assert!(html.contains("aria-expanded=\"false\""));
    assert!(html.contains("aria-controls=\"shortcutsPanel\""));
    assert!(html.contains("id=\"shortcutsPanel\""));
    assert!(html.contains("id=\"shortcutsCloseBtn\""));
    assert!(html.contains("role=\"region\""));
    assert!(html.contains("aria-labelledby=\"shortcutsTitle\""));

    // Only existing shortcuts are documented (no invented global shortcuts).
    for expected in [
        "Check program",
        "<kbd>F8</kbd>",
        "Check and run program",
        "<kbd id=\"runShortcutKey\">Ctrl+Enter</kbd>",
        "Stop running program",
        "<kbd>Esc</kbd>",
        "Find next match (Find bar)",
        "Indent line (editor)",
        "<kbd>Tab</kbd>",
        "Outdent line (editor)",
        "<kbd>Shift+Tab</kbd>",
        "Auto-indent new line (editor)",
    ] {
        assert!(
            html.contains(expected),
            "missing shortcut entry: {expected}"
        );
    }
    assert!(!html.contains("Ctrl+F"));
    assert!(!html.contains("Cmd+F"));

    // Hidden attribute wins over flex display, and layout adapts cleanly to narrow screens.
    assert!(css.contains(".shortcuts-panel[hidden]"));
    assert!(css.contains("display: none;"));
    assert!(css.contains("repeat(auto-fit, minmax(220px, 1fr))"));

    // Platform label and Escape dismissal preserving active-run Stop precedence.
    assert!(ui.contains("fn is_mac_platform()"));
    assert!(ui.contains("\"Cmd+Enter\""));
    assert!(ui.contains("\"Ctrl+Enter\""));
    assert!(ui.contains("set_shortcuts_open(false, true)"));
}

#[test]
fn playground_phone_toolbar_has_large_targets_and_keeps_every_action() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let html = fs::read_to_string(root.join("playground/index.html")).unwrap();
    let css = fs::read_to_string(root.join("playground/src/styles.css"))
        .unwrap()
        .replace("\r\n", "\n");

    // One rule set covers phones in portrait and on their side.
    let phone = css
        .split("@media (max-width: 480px), (max-width: 960px) and (max-height: 480px) {")
        .nth(1)
        .expect("phone layout rules")
        .split("\n}")
        .next()
        .unwrap();
    let rule = |selector: &str| {
        phone
            .split(&format!("\n  {selector} {{"))
            .nth(1)
            .unwrap_or_else(|| panic!("missing phone rule: {selector}"))
            .split('}')
            .next()
            .unwrap()
    };
    assert!(rule(".btn").contains("min-width: 44px;"));
    assert!(rule(".btn").contains("min-height: 44px;"));
    assert!(rule(".select").contains("min-height: 44px;"));
    assert!(rule(".find-bar input").contains("min-height: 44px;"));

    // The editor keeps usable space when the screen is short or zoomed.
    assert!(rule(".workspace").contains("min-height: 280px;"));

    // No toolbar action is hidden to make room.
    assert!(!phone.contains("display: none"));
    for id in [
        "exampleSelect",
        "checkBtn",
        "runBtn",
        "stopBtn",
        "retryBtn",
        "themeBtn",
        "shortcutsBtn",
        "settingsBtn",
    ] {
        assert!(html.contains(&format!("id=\"{id}\"")), "missing {id}");
    }
}

#[test]
fn docs_navigation_remains_reachable_without_overflow() {
    let css = std::fs::read_to_string("website/src/styles.css").unwrap();
    assert!(css.contains("overflow-wrap: anywhere;"));
    assert!(css.contains("max-height: calc(100vh - 96px);"));
    assert!(css.contains("overflow-y: auto;"));
    assert!(
        !css.contains(".docs-toc {\n    display: none;")
            && !css.contains(".docs-toc {\r\n    display: none;"),
        ".docs-toc must remain reachable on mobile and at 200% zoom"
    );
}

#[test]
fn playground_check_and_run_keep_focus_and_announce_results() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let html = fs::read_to_string(root.join("playground/index.html")).unwrap();
    let css = fs::read_to_string(root.join("playground/src/styles.css")).unwrap();
    let ui = fs::read_to_string(root.join("web-ui/src/playground.rs")).unwrap();

    // The terminal log is the single live region for status and results; the
    // engine status badge stays visual only to avoid duplicate announcements.
    assert!(html.contains("id=\"terminal\" class=\"terminal\" role=\"log\" aria-live=\"polite\""));
    let status_tag = html
        .split("id=\"engineStatus\"")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(!status_tag.contains("aria-live"));

    // Check and Run stay focusable with aria-disabled while running and are
    // still styled as unavailable.
    assert!(ui.contains("btn.set_disabled(!ready && !running);"));
    assert!(ui.contains("attr(&btn, \"aria-disabled\""));
    assert!(css.contains(".btn[aria-disabled=\"true\"]"));
}

#[test]
fn playground_syntax_reference_tab_and_approved_content() {
    let html = std::fs::read_to_string("playground/index.html").unwrap();
    assert!(html.contains("id=\"tabSyntax\""));
    assert!(html.contains("id=\"panelSyntax\""));
    let rs = std::fs::read_to_string("web-ui/src/playground.rs").unwrap();
    assert!(rs.contains("fn render_syntax_reference()"));
    assert!(rs.contains("SYNTAX_REFERENCE"));
    assert!(rs.contains("\"Approved\""));
    assert!(rs.contains("\"Candidate\""));
    assert!(rs.contains("syntaxSearchInput"));
}

#[test]
fn playground_syntax_reference_approved_snippets_check() {
    let rs = std::fs::read_to_string("web-ui/src/playground.rs").unwrap();
    let start = rs
        .find("const SYNTAX_REFERENCE:")
        .expect("SYNTAX_REFERENCE table");
    let end = rs[start..]
        .find("];")
        .expect("SYNTAX_REFERENCE closing bracket")
        + start;
    let table = &rs[start..end];

    let mut checked = 0usize;
    for entry in table.split("SyntaxEntry {").skip(1) {
        if !entry.contains("status: \"Approved\"") {
            continue;
        }
        let s_start = entry.find("snippet: \"").expect("snippet field") + "snippet: \"".len();
        let rest = &entry[s_start..];
        let mut raw = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => raw.push('\n'),
                    Some('"') => raw.push('"'),
                    Some('\\') => raw.push('\\'),
                    Some(other) => {
                        raw.push('\\');
                        raw.push(other);
                    }
                    None => break,
                }
            } else if ch == '"' {
                break;
            } else {
                raw.push(ch);
            }
        }
        assert!(
            engine::check(&raw).is_ok(),
            "Approved syntax snippet failed engine::check:\n{raw}"
        );
        checked += 1;
    }
    assert!(
        checked >= 5,
        "expected at least 5 Approved snippets, got {checked}"
    );
}

#[test]
fn examples_gallery_filter_ux_markup_and_handlers() {
    let site_rs = std::fs::read_to_string("src/web/site.rs").unwrap();
    assert!(site_rs.contains("id=\"exampleMatchCount\""));
    assert!(site_rs.contains("id=\"clearGalleryFilters\""));
    assert!(site_rs.contains("id=\"exampleNoMatches\""));
    assert!(site_rs.contains("id=\"resetGalleryFiltersEmpty\""));
    let wasm_rs = std::fs::read_to_string("web-ui/src/site.rs").unwrap();
    assert!(wasm_rs.contains("fn reset_gallery_filters()"));
    assert!(wasm_rs.contains("Showing {visible} of {total}"));
    assert!(wasm_rs.contains("inp.focus()"));
}
