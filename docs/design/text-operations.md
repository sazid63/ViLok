# Text operations

**Status: proposal, not decided.** Nothing here is ViLok syntax until Sajid
records a decision in [decisions.md](../decisions.md). No implementation
exists on any branch yet.

## Why this is next

Chore scripts, the first thing ViLok is for, mostly work with names: file
names, answers people type, lines of text. Today a program can store text,
compare it with `is` and join it with `with`, and nothing else. It cannot ask
how long a name is, whether an answer mentions a word, or whether a file name
ends in `.jpg`. The [sketch program](../decisions.md#sketch-program-not-final-wording)
needs "is this a picture", and file commands will need it the day they arrive.

Lists, loops, tasks, records and yes/no values already run in main. Text is
the one everyday kind of value with no operations of its own.

## Proposed first slice

Six forms. Each reads as an English phrase and follows a pattern ViLok
already uses.

```text
ask for text as answer
show "You typed" with length of answer with "letters."

if answer contains "help"
    show "Here is some help."
end if

set photo to "Holiday.JPG"
if lowercase of photo ends with ".jpg"
    show "That is a picture."
end if

if photo starts with "Holiday"
    show "Holiday photo."
end if

show uppercase of "loud"
```

| Form | Kind of result | Where it can go | Reuses |
| --- | --- | --- | --- |
| `length of name` | number | anywhere a number goes | `length of` for lists |
| `uppercase of name` | text | anywhere text goes | `absolute value of` |
| `lowercase of name` | text | anywhere text goes | `absolute value of` |
| `a contains b` | yes/no | `if` conditions and yes/no values | `is more than` |
| `a starts with b` | yes/no | `if` conditions and yes/no values | `is more than` |
| `a ends with b` | yes/no | `if` conditions and yes/no values | `is more than` |

### Exact rules

- Both sides of `contains`, `starts with` and `ends with` must be text.
  A number on either side is a check-time error, as with `is more than`.
- Matching is exact, so capital letters matter, as with `is`. To ignore
  them, use `lowercase of` on both sides. One rule, no second option.
- `length of` counts characters, not bytes: `length of "café"` is 4. A
  character is one Unicode scalar value, which is what Rust's standard
  library counts without a new dependency. Some emoji are made of several
  characters and count as more than one; the guide says so in one line.
- `uppercase of` and `lowercase of` use Rust's standard Unicode case rules.
  The result can be longer than the input (`uppercase of "ß"` is `SS`).
- Every text is contained in itself, and every text contains, starts with
  and ends with `""`.
- The new checks join with `and` and `or` like comparisons, never both in
  one `if`, and `not` works the same way.
- `with` binds loosest, so `length of answer with "letters."` shows
  `5 letters.`, the same as other expressions joined with `with`.

### Limits and resource checks

- Every operation reads its text once, so each costs time in proportion to
  the text's length. Text is already bounded: source literals by the source
  budget, answers by the answer budget, joined text by the joined-text
  budget.
- `uppercase of` and `lowercase of` can grow text. The result is checked
  against the joined-text budget before it is stored, and going over stops
  the run, as joining does today. It is never truncated.
- Each operation counts as part of its step, so the one-million step limit
  still bounds loops that call them.
- No new dependency, no `unsafe`, no file, shell or network access.

### Diagnostics

| Mistake | Proposed message |
| --- | --- |
| `if price contains "5"` with a number | `'contains' works on text. 'price' is a number; use 'text from price' first.` |
| `if name contains` with nothing after | `Add the text to look for, like 'if name contains "a"'.` |
| `if name begins with "A"` | `Write 'starts with', like 'if name starts with "A"'.` |
| `if name has "a"` | `Write 'contains', like 'if name contains "a"'.` |
| `length of 5` | `'length of' works on text or a list. 5 is a number.` |
| `upper case of name` | `Write 'uppercase' as one word.` |

Today `length of "hello"` reports `'"hello"' might have no value here`,
which is wrong. The first slice fixes that message whatever wording Sajid
picks.

### Words that would become reserved

`contains`, `starts`, `ends`, `uppercase` and `lowercase`. Programs that use
one of them as a name would need a new name. `with` and `of` are already in
use.

## Left for a second slice

These need their own decision, because each adds a new idea:

- `words of sentence`: a list of the words, split at spaces. Connects text
  to `for each`. Needs a rule for empty text, since lists cannot be empty.
- `part of name from 1 to 3`: characters by position, starting at 1 like
  list items.
- `name without spaces at the ends`: trimming. The wording is the hard part.
- Replacing text inside text.

## Choices for Sajid

1. Approve the six forms and their wording, or change any of them.
2. Exact matching with `lowercase of` as the one way to ignore capitals,
   or a second set of checks that ignore capitals.
3. Count characters (recommended) or bytes in `length of`.
4. Reserve the five new words.

## Acceptance criteria

The first slice is done when all of these hold:

1. All six forms parse and run in the terminal and in the playground, from
   the shared Rust engine.
2. `check` refuses a number on either side of the three checks, with the
   messages above, before any step runs.
3. `length of` gives the character count for text and still gives the item
   count for lists.
4. Tests cover empty text, text equal to the search, text shorter than the
   search, capital letters, a multi-byte character such as `é`, `ß` growing
   under `uppercase of`, and each check combined with `and`, `or` and `not`.
5. A test sets a small joined-text budget and shows that `uppercase of` on
   long text stops the run with the budget message and stores nothing.
6. A runnable example in `examples/` checks a file-like name with
   `lowercase of` and `ends with`, and `tests/examples.rs` runs it.
7. The guide gains at most two lines, and the specification gains the exact
   rules above.
8. `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`,
   `cargo test --locked` and the web crate checks pass.
