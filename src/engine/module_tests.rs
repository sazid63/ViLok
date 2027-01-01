//! Candidate named modules through the in-memory engine API only.
//!
//! No test here opens a file or starts a process, so the same assertions also
//! run inside WebAssembly. See docs/named-modules.md for the command.

use crate::{
    budget::Budgets,
    engine::{
        self, Module, ModuleProject,
        symbols::{AnalysisError, Index, Limits, RenameError},
    },
};
use std::io::Cursor;

const ADD_ONE: &str = "task total using x as number\ngive back x + 1\nend task";
const SHOW_IT: &str = "task show_it\nshow \"here\"\nend task";
const ADD_TEN: &str = "task total using x as number\ngive back x + 10\nend task";

fn project<'a>(
    entry: &'a str,
    tasks: &[&'a str],
    modules: &[(&'a str, &'a str)],
) -> ModuleProject<'a> {
    let modules = modules
        .iter()
        .map(|&(name, source)| Module { name, source })
        .collect();
    ModuleProject::new(entry, tasks.to_vec(), modules)
}

/// Runs a project with the modules in both orders and insists nothing changes.
fn outcome(entry: &str, tasks: &[&str], modules: &[(&str, &str)]) -> Result<String, String> {
    let once = |modules: &[(&str, &str)]| {
        let project = project(entry, tasks, modules);
        let program = project.check(&Budgets::default())?;
        let mut out = Vec::new();
        program.run(&mut Cursor::new(b""), &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    };
    let mut reversed = modules.to_vec();
    reversed.reverse();
    let result: Result<String, String> = once(modules);
    assert_eq!(result, once(&reversed), "module order changed the result");
    result
}

fn shows(entry: &str, modules: &[(&str, &str)], expected: &str) {
    assert_eq!(outcome(entry, &[], modules).as_deref(), Ok(expected));
}

fn fails(entry: &str, modules: &[(&str, &str)], expected: &str) {
    let error = outcome(entry, &[], modules).expect_err(entry);
    assert!(error.contains(expected), "{entry}\n{error}");
}

#[test]
fn shop_example_prints_its_documented_output() {
    let modules = [
        (
            "goods",
            include_str!("../../examples/named-modules/modules/goods.vilok"),
        ),
        (
            "shipping",
            include_str!("../../examples/named-modules/modules/shipping.vilok"),
        ),
        (
            "receipt",
            include_str!("../../examples/named-modules/modules/receipt.vilok"),
        ),
    ];
    shows(
        include_str!("../../examples/named-modules/main.vilok"),
        &modules,
        &include_str!("../../examples/named-modules/expected-output.txt").replace("\r\n", "\n"),
    );
}

#[test]
fn modules_may_share_a_task_name_with_each_other_and_with_the_entry() {
    shows(
        "set a to money.total using 1\nset b to trip.total using 1\nset c to total using 1\nshow a\nshow b\nshow c\n\
         task total using x as number\ngive back x + 100\nend task",
        &[("money", ADD_ONE), ("trip", ADD_TEN)],
        "2\n11\n101\n",
    );
}

#[test]
fn every_task_position_accepts_a_qualified_name() {
    let tools = "task double using x as number\ngive back x * 2\nend task\n\
                 task big using x as number\nset answer to no\nif x is more than 2\nset answer to yes\nend if\ngive back answer\nend task\n\
                 task greet\nshow \"hi\"\nend task\n\
                 task say using x as number\nshow x\nend task\n\
                 task five\ngive back 5\nend task";
    shows(
        "set n to list of 1, 2, 3\nset d to map n using tools.double\nset b to filter n using tools.big\n\
         set f to tools.five\nset e as number to tools.double using 4\ndo tools.greet\ndo tools.say using 7\n\
         show d\nshow b\nshow f\nshow e",
        &[("tools", tools)],
        "hi\n7\n2, 4, 6\n3\n5\n8\n",
    );
}

#[test]
fn a_module_uses_its_own_short_names_and_other_modules_by_full_name() {
    let trip = "task cost using x as number\nset here to total using x\nset there to money.total using x\ngive back (here * 1000) + there\nend task\n\
                task total using x as number\ngive back x + 10\nend task";
    shows(
        "set y to trip.cost using 1\nshow y",
        &[("money", ADD_ONE), ("trip", trip)],
        "11002\n",
    );
}

#[test]
fn every_task_position_accepts_a_short_name_inside_a_module() {
    let tools = "task double using x as number\ngive back x * 2\nend task\n\
                 task big using x as number\nset answer to no\nif x is more than 2\nset answer to yes\nend if\ngive back answer\nend task\n\
                 task say using x as list of number\nshow x\nend task\n\
                 task five\ngive back 5\nend task\n\
                 task all using n as list of number\nset d to map n using double\nset b to filter n using big\n\
                 set f to five\nset e as number to double using f\ndo say using d\ndo say using b\nshow e\nend task";
    shows(
        "set n to list of 1, 2, 3\ndo tools.all using n",
        &[("tools", tools)],
        "2, 4, 6\n3\n10\n",
    );
}

#[test]
fn a_module_cannot_see_entry_tasks_or_task_files() {
    let caller = "task run using x as number\nset y to helper using x\ngive back y\nend task";
    let helper = "task helper using x as number\ngive back x\nend task";
    let entry = format!("set y to money.run using 1\nshow y\n{helper}");
    let why = outcome(&entry, &[], &[("money", caller)]).unwrap_err();
    assert!(why.starts_with("Line 7:"), "{why}");
    let why = outcome(
        "set y to money.run using 1",
        &[helper],
        &[("money", caller)],
    )
    .unwrap_err();
    assert!(why.starts_with("Line 6:"), "{why}");
    // The entry program still shares one set of names with its task files.
    let shared = outcome(
        "set y to helper using 1\nset z to money.total using y\nshow z",
        &[helper],
        &[("money", ADD_ONE)],
    );
    assert_eq!(shared.as_deref(), Ok("2\n"));
}

#[test]
fn the_entry_cannot_call_a_module_task_by_its_short_name() {
    for entry in ["set y to total using 1", "do total using 1"] {
        assert!(outcome(entry, &[], &[("money", ADD_ONE)]).is_err());
    }
}

#[test]
fn values_may_reuse_a_task_name_from_another_scope_or_a_module_name() {
    // Entry values named like a module task and like the module itself.
    shows(
        "set money to 5\nset total to money.total using money\nshow total\nshow money",
        &[("money", ADD_ONE)],
        "6\n5\n",
    );
    // Module inputs and values named like an entry task and another module's task.
    let module =
        "task cost using helper as number\nset total to helper * 2\ngive back total\nend task";
    shows(
        "set y to trip.cost using 4\nshow y\ntask helper\nshow 1\nend task",
        &[("money", ADD_ONE), ("trip", module)],
        "8\n",
    );
    // Inside one scope the ordinary rule still holds.
    let clash = "task cost using x as number\nset total to x\ngive back total\nend task\n\
                 task total using x as number\ngive back x\nend task";
    fails(
        "show 1",
        &[("trip", clash)],
        "Line 3: 'total' is a task name.",
    );
}

#[test]
fn private_frames_and_copied_inputs_are_unchanged() {
    let module = "task grow using items as list of number\nadd 9 to items\ngive back items\nend task\n\
                  task peek\ngive back secret\nend task";
    fails(
        "set secret to 1\nshow secret",
        &[("money", module)],
        "'secret' might have no value here",
    );
    let module =
        "task grow using items as list of number\nadd 9 to items\ngive back items\nend task";
    shows(
        "set items to list of 1\nset grown to money.grow using items\nshow items\nshow grown",
        &[("money", module)],
        "1\n1, 9\n",
    );
}

#[test]
fn unknown_modules_and_tasks_are_named_with_a_suggestion() {
    let modules = [("money", ADD_ONE), ("trip", ADD_TEN)];
    for (entry, expected) in [
        (
            "set y to mony.total using 1",
            "Line 1: Unknown module 'mony'. Did you mean 'money'?",
        ),
        (
            "show mony.total",
            "Unknown module 'mony'. Did you mean 'money'?",
        ),
        (
            "do zebra.total using 1",
            "Unknown module 'zebra'. No module with that name was chosen.",
        ),
        (
            "set y to money.totl using 1",
            "Module 'money' has no task 'totl'. Did you mean 'money.total'?",
        ),
        ("do money.zebra", "Module 'money' has no task 'zebra'."),
        (
            "set l to list of 1\nset y to map l using money.zebra",
            "Line 2: Module 'money' has no task 'zebra'.",
        ),
        (
            "set y as number to money.zebra using 1",
            "Module 'money' has no task 'zebra'.",
        ),
        (
            "show 1 + money.total",
            "'money.total' is a task, not a value.",
        ),
    ] {
        fails(entry, &modules, expected);
    }
    // Two equally close names: no guess, whatever the order.
    fails(
        "do cab.total",
        &[("cat", ADD_ONE), ("car", ADD_TEN)],
        "Unknown module 'cab'. No module with that name was chosen.",
    );
    // A library name written without 'library' keeps its usual message. With
    // no library in the build, 'stats' is only an unknown module.
    let why = outcome("set y to stats.product using 1", &[], &modules).unwrap_err();
    let library = cfg!(feature = "candidate-library");
    assert_eq!(why.contains("Unknown module 'stats'"), !library, "{why}");
}

#[test]
fn a_module_may_use_its_own_full_name() {
    let tasks = "task shout using t as text\ngive back t with \"!\"\nend task
task long using t as text\nif length of t is more than 2\ngive back yes\nend if\ngive back no\nend task
task greet using t as text\nshow t\nend task";
    let user = |prefix: &str| {
        format!(
            "task all using words as list of text
set loud to map words using {prefix}shout
set kept to filter loud using {prefix}long
set one to {prefix}shout using \"one\"
set two as text to {prefix}shout using \"two\"
do {prefix}greet using one
do {prefix}greet using two
give back kept
end task"
        )
    };
    let entry = "set w to list of \"a\"\nset r to talk.all using w\nshow r";
    for prefix in ["", "talk."] {
        // Both orders of the task and its helpers inside the module.
        for source in [
            format!("{}\n{tasks}", user(prefix)),
            format!("{tasks}\n{}", user(prefix)),
        ] {
            shows(entry, &[("talk", &source)], "one !\ntwo !\na !\n");
        }
    }
    fails(
        "show 1",
        &[(
            "money",
            "task one\ngive back 1\nend task\ntask two\nset x to money.none\ngive back x\nend task",
        )],
        "Line 6: Module 'money' has no task 'none'.",
    );
}

#[test]
fn a_full_name_does_not_hide_a_cycle() {
    let steps = |name: &str| {
        [
            (format!("set p to {name} using x"), "give back x\n"),
            (
                format!("set p as number to {name} using x"),
                "give back x\n",
            ),
            (format!("do {name} using x"), ""),
            (
                format!("set l to list of x\nset p to map l using {name}"),
                "give back x\n",
            ),
            (
                format!("set l to list of x\nset p to filter l using {name}"),
                "give back yes\n",
            ),
        ]
    };
    for name in ["again", "money.again"] {
        for (step, result) in steps(name) {
            let own = format!("task again using x as number\n{step}\n{result}end task");
            fails(
                "show 1",
                &[("money", &own)],
                "Recursive task calls are not supported: 'money.again' -> 'money.again'.",
            );
        }
    }
    // Out to another module and back, with one short and one full name inside.
    for (there, _) in steps("trip.relay") {
        for (inside, result) in steps("money.again") {
            let money = format!(
                "task start using x as number\n{inside}\ngive back x\nend task
task again using x as number\n{there}\n{result}end task"
            );
            for (back, _) in steps("money.start")
                .into_iter()
                .filter(|(step, _)| !step.starts_with("do") && !step.contains("filter"))
            {
                for relay_result in ["give back x\n", "", "give back yes\n"] {
                    let trip =
                        format!("task relay using x as number\n{back}\n{relay_result}end task");
                    fails(
                        "show 1",
                        &[("money", &money), ("trip", &trip)],
                        "Recursive task calls are not supported: 'money.start' -> 'money.again' -> 'trip.relay' -> 'money.start'.",
                    );
                }
            }
        }
    }
}

#[test]
fn qualified_calls_check_inputs_and_return_kinds() {
    let modules = [("money", ADD_ONE)];
    for (entry, expected) in [
        (
            "set y to money.total using 1, 2",
            "Task 'money.total' needs 1 input, but this call supplies 2 inputs.",
        ),
        (
            "set y to money.total using \"one\"",
            "Input 'x' for task 'money.total' must be numbers, not text.",
        ),
        (
            "set y as text to money.total using 1",
            "'y' is declared as text, but the task returns numbers.",
        ),
        (
            "set y to \"text\"\nset y to money.total using 1",
            "Line 2: 'y' cannot switch between text and numbers.",
        ),
        (
            "set y to money.total",
            "Call task 'money.total' with 'using'",
        ),
        (
            "do money.total using 1",
            "Unknown task procedure 'money.total'",
        ),
        (
            "set l to list of \"a\"\nset y to map l using money.total",
            "Task 'money.total' expects numbers, but this list holds text.",
        ),
    ] {
        fails(entry, &modules, expected);
    }
    fails(
        "set y to money.greet",
        &[("money", "task greet\nshow 1\nend task")],
        "Task 'money.greet' does not return a value. Use 'do money.greet' to run it.",
    );
}

#[test]
fn return_kinds_across_modules_do_not_depend_on_module_names() {
    // Each caller sorts before and after the module whose text task it maps with.
    let shout = "task shout using t as text\ngive back t with \"!\"\nend task";
    for (caller, callee) in [("alpha", "zeta"), ("zeta", "alpha")] {
        let source = format!(
            "task all using words as list of text\nset out to map words using {callee}.shout\ngive back out\nend task"
        );
        let entry = format!("set w to list of \"a\"\nset r to {caller}.all using w\nshow r");
        shows(&entry, &[(caller, &source), (callee, shout)], "a !\n");
    }
}

#[test]
fn recursion_across_modules_is_refused_with_full_names() {
    let returning = |other: &str| {
        format!(
            "task total using x as number\nset y to {other}.total using x\ngive back y\nend task"
        )
    };
    fails(
        "show 1",
        &[("money", &returning("trip")), ("trip", &returning("money"))],
        "Line 2: Recursive task calls are not supported: 'money.total' -> 'trip.total' -> 'money.total'.",
    );
    let procedure = |other: &str| format!("task go\ndo {other}.go\nend task");
    fails(
        "show 1",
        &[("money", &procedure("trip")), ("trip", &procedure("money"))],
        "'money.go' -> 'trip.go' -> 'money.go'",
    );
    // Equal short names are not recursion.
    let trip = "task total using x as number\nset y to money.total using x\ngive back y\nend task";
    shows(
        "set y to total using 1\nshow y\ntask total using x as number\nset z to trip.total using x\ngive back z\nend task",
        &[("money", ADD_ONE), ("trip", trip)],
        "2\n",
    );
}

#[test]
fn module_names_are_checked() {
    for (name, expected) in [
        ("Money", "\"Money\" cannot be a module name."),
        ("", "\"\" cannot be a module name."),
        ("trip_", "cannot be a module name."),
        ("two.parts", "cannot be a module name."),
        ("set", "cannot be a module name."),
    ] {
        fails("show 1", &[(name, ADD_ONE)], expected);
    }
    let long = "a".repeat(65);
    fails("show 1", &[(&long, ADD_ONE)], "cannot be a module name.");
    shows("show 1", &[(&long[..64], ADD_ONE)], "1\n");
    fails(
        "show 1",
        &[("money", ADD_ONE), ("money", ADD_TEN)],
        "Module 'money' was chosen more than once.",
    );
}

/// Library groups this build can call, asked through the language itself.
#[cfg(feature = "candidate-library")]
#[test]
fn a_module_cannot_take_an_enabled_library_group() {
    for name in ["csv", "json", "math", "stats", "text", "units"] {
        let expected = format!("'{name}' is a built-in library group");
        fails("show 1", &[(name, ADD_ONE)], &expected);
    }
    // Each candidate group is taken exactly when its own feature is on.
    for (name, on) in [
        ("pattern", cfg!(feature = "candidate-pattern-matching")),
        ("uri", cfg!(feature = "candidate-uri-utils")),
        ("markup", cfg!(feature = "candidate-markup-data")),
        ("matrix", cfg!(feature = "candidate-matrix-library")),
        ("vector", cfg!(feature = "candidate-matrix-library")),
        ("network", cfg!(feature = "candidate-graph-library")),
        ("numerics", cfg!(feature = "candidate-numerical-helpers")),
        ("integer", cfg!(feature = "candidate-integer-helpers")),
    ] {
        let entry = format!("do {name}.show_it");
        if on {
            let expected = format!("'{name}' is a built-in library group");
            fails(&entry, &[(name, SHOW_IT)], &expected);
        } else {
            shows(&entry, &[(name, SHOW_IT)], "here\n");
        }
    }
    // Only the exact group name is taken.
    shows("do maths.show_it", &[("maths", SHOW_IT)], "here\n");
}

/// Without the library those words are free, and a call reaches the module.
#[cfg(not(feature = "candidate-library"))]
#[test]
fn a_module_may_use_a_library_group_name_when_the_library_is_off() {
    for name in [
        "csv", "json", "math", "stats", "units", "pattern", "uri", "markup", "matrix", "vector",
        "network", "numerics", "integer",
    ] {
        let entry = format!("do {name}.show_it");
        shows(&entry, &[(name, SHOW_IT)], "here\n");
        fails(
            &entry,
            &[("money", ADD_ONE)],
            &format!("Unknown module '{name}'."),
        );
    }
    fails("show 1", &[("text", ADD_ONE)], "cannot be a module name.");
}

/// Symbol analysis reads one source. It must refuse a qualified name plainly,
/// and must keep working on ordinary programs in a build with modules.
#[test]
fn symbol_analysis_refuses_qualified_names_and_keeps_ordinary_ones() {
    let list = "set xs to list of 1, 2\n";
    for step in [
        "set y to money.total using 1",
        "set y as number to money.total using 1",
        "set y to map xs using money.total",
        "set y to filter xs using money.total",
        "do money.total using 1",
    ] {
        let source = format!("{list}{step}");
        let error = Index::analyze(&source, Limits::default()).unwrap_err();
        assert!(
            matches!(&error, AnalysisError::InvalidSource(why) if why.contains("Unknown module 'money'")),
            "{step}: {error:?}"
        );
    }

    let source = format!("{list}set y to total using 1\nset z to map xs using total\n{ADD_ONE}");
    let index = Index::analyze(&source, Limits::default()).unwrap();
    let edits = index.rename_at(2, 10, "add_one").unwrap();
    assert_eq!(edits.len(), 3, "{edits:?}");
    for edit in &edits {
        assert_eq!(&source[edit.span.byte_start..edit.span.byte_end], "total");
    }
    assert_eq!(
        index.rename_at(2, 10, "money.total"),
        Err(RenameError::InvalidIdentifier)
    );
}

#[test]
fn module_sources_hold_only_complete_unique_tasks() {
    let twice = format!("{ADD_ONE}\n{ADD_TEN}");
    fails(
        "show 1",
        &[("money", &twice)],
        "Line 5: Task 'total' is defined more than once in module 'money'.",
    );
    fails(
        "show 1",
        &[("money", "note fine\nshow 2")],
        "Line 3: Module 'money' may contain only tasks and notes.",
    );
    fails(
        "show 1",
        &[("a", "task open\nshow 2"), ("b", "end task")],
        "Line 2: Close this task with 'end task'.",
    );
    fails(
        "show 1\ntask money.total using x as number\ngive back x\nend task",
        &[("trip", ADD_ONE)],
        "Line 2: Choose a lowercase task name",
    );
}

#[test]
fn a_failure_while_running_names_the_module_task() {
    let module = "task share using x as number\ngive back 1 / x\nend task";
    fails(
        "set y to money.share using 0",
        &[("money", module)],
        "'money.share'",
    );
    shows(
        "try\nset y to money.share using 0\notherwise\nshow \"caught\"\nend try",
        &[("money", module)],
        "caught\n",
    );
}

#[test]
fn limits_cover_every_source_together() {
    let modules = [("money", ADD_ONE), ("trip", ADD_TEN)];
    let linked = project("show 1", &["note helper"], &modules);
    let mut budgets = Budgets {
        source_bytes: 6 + 11 + ADD_ONE.len() + ADD_TEN.len(),
        ..Budgets::default()
    };
    assert!(linked.check(&budgets).is_ok());
    // The same project can be checked again; it owns its names once.
    assert!(linked.check(&budgets).is_ok());
    budgets.source_bytes -= 1;
    assert!(
        linked
            .check(&budgets)
            .err()
            .unwrap()
            .contains("larger than")
    );

    let tasks = |count: usize| {
        (0..count)
            .map(|index| format!("task t{}\nshow 1\nend task\n", "a".repeat(index + 1)))
            .collect::<String>()
    };
    let (half, more) = (tasks(32), tasks(33));
    assert!(outcome("show 1", &[], &[("a", &half), ("b", &half)]).is_ok());
    fails(
        "show 1",
        &[("a", &half), ("b", &more)],
        "A program can define at most 64 tasks.",
    );

    let names: Vec<_> = (1..=33).map(|size| "m".repeat(size)).collect();
    let many: Vec<_> = names.iter().map(|name| (name.as_str(), "")).collect();
    assert!(outcome("show 1", &[""; 31], &many).is_ok());
    let why = outcome("show 1", &[""; 32], &many).unwrap_err();
    assert!(
        why.contains("at most 64 task files and modules in total"),
        "{why}"
    );
}

#[test]
fn run_budgets_still_apply_inside_modules() {
    let linked = project(
        "do money.talk",
        &[],
        &[(
            "money",
            "task talk\nrepeat 10 times\nshow \"hello\"\nend repeat\nend task",
        )],
    );
    let budgets = Budgets {
        output_bytes: 20,
        ..Budgets::default()
    };
    let program = linked.check(&budgets).unwrap();
    let mut out = Vec::new();
    let result = program.run_with_budgets(&mut Cursor::new(b""), &mut out, &budgets);
    assert!(result.is_err());
    assert!(out.len() <= 20);
}

#[test]
fn no_modules_means_the_existing_project_check() {
    let helper = "task total using x as number\ngive back x\nend task";
    for entry in ["set y to total using 1\nshow y", "show 1\nshow total"] {
        let linked = project(entry, &[helper], &[]);
        let sources = [helper];
        let old = engine::check_project_with_budgets(entry, &sources, &Budgets::default());
        assert_eq!(linked.check(&Budgets::default()).err(), old.err());
    }
}
