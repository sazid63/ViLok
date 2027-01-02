# Definite-assignment explanations (proposal #457)

**Status:** isolated proposal only (`src/definite_assignment_explain_prototype.rs`
and `tests/definite_assignment_explain_prototype.rs`). Not part of `src/lib.rs`,
the checker or the interpreter. It adds no syntax, permissions or dependencies.

Unlike reachability diagnostics (#423), it asks whether a value is available at
each read and never marks code as dead. It only adds explanations: a program the
checker refuses stays refused.

## Model

`analyze(program, limits)` takes a tree of statements the caller lowers from a
checked program: declarations without a value, typed assignments, reads, choices,
the two loop shapes, `try`, `break`, `continue` and exits. Spans are half-open
UTF-8 byte ranges as in [source spans](source-spans.md). `Span` is declared
here so the module stays standalone.

The report has one entry for every read, ordered by span then name, with the
declaration's span and a status:

| Status | Meaning |
| --- | --- |
| `Definite` | every modelled path assigns the variable first |
| `Possibly` | some modelled path does and some does not |
| `Uninitialized` | no modelled path does |
| `NotReached` | no modelled path reaches the read |

The last three are not `Definite`. For `Possibly` and `Uninitialized` the entry
also has a stable `Reason`, its plain-English `explain()` text and, when a
construct is responsible, that construct's span.

## Rules

- **Choice:** definite only if definite on every side that continues.
- **Loop that may not run** (`repeat N times`, `repeat while`, `for each`,
  counted ranges): what the body assigns is not definite afterwards. Reads in the
  condition and body are judged on the first round.
- **`repeat until`:** the body runs once; a `break` or `continue` before an
  assignment keeps it from being definite.
- **`try`:** the body can fail before any of its steps, so the handler starts
  with only what was set before `try`. Afterwards a value is definite only if both
  the body and the handler set it, unless one of them never continues.
- **Handler exits:** a handler that ends with `break`, `continue` or an exit adds
  nothing to the state after `try`.
- **Scope and shadowing:** each block is a scope. A declaration in an inner block
  is a separate variable, and starts unset each time it runs.

One walk over the tree is enough: a loop or `try` body can only add values, so
the state before it is the least set, and what it assigns anywhere is recorded as
possible. No fixed-point iteration is needed.

## Invalid input

An error returns no partial report: an undeclared or empty name, a second
declaration in the same block, an assignment of another type, a span with
`start > end`, `break` or `continue` outside a loop, or a limit.

## Limits

| Limit | Default | Counts |
| --- | --- | --- |
| `max_nodes` | 4096 | statements plus reads |
| `max_depth` | 32 (never above 64) | nested blocks |
| `max_work` | 200000 | nodes, name lookups, and variable states copied or joined |

Each ceiling is inclusive. Building or dropping the caller's own tree is outside
these limits.

## Complexity

For `N` statements and reads, `V` variables and nesting depth `D`, time is at
most `O(N * V + N * D + R log R)` for `R` reads, and memory is `O(N + V * D)`.
The work limit bounds the first two terms.

## Limitations

- Conditions are not evaluated, so `repeat 3 times` still counts as a loop that
  may not run and an always-true `if` still has two sides.
- Any `try` body is assumed able to fail, even when no step in it can.
- `Possibly` can be over-cautious: an assignment that follows an unconditional
  `break` still counts as possible.
- ViLok's `set` both declares and assigns, and the language has no shadowing. The
  caller places each `Declare` in the block whose names the checker keeps.
- Tasks are analyzed one at a time. There is no lowering from the parser yet.
- The test `never_claims_more_than_the_paths_allow` compares the result with
  every path of 5000 generated programs. That is a check of these rules, not a
  proof about the interpreter.
