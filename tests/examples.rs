use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name)
}

fn run(name: &str, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .arg("run")
        .arg(script(name))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn check(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vilok"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap_or_else(|error| panic!("failed to run vilok check for {}: {error}", path.display()))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn workshop_attendees_example_prints_unique_attendees() {
    let output = run("workshop-attendees.vilok", b"");
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "set of text [\"Asha\", \"Ravi\", \"Meera\"]\n3\nyes\nset of text [\"Asha\", \"Ravi\", \"Meera\"]\n"
    );
}

fn last_line(output: &str) -> Option<&str> {
    output.lines().last().map(str::trim)
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed: {}",
        text(&output.stderr)
    );
}

fn discover_examples(examples_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(examples_dir)
        .map_err(|error| format!("failed to read {}: {error}", examples_dir.display()))?;

    let mut paths = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "failed to read an entry in {}: {error}",
                examples_dir.display()
            )
        })?;

        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| format!("failed to inspect {}: {error}", path.display()))?;

        if file_type.is_file() && path.extension() == Some(std::ffi::OsStr::new("vilok")) {
            paths.push(path);
        }
    }

    paths.sort();

    if paths.is_empty() {
        return Err(format!(
            "no .vilok example files found in {}",
            examples_dir.display()
        ));
    }

    Ok(paths)
}

#[test]
fn measurement_conversion_example_runs() {
    let output = run("measurement-conversion.vilok", b"");
    assert_success(&output);
    assert_eq!(text(&output.stdout), "Converted length: 250\nUnit: cm\n");
}

#[test]
fn stock_count_example_runs() {
    let output = run("stock-count.vilok", b"");
    assert_success(&output);
    assert_eq!(
        text(&output.stdout),
        "Notebook stock: 12\nItems in insertion order:\nnotebook\npencil\nruler\nEraser is not in stock.\n"
    );
}

#[test]
fn classroom_seating_matrix_updates_a_seat_and_catches_an_invalid_row() {
    let output = run("classroom-seating-matrix.vilok", b"");
    assert_success(&output);
    assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout).lines().collect::<Vec<_>>(),
        [
            "Classroom seating chart (fictional learner numbers)",
            "Rows: 2",
            "Columns: 3",
            "Seat 1, 2: 102",
            "Updated seat 1, 2: 120",
            "Seat 3, 1 is outside the classroom."
        ]
    );
}

#[test]
fn candidate_score_report_combines_core_syntax_without_modifying_the_input() {
    let output = run("candidate-score-report.vilok", b"");
    assert_success(&output);
    assert_eq!(
        text(&output.stdout).lines().collect::<Vec<_>>(),
        [
            "Passing scores",
            "Count: 2",
            "Total: 17",
            "Median: 8.5",
            "Original: 4, 6, 9"
        ]
    );
}

#[test]
fn approved_core_grammar_runs_all_eight_decisions_and_compatibility_alias() {
    let output = run("approved-core-syntax.vilok", b"");
    assert_success(&output);
    assert_eq!(
        text(&output.stdout).lines().collect::<Vec<_>>(),
        [
            "ok",
            "2.5",
            "30",
            "6",
            "9",
            "5",
            "4, 6, 9",
            "Done",
            "6, 9",
            "1",
            "2",
            "3",
            "5",
            "3",
            "1",
            "Runs once",
            "3",
            "1",
            "1",
            "3"
        ]
    );
}

#[test]
fn every_example_checks_without_prompting() {
    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let paths = discover_examples(&examples_dir).unwrap_or_else(|error| panic!("{error}"));

    println!("Discovered {} .vilok examples.", paths.len());

    for path in paths {
        let output = check(&path);

        assert!(
            output.status.success(),
            "{}: check failed: {}",
            path.display(),
            text(&output.stderr)
        );

        let stdout = text(&output.stdout);
        assert!(
            stdout.contains("Check passed."),
            "{}: {stdout}",
            path.display()
        );
        assert!(
            !stdout.contains(": "),
            "{} prompted: {stdout}",
            path.display()
        );
    }
}

#[test]
fn empty_examples_directory_returns_clear_error() {
    let temp_dir =
        std::env::temp_dir().join(format!("vilok-empty-examples-{}", std::process::id()));

    std::fs::create_dir_all(&temp_dir).unwrap();

    let result = discover_examples(&temp_dir);

    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .contains("no .vilok example files found")
    );

    std::fs::remove_dir_all(&temp_dir).unwrap();
}

#[test]
fn directories_with_vilok_extension_are_ignored() {
    let temp_dir =
        std::env::temp_dir().join(format!("vilok-non-regular-examples-{}", std::process::id()));

    std::fs::create_dir_all(&temp_dir).unwrap();

    let fake_example = temp_dir.join("fake.vilok");
    std::fs::create_dir(&fake_example).unwrap();

    let real_example = temp_dir.join("real.vilok");
    std::fs::write(&real_example, "").unwrap();

    let result = discover_examples(&temp_dir).unwrap();

    assert_eq!(result, vec![real_example]);

    std::fs::remove_dir_all(&temp_dir).unwrap();
}

#[test]
fn original_examples_run() {
    let price = run("price.vilok", b"");
    assert_success(&price);
    assert_eq!(last_line(&text(&price.stdout)), Some("25"));

    let quiz = run("quiz.vilok", b"15\n");
    assert_success(&quiz);
    assert!(text(&quiz.stdout).contains("Correct!"));

    let shopping = run("shopping.vilok", b"Ada\n2\n10\n5\n");
    assert_success(&shopping);
    assert!(text(&shopping.stdout).contains("Total in dollars: 15"));
}

#[test]
fn discount_example_runs() {
    let discounted = run("discount.vilok", b"60\n2\n");
    assert_success(&discounted);
    let stdout = text(&discounted.stdout);
    assert!(stdout.contains("Subtotal: 120"));
    assert!(stdout.contains("Discount: 10"));
    assert_eq!(last_line(&stdout), Some("Total: 110"));

    let full_price = run("discount.vilok", b"10\n1\n");
    assert_success(&full_price);
    let stdout = text(&full_price.stdout);
    assert!(stdout.contains("Subtotal: 10"));
    assert!(stdout.contains("No discount."));
}

#[test]
fn recipe_scaling_example_scales_whole_and_fractional_quantities() {
    for (input, expected) in [
        (
            b"4\n6\n".as_slice(),
            ["Flour (g): 375", "Milk (mL): 562.5", "Sugar (g): 18.75"],
        ),
        (
            b"3\n2\n".as_slice(),
            ["Flour (g): 166.67", "Milk (mL): 250", "Sugar (g): 8.33"],
        ),
        (
            b"4\n4\n".as_slice(),
            ["Flour (g): 250", "Milk (mL): 375", "Sugar (g): 12.5"],
        ),
    ] {
        let output = run("recipe-scaling.vilok", input);
        assert_success(&output);
        let stdout = text(&output.stdout);
        assert!(stdout.contains("Original recipe servings?"));
        assert!(stdout.contains("Desired servings?"));
        assert_eq!(
            stdout.lines().rev().take(3).collect::<Vec<_>>(),
            expected.into_iter().rev().collect::<Vec<_>>()
        );
    }
}

#[test]
fn recipe_scaling_example_rejects_nonpositive_servings() {
    for input in [b"0\n4\n".as_slice(), b"-2\n4\n", b"4\n0\n", b"4\n-1\n"] {
        let output = run("recipe-scaling.vilok", input);
        assert_success(&output);
        let stdout = text(&output.stdout);
        assert!(stdout.contains("Both serving counts must be positive."));
        assert!(!stdout.contains("Flour (g):"));
        assert!(!stdout.contains("Milk (mL):"));
        assert!(!stdout.contains("Sugar (g):"));
    }
}

#[test]
fn recipe_scaling_example_retries_non_numeric_input() {
    let output = run("recipe-scaling.vilok", b"four\n4\n6\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert_eq!(last_line(&stdout), Some("Sugar (g): 18.75"));
}

#[test]
fn decimal_example_runs() {
    let decimal = run("decimal.vilok", b"");
    assert_success(&decimal);
    let stdout = text(&decimal.stdout);
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        vec!["Total: 59.97", "Average: 19.99"]
    );
}

#[test]
fn reading_example_sums_scripted_sessions() {
    let reading = run("reading.vilok", b"2\n30\n45\n");
    assert_success(&reading);
    assert_eq!(
        text(&reading.stdout).lines().collect::<Vec<_>>(),
        vec![
            "How many reading sessions today?",
            "sessions: Minutes in session:",
            "1",
            "minutes: Minutes in session:",
            "2",
            "minutes: Reading minutes today:",
            "75",
        ]
    );

    let no_sessions = run("reading.vilok", b"0\n");
    assert_success(&no_sessions);
    assert_eq!(
        text(&no_sessions.stdout).lines().collect::<Vec<_>>(),
        vec![
            "How many reading sessions today?",
            "sessions: Reading minutes today:",
            "0",
        ]
    );
}

#[test]
fn list_example_runs() {
    let lists = run("list-basics.vilok", b"");
    assert_success(&lists);
    assert_eq!(
        text(&lists.stdout).lines().collect::<Vec<_>>(),
        vec!["Items: 3", "First: milk", "milk, wholegrain bread, apples"]
    );
}

#[test]
fn range_control_example_runs() {
    let output = run("range-control.vilok", b"");
    assert_success(&output);
    assert_eq!(
        text(&output.stdout).lines().collect::<Vec<_>>(),
        vec!["10", "20", "30", "Total: 40", "Found 20"]
    );
}

#[test]
fn additional_real_world_examples_run() {
    let adventure = run("text-adventure.vilok", b"north\n");
    assert_success(&adventure);
    assert!(text(&adventure.stdout).contains("old bridge"));

    let contact = run("contact-list.vilok", b"");
    assert_success(&contact);
    assert!(text(&contact.stdout).contains("555-0102"));

    let converter = run("unit-converter.vilok", b"");
    assert_success(&converter);
    assert!(text(&converter.stdout).contains("7.46"));

    let restaurant = run("restaurant-billing.vilok", b"");
    assert_success(&restaurant);
    assert!(text(&restaurant.stdout).contains("Total: 34.5"));

    let words = run("word-frequency.vilok", b"");
    assert_success(&words);
    assert_eq!(
        text(&words.stdout).lines().collect::<Vec<_>>(),
        vec!["3", "2", "1"]
    );

    let todo = run("todo-list.vilok", b"");
    assert_success(&todo);
    assert!(text(&todo.stdout).contains("Water plants"));

    let payroll = run("payroll-demo.vilok", b"");
    assert_success(&payroll);
    assert!(text(&payroll.stdout).contains("Net: 666"));

    let calculator = run("interactive-calculator.vilok", b"");
    assert_success(&calculator);
    assert_eq!(
        text(&calculator.stdout).lines().collect::<Vec<_>>(),
        vec!["25", "100"]
    );
}

#[test]
fn control_flow_candidate_example_runs() {
    let output = run("control-flow-candidates.vilok", b"");
    assert_success(&output);
    assert_eq!(
        text(&output.stdout).lines().collect::<Vec<_>>(),
        vec![
            "Adult", "2", "1", "0", "No name", "1", "2", "3", "Found", "H", "!"
        ]
    );
}

#[test]
fn record_example_runs() {
    let records = run("record-basics.vilok", b"");
    assert_success(&records);
    assert_eq!(
        text(&records.stdout).lines().collect::<Vec<_>>(),
        vec![
            "Notebook",
            "Stock value: 37.5",
            "name=\"Notebook\", quantity=15, unit_price=2.5"
        ]
    );
}

#[test]
fn savings_adds_deposits_and_retries_invalid_numbers() {
    let output = run("savings.vilok", b"not a number\n2\n15\n20\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert!(stdout.contains("Enter a number, like 5, -3 or 2.50."));
    assert!(stdout.contains("Savings in whole dollars:"));
    assert_eq!(last_line(&stdout), Some("35"));
}

#[test]
fn zero_weeks_skip_savings_prompts() {
    let output = run("savings.vilok", b"0\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert!(!stdout.contains("Enter this week's deposit"));
    assert!(stdout.contains("Savings in whole dollars:"));
    assert_eq!(last_line(&stdout), Some("0"));
}

#[test]
fn packing_counts_no_answers_and_handles_unexpected_text() {
    let output = run("packing.vilok", b"3\nmaybe\nno\nyes\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert!(stdout.contains("not counted as packed or missed"));
    assert!(stdout.contains("Remember to pack it."));
    assert!(stdout.contains("Packed."));
    assert!(stdout.contains("Items to pack:"));
    assert_eq!(last_line(&stdout), Some("1"));
}

#[test]
fn data_processing_examples_run() {
    let student = run("student-marks.vilok", b"");
    assert_success(&student);
    assert_eq!(
        text(&student.stdout).lines().collect::<Vec<_>>(),
        vec![
            "Minimum: 68",
            "Maximum: 91",
            "Average: 78.75",
            "Ranked: 68, 72, 84, 91",
        ]
    );

    let inventory = run("inventory-calculator.vilok", b"");
    assert_success(&inventory);
    assert_eq!(
        text(&inventory.stdout).lines().collect::<Vec<_>>(),
        vec![
            "Pencil stock value: 30",
            "Notebook stock value: 28",
            "Inventory total: 58",
        ]
    );

    let expense = run("expense-ledger.vilok", b"");
    assert_success(&expense);
    assert_eq!(
        text(&expense.stdout).lines().collect::<Vec<_>>(),
        vec![
            "Expense count: 4",
            "Total: 90.25",
            "Average: 22.5625",
            "Largest: 42",
        ]
    );

    let task = run("task-list-calculator.vilok", b"");
    assert_success(&task);
    assert_eq!(
        text(&task.stdout).lines().collect::<Vec<_>>(),
        vec!["Average: 20"]
    );

    let search = run("list-search.vilok", b"");
    assert_success(&search);
    assert_eq!(
        text(&search.stdout).lines().collect::<Vec<_>>(),
        vec!["First matching position: 2", "Matches: 2"]
    );
}

#[test]
fn zero_packing_items_skip_the_checklist() {
    let output = run("packing.vilok", b"0\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert!(!stdout.contains("Check item number"));
    assert!(stdout.contains("Items to pack:"));
    assert_eq!(last_line(&stdout), Some("0"));
}

#[test]
fn practice_gives_feedback_and_scores_three_answers() {
    let output = run("practice.vilok", b"5\n0\n7\n");
    assert_success(&output);
    let stdout = text(&output.stdout);
    assert_eq!(stdout.matches("Correct!").count(), 2);
    assert!(stdout.contains("Not quite. The answer is 6."));
    assert!(stdout.contains("Your score out of 3:"));
    assert_eq!(last_line(&stdout), Some("2"));
}

#[test]
fn practice_stops_at_eof_without_showing_a_score() {
    let output = run("practice.vilok", b"5\n6\n");
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("Input ended."));
    assert!(!text(&output.stdout).contains("Your score out of 3:"));
}

#[test]
fn candidate_try_example_skips_failed_steps() {
    let shared = run("try-basics.vilok", b"3\n2\n");
    assert_success(&shared);
    let shared = text(&shared.stdout);
    assert!(shared.contains("Each person pays 10"), "{shared}");
    assert!(shared.contains("You picked coffee"), "{shared}");

    let skipped = run("try-basics.vilok", b"0\n7\n");
    assert_success(&skipped);
    let skipped = text(&skipped.stdout);
    assert!(
        skipped.contains("Nobody to split with, so one person pays 30"),
        "{skipped}"
    );
    assert!(skipped.contains("There is no drink number 7"), "{skipped}");
    assert_eq!(last_line(&skipped), Some("Done."));
}

#[test]
fn text_tidy_example_sorts_searches_and_skips_a_missing_file() {
    let found = run("text-tidy.vilok", b"  cat \n3\n");
    assert_success(&found);
    let found = text(&found.stdout);
    assert!(found.contains("Beach.JPG is a picture"), "{found}");
    assert!(found.contains("Budget.TXT is a document"), "{found}");
    assert!(found.contains("Pictures: 2"), "{found}");
    assert!(found.contains("1 names contain cat"), "{found}");
    assert!(found.contains("File 3 has 7 letters."), "{found}");
    assert!(found.contains("Shouted: CAT.PNG"), "{found}");
    assert!(found.contains("Name without its ending: cat"), "{found}");
    assert!(found.contains("Starts with the letter c"), "{found}");
    assert!(
        found.contains("All files: Beach.JPG, notes.txt, cat.png, Budget.TXT, song.mp3"),
        "{found}"
    );

    let missing = run("text-tidy.vilok", b"TXT\n9\n");
    assert_success(&missing);
    let missing = text(&missing.stdout);
    assert!(missing.contains("2 names contain TXT"), "{missing}");
    assert_eq!(last_line(&missing), Some("pick: There is no file number 9"));
}

#[test]
fn round_three_examples_run() {
    let menu = run("menu-calculator.vilok", b"1\n5\n2\n3\n4\n");
    assert_success(&menu);
    let menu = text(&menu.stdout);
    assert!(menu.contains("Total: 5"), "{menu}");
    assert!(menu.contains("Total: 2"), "{menu}");
    assert_eq!(last_line(&menu), Some("choice: Final total: 2"));

    let task = run("task-composition.vilok", b"");
    assert_success(&task);
    assert_eq!(
        text(&task.stdout).lines().collect::<Vec<_>>(),
        vec!["Result: 7"]
    );
}
