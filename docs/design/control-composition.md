# Candidate repeat-while, constants and composed tasks

**Status: implemented for maintainer review, not approved language behavior.**

## Repeat while

```text
set turn to 0
repeat while turn is less than 5
    set turn to turn + 1
    show turn
end repeat
```

The condition is checked before every round. It must be a yes/no value or a
full comparison. A bare number or text is refused. `break` leaves the nearest
repeat; `continue` starts the next condition check. Each condition check and
step still charges the existing one-million-step budget, so a loop that never
changes its condition eventually stops instead of hanging.

## Repeat until

```text
set turn to 0
repeat until turn is 5
    set turn to turn + 1
    show turn
end repeat
```

The body runs first. ViLok then checks the condition. When the condition is
true, the loop stops; otherwise it runs the body again. `break` stops the loop
immediately. `continue` skips the rest of the body and checks the condition
for the next round. This wording is implemented for maintainer review but is
not approved language behavior.

## Constants

```text
keep tax_rate to 0.15
keep label as text to "Tax"
```

`keep` declares a new immutable name. It cannot redefine an existing name,
change after declaration, be asked for, or be changed by list, record or text
update commands. The optional `as text|number|boolean` form checks the declared
kind exactly. Constants have no implicit truth or conversion.

Constants can be declared in the main program or in a task. A task's constants
are private to that task frame and disappear when the task returns.

## Composed tasks and procedures

```text
set answer to outer using 3

task outer using value as number
    set doubled to inner using value
    give back doubled + 1
end task

task inner using value as number
    give back value * 2
end task
```

Tasks can call acyclic tasks. Direct and indirect recursion is rejected before
execution. Task calls are private and caller values are never exposed through
an alias. Collection parameters and collection results use the existing
homogeneous list kinds.

A task that ends without `give back` is a procedure and runs with `do`:

```text
do reset_total
do add_amount using 5
```

Procedure calls have private frames. Their local changes do not alter caller
names. They remain bounded by task depth, frame-value, list and step limits.

## Explicitly not implemented

This slice does not add optional values, dynamic record schemas, dictionaries,
CSV/JSON parsing, modules or implicit truth. Those remain separate proposals.
