# Text operations

**Status:** both slices were approved on 2026-12-26 and are built; see
[decisions.md](../decisions.md#text-operations-first-slice) and
[the second slice decision](../decisions.md#text-operations-second-slice).
`first` / `last ... letters` was dropped when it was built, because
reserving `first` broke an existing program.

## Why this is next

Chore scripts, the first thing ViLok is for, mostly work with names: file
names, answers people type, lines of text. Today a program can store text,
compare it with `is` and join it with `with`, and nothing else. It cannot ask
how long a name is, whether an answer mentions a word, or whether a file name
ends in `.jpg`. The [sketch program](../decisions.md#sketch-program-not-final-wording)
needs "is this a picture", and file commands will need it the day they arrive.

Lists, loops, tasks, records and yes/no values already run in main. Text is
the one everyday kind of value with no operations of its own.

## First slice (approved and built)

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

Before this slice, `length of "hello"` reported `'"hello"' might have no
value here`. It now counts the letters.

### Reserved words

`contains`, `starts`, `ends`, `uppercase` and `lowercase` are reserved.
Programs that used one of them as a name need a new name. `with` and `of` are already in
use.

## Second slice: proposal for Sajid

**Built as approved, without `first` / `last ... letters`.** Sajid asked for trimming, replacing, splitting, joining, safe substrings and
text equality. Each form below was checked against the current grammar; the
notes say where an obvious wording would clash and why another was picked.
None of it is built.

```text
ask for text as answer
set answer to trimmed answer

set story to "the cat sat on the cat mat"
replace every "cat" with "dog" in story

set row to "milk,bread,eggs"
set items to split row at ","
set words to split story at spaces

show items joined by ", "
show first 3 letters of answer
show last 2 letters of answer
show letters 2 through 4 of answer
show letter 1 of answer
```

| Form | Result | Kind of line |
| --- | --- | --- |
| `trimmed name` | text without spaces, tabs or line breaks at either end | expression |
| `replace every "a" with "b" in name` | changes the text stored in `name` | statement |
| `split name at ","` | a list of text | expression |
| `split name at spaces` | a list of the words | expression |
| `list joined by ", "` | text | expression |
| `letter 3 of name` | one character, as text | expression |
| `letters 2 through 4 of name` | characters 2, 3 and 4, as text | expression |
| `first 3 letters of name`, `last 3 letters of name` | text | expression |

### Why these words

- **`trimmed name`** reads as "the trimmed name". `trim name` would start
  like a command, and `trim of name` is not English.
- **`replace every ... with ... in ...`** starts with `replace`, like the list
  command `replace item 1 of fruits with "pear"`. The word `every` tells the
  checker which one it is, and tells the reader that all matches change.
  It is a statement because it changes the stored text, like `add` changes a
  list.
- **`split ... at ...`** avoids `words of sentence`: reserving `words` would
  break many programs, and `list of words` is already a one-item list.
- **`joined by`** avoids `join fruits with ", "`, because `with` already
  joins values with a space.
- **`through`** avoids `letters 2 to 4 of name`, because `to` already ends the
  name in `set ... to` and `add ... to`, so `add letters 2 to 4 of name to
  list` would read two ways.
- **Text equality** stays `is` and `is not`. They are exact today. A second
  way such as `is the same text as` would break the "one way to say each
  thing" rule. To ignore capital letters, use `lowercase of` on both sides.

### Exact rules

- **Characters.** Positions and counts use Unicode characters (scalar
  values), the same as `length of`. Positions start at 1, like list items.
  `letters 2 through 4` includes both ends.
- **No hidden changes.** ViLok never normalises Unicode, so `é` typed as one
  character and `é` typed as `e` plus an accent are different text, and `is`
  says so. The guide says this in one line.
- **Spaces.** `trimmed` and `split ... at spaces` use Unicode white space
  (Rust's `char::is_whitespace`). `split ... at spaces` skips runs of spaces,
  so `"a  b"` gives two words.
- **Empty text.** `trimmed ""` is `""`. `replace every "x" with "y" in name`
  on empty text changes nothing. `split "a,,b" at ","` gives `a`, `""`, `b`.
- **Lists cannot be empty.** `split "" at spaces` finds no words. That is a
  run-time failure, "This text has no words, so there is no list to make.",
  which a `try` can catch.
- **Bad searches.** Replacing or splitting at `""` is refused: at check time
  for a literal ("Look for at least one character."), at run time otherwise,
  and a `try` can catch the run-time case.
- **Out of range.** `letter 9 of "Maya"` fails at run time: "This text has 4
  letters, so there is no letter 9." A position that is 0, negative or not
  whole fails like a bad item number. `try` can catch all of these.
  `letters 4 through 2` is refused the same way. `first 0 letters` is `""`;
  asking for more letters than the text has is an error, never a shorter
  result.
- **Kinds.** Text forms take text, and a number is a check-time error that
  suggests `text from`. `joined by` takes a list of text or numbers and
  writes numbers the way `show` does. A list of yes/no values is refused.
- **Order.** A `replace every` pass reads the text once from left to right
  and does not look again at text it has just put in, so
  `replace every "a" with "aa"` doubles each `a` once.

### Limits

- Every form reads its input once. Time grows with the length of the text.
- `replace every`, `joined by` and the letter forms build their result piece
  by piece and stop with the joined-text budget message before they grow past
  it. Nothing is truncated and the old value stays unchanged.
- `split` stops at the list limits (10,000 items in one list, 50,000 live
  items and 1 MiB of list text per run).
- Budget and limit stops always end the run; `try` cannot catch them. Each
  line counts as one step.
- Positions use checked whole numbers, so a huge position is an error, not a
  wrap-around.
- No new dependency, no `unsafe`, no file, shell or network access.

### New reserved words

`trimmed`, `every`, `split`, `spaces`, `joined`, `letter`, `letters`,
`first`, `last` and `through`. `first` and `last` are common names, so the
alternative is `letters 1 through 3 of name` only, with no `first` / `last`
forms.

## Choices for Sajid

1. Approve each of the eight forms, or change its wording.
2. Keep `first` / `last ... letters` (reserves two common words) or drop them.
3. Confirm that text equality stays `is` / `is not`, exact, with no Unicode
   normalisation.
4. Confirm that out-of-range positions and splitting into no words are
   catchable failures, and that budget stops are not.

## Acceptance criteria for the second slice

1. Each approved form runs in the terminal and the playground from the shared
   Rust engine, and works inside `if`, `for each`, `try`, tasks, list items and
   record fields where its kind fits.
2. Each error above has a test with its exact message, and each run-time
   failure has a test inside `try`.
3. Tests cover empty text, a separator at both ends, two separators in a row,
   multi-byte characters, combining accents, a position equal to the length,
   one past it, 0, negative and not whole.
4. A small joined-text budget stops `replace every`, `joined by` and `letters`
   with the budget message, and the target keeps its old value.
5. A small list budget stops `split` with the list message.
6. The guide gains at most three lines and the specification gains the exact
   rules.
7. `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`,
   `cargo test --locked` and the web crate checks pass.

## Acceptance criteria for the first slice (met)

1. All six forms parse and run in the terminal and in the playground.
2. `check` refuses a number or a list on either side of the three checks.
3. `length of` counts characters for text and items for lists.
4. Tests cover empty text, equal text, longer search text, capital letters,
   `é`, `ß` growing under `uppercase of`, and `and`, `or` and `not`.
5. A small joined-text budget stops `uppercase of` with the budget message,
   and `try` does not catch it.
6. `examples/text-tidy.vilok` uses the forms with loops, tasks, records and
   `try`, and `tests/examples.rs` runs it.
