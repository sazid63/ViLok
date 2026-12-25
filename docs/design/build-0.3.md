# Build plan for 0.3

**Approved on 2026-12-26.** Sajid approved questions 1 to 7 in [decisions-needed.md](decisions-needed.md) as recommended, and they're recorded in [decisions.md](../decisions.md#wording-for-vilok-03). This plan is ready to build.

0.3 needs no new dependencies. It changes `src/engine/parser.rs`, `src/engine.rs`, their tests, the examples, the guide and the specification.

## Grammar changes

Added to the 0.2.0 grammar in [specification.md](../specification.md#grammar):

```ebnf
statement  = set | show | ask | if | repeat | note ;
note       = "note" { any word } ;
if         = "if" condition NEWLINE block [ "otherwise" NEWLINE block ] "end" "if" ;
condition  = comparison { "and" comparison }
           | comparison { "or" comparison } ;
comparison = value "is" [ test ] value ;
test       = "not" | "more" "than" | "less" "than" | "at" "least" | "at" "most" ;
expression = part { sign part } ;           (* every sign on a line the same *)
part       = value | "(" expression ")" ;
sign       = "+" | "-" | "*" | "with" ;
number     = [ "-" ] digit { digit } ;
name       = lower { lower | "_" lower } ;   (* lowercase, _ only between letters *)
```

Division (`/`) waits for decimals (questions 8 and 9), because `7 / 2` has no good whole-number answer.

## Rules for the checker

1. **One sign per expression.** `a + b - c` is an error: "Add brackets to show which part comes first, like a + (b - c)." Brackets nest up to the existing 32-level limit. `a + b + c` is allowed.
2. **Maths signs need numbers.** `+ - *` take numbers only. `with` takes any kinds and gives text.
3. **Ordering tests need numbers.** `more than`, `less than`, `at least` and `at most` on text: "Only numbers can be more or less than each other. Use 'is' or 'is not' for text."
4. **`and` and `or` don't mix.** "Use either 'and' or 'or' in one 'if'. Put the other choice in an 'if' inside it."
5. **Full comparisons.** `if age is 13 or 14` fails: "Write the whole check on both sides, like 'age is 13 or age is 14'."
6. **Names.** Lowercase letters with `_` between them. Reserved: `set to is show ask for text number as if otherwise end repeat times not more less than at least most and or with note`. `a` stays usable as a name because it's common and only appears inside `ask` lines.
7. **Negative literals.** `-3` is a number. `- 3` with a space is a sign and needs a value before it.
8. **Notes.** `note` and the rest of the line are skipped. `note` must start the line.

## Run-time behavior

- Numbers stay `i64`. `+`, `-` and `*` use checked maths. Messages: "The result is too large." and "The result is too small." with the usual line and steps completed.
- `ask for a number` accepts a leading `-`. The retry message becomes "Enter a whole number, like 5 or -3."
- `with` joins with one space and shows numbers the way `show` does: `"Total:" with 25` is `Total: 25`.
- Comparisons evaluate left to right and stop early (`and` stops at the first false check). There are no side effects, so this only matters for speed.

## Hints from 0.2 that change

PR #14 added hints for features that 0.3 builds. Remove or reword these:

| 0.2 hint | 0.3 |
| --- | --- |
| "This preview only checks if two things are the same" | Removed. Hint `>` and `>=` toward the words instead |
| "This preview can only add, using '+'" | Only for `/` and `x`: "Use * to multiply." and "Division is coming with decimals." |
| "Add two values at a time" | Removed, replaced by rule 1 |
| "ViLok has no notes yet" | "Write 'note' at the start of a note." |
| "Names can't have spaces. Try 'myname'." | "Try 'my_name'." |
| "Use 'show' to display something" | Unchanged |

## Tests to add

At least one passing and one failing test per rule:

- `set x to 10 - 3` shows 7. `set x to 2 * -3` shows -6. `set x to 1 + 2 + 3` shows 6.
- `set x to 1 + 2 * 3` fails with the bracket hint. `set x to 1 + (2 * 3)` shows 7.
- Overflow both ways, at `i64::MAX` and `i64::MIN`.
- Each comparison word, true and false, including equal edges for `at least` and `at most`.
- `and` and `or` chains, the mixing error and the half-comparison error.
- `show "Total:" with 25` shows `Total: 25`. `show "a" with 1 + 2` fails with the bracket hint.
- `set Price to 1` fails. `set my_name to "x"` works. `set _x to 1`, `set x_ to 1`, `set show to 1` fail.
- `note anything` is skipped, including in blocks. `show 1 note` fails.
- An answer of `-4` to `ask for a number` is accepted.
- Every 0.2 example and test still passes, apart from the ones that use capital or reserved names on purpose.

## Docs to update in the same pull request

- [guide.md](../guide.md): one line each for the comparison words, `and`/`or`, `-` and `*`, `with` and `note`. Rewrite the shopping example's output with `with`. Keep it to one page.
- [specification.md](../specification.md): the new grammar, names and messages.
- [ai-generation-rules.md](ai-generation-rules.md): the 0.3 summary and mistakes table.
- [state.md](../state.md): 0.3 in "Working now".
- Version in `Cargo.toml` only if Sajid says so.

## Suggested split for Copilot

1. Names and notes (rules 6 and 8). Smallest, and it changes the most tests.
2. Maths and brackets (rules 1, 2 and 7).
3. `with` (rule 2).
4. Comparisons and `and`/`or` (rules 3 to 5).

Each fits one pull request and can be reviewed alone.
