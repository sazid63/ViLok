# Next language package: constants, loops, ranges, optional values, modules and data

**Status: proposal, not decided.** Sajid asked for this package on
2026-12-26. Nothing here is ViLok syntax until he records a decision in
[decisions.md](../decisions.md). Each part says what it would let a beginner
do, the wording, the exact rules, the limits, what it clashes with, and the
checks that would prove it works.

## Suggested order

| Order | Feature | Why this place | Build size |
| --- | --- | --- | --- |
| 1 | Constants | Small, no new kind of value, catches a common mistake | Small |
| 2 | Ranges in `for each` | Reuses the approved loop; no new block | Small |
| 3 | Lists of records | Unlocks "structured data" without files | Medium |
| 4 | `repeat while` | Useful, but it is a second way to repeat, so it needs care | Small to build, needs a decision |
| 5 | Optional values | Changes the "every name has a value" guarantee | Medium |
| 6 | Modules (`use tasks from`) | Needs the program reader to open a second file | Medium, security review |

Reading CSV or JSON files is left out on purpose. It needs the file
permissions from [permission-language.md](permission-language.md), which are
not built.

## 1. Constants

A value that must never change, such as a tax rate.

```text
keep tax_rate at 0.15
set total to price + (price * tax_rate)
```

- `keep name at value` stores a value once. Any later `set`, `ask`, `add`,
  `remove`, `replace` or `replace every` on that name fails at check time:
  "'tax_rate' was kept at one value. Use a new name for a value that
  changes."
- It works only at the top level of the program, outside blocks and tasks,
  so it always has a value. A task cannot see it unless it is passed in,
  like any other name. A list can be kept, and then cannot be changed.
- Alternatives: `set tax_rate to 0.15 for good` (adds a tail to `set`), or a
  `constant` line. `keep ... at` reads as plain English and starts with a
  verb.
- Reserves: `keep`.
- Accept when: kept names read normally everywhere, every changing command
  on one fails with that message, `keep` inside a block fails, and the
  existing tests still pass.

## 2. Ranges in `for each`

Counting without making a list first.

```text
for each day from 1 to 7
    show "Day" with day
end for
```

- `for each name from a to b` counts by one from `a` to `b`, both included.
  `a` and `b` are whole-number expressions read once when the loop starts.
  If `a` is more than `b` the loop runs zero times, like `repeat 0 times`.
- No step size and no counting down in this slice; "count down" is a later
  question.
- The loop name is new and local, as in the approved list loop, and cannot
  be set inside the loop.
- Each round counts one step, so the one-million step limit still holds.
  No list is built, so a big range uses no memory.
- Clash check: `to` also ends the name in `set ... to`, but a `for each` line
  never contains `set`, so `from ... to` reads one way.
- Reserves: nothing new (`from` and `to` are in use).
- Accept when: 1 to 7, 7 to 1 (zero rounds), a negative start, a decimal
  bound (check-time error when literal, run-time catchable error otherwise)
  and a range that hits the step limit all behave as written.

## 3. Structured data: lists of records

Several records of the same shape, such as a shopping basket.

```text
set basket to list of records
    name: "milk", price: 1.20
    name: "bread", price: 2.50
end list
for each line in basket
    show name of line with price of line
end for
add record name: "eggs", price: 3.10 to basket
```

- Every record in one list has the same fields with the same kinds. A field
  that differs fails at check time and names the field.
- `item 2 of basket` reads a record. `set price of item 2 of basket to 2.75`
  changes one field. `length of basket`, `remove item` and the `for each`
  no-change rule work as for other lists.
- Limits: the existing list caps (items per list, live items, live text) and
  record caps (fields per record) both apply. Nothing new is unbounded.
- Open choice: a one-line record (`record name: "eggs", price: 3.10`) is new
  syntax; the multi-line `set ... to record` form stays.
- Accept when: mixed shapes fail at check time, every list rule holds, and a
  list-cap stop is not caught by `try`.

## 4. `repeat while`

Looping until something changes, such as asking until an answer is right.

```text
set answer to ""
repeat while answer is not "yes"
    ask for text as answer
end repeat
```

- `repeat while condition` checks the condition before each round and stops
  when it is false. It ends with `end repeat`, so `repeat` stays the one
  word for repeating.
- Each round counts one step, so a loop that never ends stops at the
  one-million step limit with the usual message. A closed answer box stops
  it too.
- Clash: [language-roadmap.md](language-roadmap.md) and
  [ai-generation-rules.md](ai-generation-rules.md) list "no condition loops"
  as advice, not as a decision. Adding this changes that advice. The reason
  for it is that beginners already fake it with `repeat 1000 times` and a
  flag, which is harder to read.
- Reserves: `while`.
- Accept when: the condition is checked before the first round, a false
  condition runs zero rounds, the step limit stops an endless loop and is not
  caught by `try`, and names set inside follow the `repeat` rule (not usable
  after the loop).

## 5. Optional values

A value that may be missing, such as a middle name.

```text
set middle_name to nothing as text
if middle_name is nothing
    show "No middle name."
otherwise
    show middle_name
end if
```

- `nothing as text` (or `as number`) makes a name that holds no value yet
  but has a fixed kind. The only things you can do with it are `is nothing`,
  `is not nothing` and setting it.
- Using it anywhere else, such as `show middle_name` or `length of
  middle_name`, is refused at check time unless the line is inside an `if
  middle_name is not nothing` block. That keeps the guarantee that every
  name used has a value.
- Clash: [data-model.md](data-model.md) proposes "no nothing value" and
  sends missing things to `try`. That is also a proposal. Sajid can keep it,
  in which case this part is dropped and `try` stays the answer.
- Reserves: `nothing`.
- Accept when: every unsafe use fails at check time with a hint to check
  `is not nothing` first, and safe uses inside the check run.

## 6. Modules

Sharing tasks between programs.

```text
use tasks from "money.vilok"
set total to add_tax using 20
```

- `use tasks from "file.vilok"` loads only the `task` definitions from a file
  in the **same folder** as the program. The other file cannot hold steps,
  `allow` lines or its own `use` lines in this slice.
- Paths: one file name, no folders, no `..`, no drive letters, `.vilok`
  only. The runner reads it with the same source budget, before anything
  runs, and shows it on the approval screen once file permissions exist.
- Task names must not clash between files; a clash fails at check time and
  names both files.
- Security: the runner already reads one file the person chose. This adds a
  second read decided by the program, so it must not be reachable from the
  browser playground until the permission work says how it is shown and
  approved. The playground would refuse the line with a clear message.
- Reserves: `use`, `tasks`.
- Accept when: a missing file, a folder path, `..`, a non-`.vilok` file, a
  file with steps and a duplicate task name each fail at check time with
  their own message, and no file outside the program's folder can be read.

## Questions for Sajid

1. Is the order above right?
2. For each part: approve, change the wording, or drop it.
3. `repeat while` and optional values each change an earlier piece of
   advice. Confirm whether to change it.
4. Modules read a second file. Confirm that this waits for the permission
   screen, or allow same-folder task files before it.
