# Contextual completion candidates (proposal #460)

**Status:** isolated proposal only (`src/contextual_completion_prototype.rs` and
`tests/contextual_completion_prototype.rs`). Not part of `src/lib.rs`, the CLI,
the language server or the playground. It adds no syntax, permissions or
dependencies, and never edits source. It is separate from symbol reference and
rename (#278) and search (#267).

## Model

`complete(source, offset, symbols, limits)` takes UTF-8 source, a byte offset and
the names visible at the cursor (kind, and whether the name is read-only). The
caller supplies those names because unfinished source does not pass the checker.

It returns:

- `context`: `Statement` (can be continued), `Invalid` (cannot), `Comment`,
  `Text` (inside or touching quotes) or `Unsupported` (not modelled, so no
  judgement).
- `candidates`: word, kind, plain-English explanation and the span it replaces.
- `accepts`: what may be typed that no candidate can stand for (a new name, a
  number, quoted text).
- `can_end`: the words before the cursor already form a whole statement.
- `truncated` and `work`.

A span is a half-open UTF-8 byte range in the original source, as in
[source spans](source-spans.md). It covers the whole word at the cursor, also
the part after the cursor, and is empty when no word is there. It always falls on
character boundaries, never includes a line ending and starts after a leading
byte order mark. The type is declared here instead of importing the #274
prototype, so that each prototype stays a standalone module.

Only three things are read: the current line up to the word at the cursor, the
first words of earlier lines (to know which blocks are open) and the supplied
names. Text after the word at the cursor is ignored.

## Covered grammar

Only wording recorded as approved in [decisions](../decisions.md) or taught as
core in [the guide](../guide.md) is offered:

- `set`, `keep`, `as number`, `as text`, `list of`, `length of`, `item N of`,
  `round ... to N places`, `with`, and one of `+ - * /` per line
- `show`, `ask for text as`, `ask for a number as`
- `add ... to`, `remove item N from`, `replace item N of ... with`
- `if`, `repeat while`, `repeat until` with `is`, `is not`, `is more than`,
  `is less than`, `is at least`, `is at most`, `contains`, `starts with`,
  `ends with`, `and`, `or`
- `repeat N times`, `repeat each ... from ... to` (also `down to` and `by`),
  `for each ... in`
- `try`, `otherwise`, `end`, `break`, `continue` where the open blocks allow it,
  and `note`

The test `every_offered_statement_passes_the_real_checker` follows every
candidate for up to nine words and gives each finished line to `engine::check`.

## Order

Supplied names come first, sorted by name, then words in a fixed grammar order.
The result does not depend on the order of the supplied names. There is no
scoring by frequency or spelling distance. Matching is an exact prefix match.

## Limits and failures

| Limit | Default |
| --- | --- |
| `max_source_bytes` | 65536 |
| `max_symbols` | 512 |
| `max_name_bytes` | 128 |
| `max_depth` (open blocks) | 32 |
| `max_work` | 100000 |
| `max_candidates` | 50 |

Each ceiling is inclusive. One unit of work is one supplied name, one earlier
line, one word of the current line or one possible candidate.

Reaching `max_candidates` keeps the first matches and sets `truncated`. Every
other limit, a bad offset (past the end, inside a character, or between CR and
LF), a duplicate name and a name ViLok would refuse return an error with no
partial result.

## Complexity

For source of `B` bytes, `S` supplied names and a current line of `W` words, time
is `O(B + S log S + W * S)` and memory is `O(S + W + depth + candidates)`. The
`W * S` term is the scan for a list of a fitting kind at each value.

## Limitations

- Not offered: brackets, tasks, records, tables, dictionaries, sets, queues,
  tuples, fixed and nested collections, BigDecimal, library calls, the later
  text operations and every unapproved candidate form. Inside a record or table
  block, and after a bracket, the context is `Unsupported`.
- Other unmodelled forms on an ordinary line are reported as `Invalid`, so that
  result means "not in the covered grammar", not "the checker would refuse it".
- Earlier lines are not checked. Their block words are only paired up.
- `end` is offered even when a matching closer already follows the cursor.
- Typed numbers are checked for being whole where a count or position is needed,
  but not for their range.
- The reserved word list is copied from the parser, which does not export it.
- Multi-word forms are offered one word at a time.
