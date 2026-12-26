# Error handling and recovery

The `try` block below was **approved on 2026-12-26** (see [decisions.md](../decisions.md#handling-a-failure-with-try)). The message shape and the other ideas here are still proposals. Keeps the **decided** rule: when a step fails, ViLok stops and explains what failed, what was already done and how to fix it, and a program can opt in to skipping failures.

## What works today

- Mistakes in the program are caught before anything runs: `Line 4: <fix> No steps ran.`
- A failed step stops the run: `Line 6: <what failed> Steps completed: 12.`
- Bad number answers are asked again. Closed input and number overflow stop the run.

Two gaps: "Steps completed: 12" doesn't say what those steps changed, and once files exist, "what already happened" matters more than a count.

## Message shape

Check-time messages stay one line. Run-time messages get up to four short lines, leaving out any that don't apply:

```text
Line 6: Could not move "cat.jpg" to Pictures.
Why: A file called "cat.jpg" is already there.
Done: Moved 3 of 10 files. Nothing else changed.
Fix: Rename the file, or add 'allow changing files in "Pictures"'.
```

Rules for every message:

- Name the line and the exact thing (file, name, value), never internal words like "token", "parse" or "panic".
- Say what changed outside the program. Only risky steps (files, sending) are listed under "Done". Showing and asking aren't.
- Give one fix, worded as something to type or do.
- Never hide a failure. No step fails silently, even inside `try`.

## Proposed messages

| Situation | Message |
| --- | --- |
| Bad number answer | `Enter a number, like 5 or 2.50.` (asked again) |
| Answer ended | `Line 3: The answer box closed before you answered. Run the program again.` |
| Name not set on every path | `Line 8: 'total' has no value if the 'otherwise' path runs. Set it before line 4.` |
| Name never set | `Line 8: 'totl' has no value yet. Did you mean 'total'?` |
| Division by zero | `Line 6: You can't divide by zero. 'people' was 0. Check it with 'if people is 0' first.` |
| Number too large | `Line 9: The result is too large. Use smaller numbers.` |
| List item missing | `Line 5: "milk" isn't in basket, so nothing was removed.` |
| List position (if added later) | `Line 7: basket has 3 items, so there is no item 5.` |
| File missing | `Line 4: Could not find "report.txt" in Documents.` |
| Permission not listed | `Line 4: This program didn't ask to delete files. Add 'allow deleting files in "Downloads"' at the top.` (check time) |
| Permission refused | `Line 4: You chose not to delete "old.txt". Nothing was deleted.` |
| Website failed | `Line 5: Could not reach weather.example.com. Check your internet connection.` |
| Program structure | `Line 9: Close the 'repeat' from line 3 with 'end repeat'.` |

Several of these already exist in some form; the table shows the target wording.

## Handling a failure on purpose

```text
for each file in "Downloads"
    try
        move file to "Pictures"
    otherwise
        show "Skipped" with file
    end try
end for
```

- `try` runs its block. If a step in it fails, the rest of the block is skipped, the `otherwise` block runs, and the program carries on after `end try`.
- `otherwise` already means "the other path" in `if`, so beginners read it the same way here.
- `otherwise` is required. A `try` with nothing to do on failure would be a silent failure, so the checker refuses it.
- Steps in `try` that completed before the failure stay done. ViLok doesn't undo them, and the guide says so plainly.
- Mistakes in the program itself (a misspelled name) are never caught by `try`. They fail at check time.
- Running out of steps and refused permissions on the first-run screen also can't be caught. They stop the run.
- A refused risky-step confirmation counts as a failure, so `try` can skip that one file and go on.

Later, if needed: a name holding the reason, such as `show problem` inside `otherwise`. Version 1 doesn't need it.

## When to retry

Retrying is safe only when doing the step twice can't change anything twice.

| Step | Retry? |
| --- | --- |
| Asking for input | Yes, automatic. Already works |
| Reading a file or a web page | Safe to retry |
| Creating, changing, moving or deleting a file | No automatic retry. A half-finished move could run twice |
| Sending to a website | Never automatic. It might already have arrived |

So version 1 has no `retry` command. A person can run the program again, and "Done" tells them what already happened. A later `try 3 times` could be limited to reads only, and the checker would refuse it around a risky step.

## Program structure errors

The checker should name both ends of a broken block, as in "Close the 'repeat' from line 3". Today it points to the opening line only.

## Candidate implementation (not approved)

**Update, 2026-12-26:** Sajid merged this in PR #60 and approved it as
written here. The heading keeps its name so older links still work. The
"Choices for Sajid" below are settled by that decision.

### What the candidate accepts

```text
set people to 0
try
    set share to 30 / people
    show "Each person pays" with share
otherwise
    show "Nobody to split with."
end try
```

- `try` stands alone on its line. `otherwise` and `end try` are required.
- Both blocks need at least one step. Note lines do not count, so an
  `otherwise` with only notes is refused as a silent failure.
- `try` blocks nest inside every other block, and other blocks nest inside
  them. They count toward the 32-block limit.
- `try` becomes a reserved word, so `set try to 4` is refused.

### What it does at run time

- When no step fails, the `otherwise` steps are skipped.
- When a step fails with an ordinary data failure, the rest of the `try`
  steps are skipped, the `otherwise` steps run once, and the program carries
  on after `end try`. No message is shown for the caught failure; the
  `otherwise` steps are the program's own message.
- A failed step leaves its target unchanged. Steps that finished earlier stay
  done, including list changes and shown lines.
- A failure inside the `otherwise` steps is not caught by the same `try`. It
  goes to the next `try` outside, or stops the run.
- A failure inside a task call is caught by a `try` around the call. The
  caller's values are kept.

| Caught by `try` | Never caught (the run stops) |
| --- | --- |
| Dividing by zero, or a remainder after dividing by zero | The one-million step limit |
| A result that is too large or too small | The output, answer and joined-text budgets |
| A missing item number, or an item number that is 0, negative or not whole | A closed answer box (`Input ended`) |
| `number from` text that is not a number | Running out of memory or a failed write |
| A repeat count that is negative or not whole | List and record size caps, task call depth and task value limits |
| `round` past the number range | Mistakes found by `check` before the run |

The rule behind the right column: a resource limit always stops the run, so
a script cannot use `try` to keep going past a limit the host set.

In the engine, every run-time failure now carries a flag that says whether
`try` may skip it. A failure that nobody marked is treated as "stops the run",
so a new kind of error can never be skipped by accident.

### What the checker does

- The `otherwise` steps can only use names that were set before `try`,
  because the `try` steps may stop on any line.
- After `end try`, a name can be used only if both the `try` steps and the
  `otherwise` steps set it, with the same kind. This is the same rule as
  `if` and `otherwise`.

### Diagnostics in the candidate

| Mistake | Message |
| --- | --- |
| No `otherwise` | `Add 'otherwise' and the steps to run if a step fails, then close with 'end try'. A 'try' without 'otherwise' would hide failures.` |
| No steps to try | `Put the steps to try between 'try' and 'otherwise'.` |
| Empty `otherwise` | `Add at least one step after 'otherwise', like 'show "That did not work."', so a failure is never silent.` |
| Two `otherwise` lines | `Use 'otherwise' only once in a 'try'; close the block with 'end try'.` |
| Missing `end try` | `Close this 'try' with 'end try' on its own line.` |
| Words after `try` | `Write 'try' on its own line, with the steps to try under it.` |

### Choices for Sajid

1. Keep `try` / `otherwise` / `end try`, or choose other words.
2. Confirm the caught and never-caught lists above. The open points are a
   closed answer box (the candidate stops the run) and the 64-byte limit on
   `number from` text (the candidate treats it as a limit and stops).
3. Confirm that a caught failure shows nothing by itself. A later step could
   add a name such as `problem` that holds the reason.
4. Confirm that `try` becomes a reserved word. Programs that use `try` as a
   name would need a new name.
5. After approval: add `try` to the guide, the specification, the start-word
   hints, the playground highlighter and the editor extension (issue #45 owns
   the editor highlighting).

### Acceptance checks the candidate passes

`src/engine/try_tests.rs` has 24 tests: normal runs, each caught failure kind,
an unchanged target after a failed step, kept list changes, failures inside
`for each`, `if` and task calls, nested `try`, a failure inside `otherwise`,
the handler running once per failure, the step, output, joined-text and
closed-answer stops, the step count, the checker's name rules, every
diagnostic above and the block-depth limit. `examples/try-basics.vilok` runs
both paths from the terminal, and `tests/examples.rs` checks it.
