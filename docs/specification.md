# ViLok language specification

This describes what the interpreter in this repository actually does today, checked against `src/engine.rs` and `src/engine/parser.rs` on 2026-12-26. Proposed features remain in [design/README.md](design/README.md). The workspace package version stays 0.2.0 until Sajid approves a release number.

Each section starts with the plain version. "Exact rules" are for people building or testing the interpreter.

## Programs and lines

A program is a UTF-8 text file ending in `.vilok`. It has one command per line, read from top to bottom. Blank lines are skipped. Spaces and tabs at the start of a line (indentation) don't change anything; they only help people read blocks. A line starting with `note` is a note and is skipped.

Exact rules:

- A byte order mark at the start is ignored. Windows (CRLF) and Unix (LF) line endings both work.
- A line is trimmed of whitespace. If it is empty, or equal to `note`, or starts with `note` followed by whitespace, the whole line is skipped before tokenizing. Line numbers still count skipped lines.
- Other lines are split into words at whitespace. Text in double quotes counts as one word and may be followed by whitespace, `)`, a list comma, or the end of the line. Parentheses `(` and `)` and list commas are separate words with or without spaces around them.
- Commands must be lowercase and spelled exactly. `Show` is an error.
- `note` must start the line. An inline `note`, or a line starting with `#`, is an error: "Write 'note' at the start of a note."

## Statements

There are ten commands.

| Command | Form | What it does |
| --- | --- | --- |
| set | `set price to 20` | Stores a value under a name, replacing any old value |
| show | `show price` | Prints the value on its own line |
| ask | `ask for text as name` or `ask for a number as age` | Asks the person and stores the answer |
| if | `if age is 18` ... `otherwise` ... `end if` | Runs one of two blocks |
| repeat | `repeat 3 times` ... `end repeat` | Runs a block a number of times |
| try | `try` ... `otherwise` ... `end try` | Runs a block, and runs the other block if a step fails |
| add | `add "orange" to fruits` | Adds an item to the end of a list |
| remove | `remove item 2 from fruits` | Removes a list item by its number |
| replace | `replace item 1 of fruits with "pear"` | Replaces a list item |
| note | `note anything` | Skips the rest of the line |

## Grammar

EBNF is a compact way to write grammar rules. `{ x }` means "zero or more x", `[ x ]` means "x is optional", and `|` means "or".

```ebnf
program    = { line } ;
line       = blank | note | statement ;
statement  = set | show | ask | if | repeat | try | add | remove | replace | text_replace ;
set        = "set" name "to" expression ;
show       = "show" expression ;
ask        = "ask" "for" "text" "as" name
           | "ask" "for" "a" "number" "as" name ;
if         = "if" condition NEWLINE block
             [ "otherwise" NEWLINE block ] "end" "if" ;
repeat     = "repeat" value "times" NEWLINE block "end" "repeat" ;
try        = "try" NEWLINE block "otherwise" NEWLINE block "end" "try" ;
length     = "length" "of" ( list_name | part ) ; (* a list name counts items; text counts characters *)
case       = ( "uppercase" | "lowercase" ) "of" part | "trimmed" part ;
split      = "split" part "at" ( part | "spaces" ) ;
joined     = list_name "joined" "by" part ;
letters    = "letter" part "of" part | "letters" part "through" part "of" part ;
text_replace = "replace" "every" expression "with" expression "in" name ;
item       = "item" item_index "of" name ;
item_index = number | name ;
add        = "add" expression "to" name ;
remove     = "remove" "item" item_index "from" name ;
replace    = "replace" "item" item_index "of" name "with" expression ;
note       = "note" [ any words on the same line ] ;
block      = { line } ;
condition  = comparison { "and" comparison }
           | comparison { "or" comparison } ;
comparison = expression "is" [ test ] expression
           | expression ( "contains" | "starts" "with" | "ends" "with" ) expression ;
test       = "not" | "more" "than" | "less" "than"
           | "at" "least" | "at" "most" ;
expression = list_literal | part { sign part } ; (* every sign on a line is the same *)
part       = value | "(" expression ")" ;
list_literal = "list" "of" scalar { "," scalar } ;
sign       = "+" | "-" | "*" | "with" ;
value      = number | text | name | length | case | split | joined | letters | item ;
scalar     = number | text | name ;
number     = [ "-" ] digit { digit } ;
text       = '"' { character except '"' and control characters } '"' ;
name       = lower { lower | "_" lower } ;
lower      = "a" .. "z" ;
digit      = "0" .. "9" ;
```

Exact decimals and `/` are implemented. `round expression to places` is available on the right of `set` and in `show`.

## Values

There are three kinds of value.

- **Numbers**: signed whole numbers and exact base-ten decimals. Whole numbers keep the existing range from -9223372036854775808 to 9223372036854775807. A minus touching the digits makes a negative number: `-3`. `- 3` with a space fails. Literals use up to 18 decimal places and the storage is canonical: `1`, `1.0` and `1.00` display as `1`.
- **Text**: any characters between straight double quotes, on one line, with no double quote or control character (such as a tab) inside. `""` is empty text.
- **Lists**: bounded, ordered collections of one kind of text or number. List literals need at least one item: `set fruits to list of "apple", "banana"`. Nested lists are not allowed.

A name holds one kind for the whole program: once a number, always a number, text, or a particular list kind. `with` joins displayed values into text. `+`, `-` and `*` work only on numbers. Lists cannot be compared or copied to another name.

## Names

A name uses lowercase English letters A to Z, with `_` allowed only between letters: not at the start or end, and never two in a row. `a` is a valid name. Names with capital letters, digits or spaces are refused.

These words are reserved and cannot be names: `set`, `to`, `is`, `show`, `ask`, `for`, `text`, `number`, `as`, `if`, `otherwise`, `end`, `repeat`, `times`, `try`, `contains`, `starts`, `ends`, `uppercase`, `lowercase`, `trimmed`, `every`, `split`, `spaces`, `joined`, `letter`, `letters`, `through`, `not`, `more`, `less`, `than`, `at`, `least`, `most`, `and`, `or`, `with`, `note`, `list`, `length`, `item`, `of`, `add`, `remove`, `replace`, `round`, `places`. (`a` is not reserved; it only has a job inside `ask` lines.)

Setting or asking for a name with a different kind from before is an error: "'price' cannot switch between text and numbers. Use a different name."

## Expressions

An expression is one value, or parts joined by signs. Every sign on one line must be the same. Chains are read left to right: `1 + 2 + 3` is 6, `10 - 3 - 2` is 5, and `2 * 3 * 4` is 24.

To use different signs in one expression, add brackets to say which part comes first: `price + (price * tax)` or `1 + (2 * 3)`. Without brackets, mixed signs fail with "Add brackets to show which part comes first, like a + (b - c)." Brackets can nest up to 32 levels. Empty brackets, a missing bracket, or a stray `)` are errors.

`+`, `-`, `*` and `/` take numbers only. Using text with them fails: "Only numbers can be used with +, -, or *. Use 'with' to join text." `x` is refused with "Use * to multiply."

`with` joins any values into Text with one ASCII space between each part. Numbers are written the same way `show` writes them: `show "Total:" with 25` prints `Total: 25`, and `"a" with "b" with 3` gives `a b 3`. `with` in `set` stores text.

`length of fruits` returns a number. `item 1 of fruits` reads the first item; item numbers start at **1**. An item number must be a positive whole number. A missing item is a run-time error naming the requested number and list length; indexes never wrap.

`add` appends one item. `remove item N from list` removes that position and shifts later items down. `replace item N of list with value` updates one existing position. The new value must have the list's existing kind. Each update is checked before changing the list. Duplicates are allowed, order is preserved, and `show fruits` displays text items joined by comma and space without quotes.

Lists are not copied by assignment: `set other to fruits` is rejected. Create a separate list with another `list of` literal. This avoids hidden shared mutation while list values are being introduced. The initial syntax does not include empty-list construction, insertion at a position, list equality or list iteration; see [bounded-lists.md](design/bounded-lists.md).

Arithmetic uses checked exact decimals while running. Addition, subtraction and multiplication are exact; division rounds only the result to at most ten places, with ties away from zero. Rounding uses `round expression to 2 places`, with 0 to 18 places. Overflow and division by zero stop the run with the usual line and steps-completed diagnostic. Checking a program does not execute arithmetic.

## Text

`length of`, `uppercase of`, `lowercase of`, `trimmed`, `split`, `joined by` and the `letter` forms work on text, `contains`, `starts with` and `ends with` check text, and `replace every` changes it.

Exact rules:

- `length of name` counts items when `name` is a list. Otherwise the value after `of` must be text, and `length of` counts its characters (Unicode scalar values), not bytes: `length of "café"` is 4 and `length of ""` is 0. Some emoji are made of several characters and count as more than one. A number fails: "'length of' works on text or a list. 5 is a number."
- `uppercase of` and `lowercase of` take text and use Rust's standard Unicode case rules. The result can be longer than the input: `uppercase of "straße"` is `STRASSE`. The result is built one character at a time and stops the run with "The changed text is too large. Use shorter text." before it passes the joined-text budget. It is never cut short, and `try` cannot catch this stop.
- These three forms apply to the one part after `of`. To change joined text, use brackets: `uppercase of (first_name with last_name)`.
- `a contains b`, `a starts with b` and `a ends with b` are checks. Both sides must be text; a number or list fails at check time: "'contains' works on text. 'price' is a number; use 'text from price' first."
- Matching is exact and case-sensitive, like `is`. Every text contains, starts with and ends with `""`, and every text contains itself. ViLok does not normalise Unicode, so an accent typed as a separate character is different text.
- The checks join with `and` or `or` (never both), work after `not`, and make yes/no values: `set is_picture to name ends with ".png"`. One check holds one comparison word: `a contains b is c` fails with "Compare two values in one check. Join checks with 'and' or 'or'."
- `trimmed x` removes Unicode white space (Rust's `char::is_whitespace`) from both ends of text. `trimmed ""` is `""`.
- `replace every old with new in name` is a command. `name` must already hold text. It replaces every match from left to right in one pass and never looks again at text it has just put in, so `replace every "a" with "aa"` doubles each `a` once. An empty `old` fails: at check time for a literal, and at run time otherwise, where `try` can catch it. The result is built piece by piece and stops the run with the joined-text budget message before it grows past the budget; the name keeps its old text.
- `split x at separator` makes a list of text. Empty pieces between separators are kept: `split ",a,,b," at ","` has 5 items. `split x at spaces` splits at runs of Unicode white space and skips empty pieces. Lists cannot be empty, so text with no words fails at run time with "This text has no words, so there is no list to make.", which `try` can catch. An empty separator fails the same way as an empty `old`. The list caps apply and stop the run.
- `list joined by separator` makes text from a list of text or numbers, writing numbers the way `show` does. A yes/no list is refused. The joined-text budget stops the run.
- `letter n of x` and `letters a through b of x` count characters from 1 and include both ends. A position that is 0, negative or not whole, past the end, or a backwards range (`letters 4 through 2`) fails at run time with a plain message, such as "This text has 4 letters, so there is no letter 9.", and `try` can catch it. Use `through`, never `to`: `letters 2 to 4` fails with a hint.
- Text equality is `is` and `is not`. Both are exact and compare characters as stored, with no Unicode normalisation.
- Slips get a hint: `begins with` suggests `starts with`, `has` suggests `contains`, and `upper case of` suggests `uppercase`.
- Each form runs as part of its line's step, and its time grows with the length of the text.

## Input

`ask` prints the name followed by a colon, like `age: `, and waits for a line.

- **Text:** the whole line is kept, including spaces at either end. An empty line is accepted as empty text. A line with control characters is refused with "Enter plain text without control characters." and asked again.
- **A number:** spaces at either end are ignored. A leading `-` is accepted. Whole numbers and decimals such as `-4` and `2.50` are accepted. An invalid or out-of-range answer gets "Enter a number, like 5, -3 or 2.50." and is asked again.
- If input ends (the person closes it), the run stops with an error.

There is no separate prompt text, so programs `show` a question first.

## Output

`show` prints the value and a new line. Text is printed without its quotes. Numbers print in base ten with no leading zeros. A list prints its items joined by comma and space. `with` joins values into text before `show` prints it.

## Conditions

`if` compares two values, then runs the first block when the check is true and the `otherwise` block (if any) when it is false.

- `is` and `is not` work on two numbers or two pieces of text. Comparison is exact and type-matched: `"A"` is not `"a"`, and comparing a number with text fails: "Compare two numbers or two pieces of text. Check the quotes."
- Lists cannot be compared.
- `is more than`, `is less than`, `is at least` and `is at most` work on numbers only. Using text fails: "Only numbers can be more or less than each other. Use 'is' or 'is not' for text."
- `and` joins two or more complete comparisons: `if age is at least 13 and age is at most 19`. `or` does the same. `and` stops at the first false comparison and `or` at the first true one. Never mix `and` and `or` in one `if`: "Use either 'and' or 'or' in one 'if'. Put the other choice in an 'if' inside it."
- Each side of `and` or `or` must be a full comparison. `if age is 13 or 14` fails: "Write the whole check on both sides, like 'age is 13 or age is 14'."
- Symbol comparisons such as `>` or `>=` fail with the comparison words as a hint. `=` and `==` suggest `is`. A comparison compares single values, not arithmetic expressions; store the arithmetic on a line first.

## Repetition

`repeat n times` reads the count once, when the loop starts. Changing the name inside the loop doesn't change how many times it runs. A count of 0 skips the block. A negative count stops the run: "The repeat count cannot be negative. Use 0 or a positive number." Text as the count is refused by the checker.

## Blocks

`if` closes with `end if`, `repeat` with `end repeat` and `try` with `end try`, each on its own line. `otherwise` belongs to the nearest open `if` or `try` and may appear only once in it. Blocks can nest up to 32 levels.

## When a name can be used

The checker makes sure every name has a value before it's used, on every possible path:

- After `set` or `ask`, the name can be used on later lines.
- A name first set inside an `if` can be used after `end if` only if both paths set it, to the same kind.
- A name first set inside `repeat` can't be used after `end repeat`, because the loop might run zero times.
- The `otherwise` steps of a `try` can use only names set before `try`, because the `try` steps may stop at any line. A name first set inside a `try` can be used after `end try` only if both the `try` steps and the `otherwise` steps set it, to the same kind.

## Errors

ViLok works in two stages.

1. **Check.** The whole program is checked before anything runs. The first problem stops it with `Line 4: <what to fix> No steps ran.` `vilok check` does only this stage.
2. **Run.** If a step fails while running, ViLok stops with `Line 6: <what went wrong> Steps completed: 12.`

A step that fails inside `try` doesn't stop the run when the failure comes from the program's data. See [Handling a failure](#handling-a-failure).

Messages go to the error output and the program exits with code 1. Common slips get a specific hint, such as "Use 'otherwise' in place of 'else'." or "Write 'note' at the start of a note."

## Handling a failure

`try` runs its steps. If one fails with a data failure, the rest of the `try` steps are skipped, the `otherwise` steps run once, and the program carries on after `end try`. Nothing is shown for the caught failure; the `otherwise` steps are the message.

Exact rules:

- `try` stands alone on its line. `otherwise` and `end try` are required. Both blocks need at least one step that isn't a note: "Put the steps to try between 'try' and 'otherwise'." and "Add at least one step after 'otherwise', like 'show "That did not work."', so a failure is never silent."
- Data failures that `try` catches: dividing by zero, a remainder after dividing by zero, a result too large or too small, an item number that is missing, 0, negative or not whole, `number from` text that isn't a number, a repeat count that is negative or not whole, and `round` past the number range.
- These always stop the run, inside `try` or not: the step limit, the output, answer and joined-text budgets, running out of memory, a closed answer box, a failed write, list and record size caps, task call depth and task value limits, and the 64-byte limit on `number from` text.
- A failed step leaves its target unchanged. Steps that finished earlier stay done.
- A failure in the `otherwise` steps goes to the next `try` outside, or stops the run. A failure inside a task call is caught by a `try` around the call, and the caller's values are kept.
- `try` blocks nest with every other block and count toward the 32-block limit.

## Limits

These are temporary implementation limits, not language rules (see docs/state.md):

| Limit | Value |
| --- | --- |
| Smallest number | -9223372036854775808 |
| Largest number | 9223372036854775807 |
| Nested blocks | 32 |
| Nested brackets | 32 |
| Steps per run | 1,000,000. Each statement counts one, and each extra loop round counts one |
| Text | one line, no `"` or control character inside |
| Items per list | 10,000 |
| Live items across lists in one run | 50,000 |
| Live text in lists in one run | 1 MiB |
| Text built by `with`, `uppercase of`, `lowercase of`, `replace every` or `joined by` | the host joined-text budget |

## Terminal commands

`vilok demo` runs the built-in quiz. `vilok check file.vilok` checks without running. `vilok run file.vilok` checks, then runs. A program can't read files, reach the internet, read secrets or run other programs. Only the file named on the command line is read.

## Intended or accidental

| Behavior | Status |
| --- | --- |
| Check everything before running | Intended (decided) |
| A name keeps one kind; `with` joins values as text | Intended (decided) |
| Ask again on a bad number | Intended (decided) |
| Prompt shows the name | Intended for now (the guide says to choose clear names) |
| One sign per expression; brackets for mixed signs | Intended (decided) |
| Words for comparisons; `and`/`or` never mixed | Intended (decided) |
| Lowercase names; command and joining words reserved | Intended (decided) |
| A name set to different kinds on two `if` paths is unusable after `end if` | Accidental, rare |
| No list iteration, functions, file commands or windows | Not built yet |

## Candidate list processing expressions

The following forms are implemented for review:

```ebnf
derived_list = "copy" "of" list_name
             | "reverse" list_name
             | "combine" list_name "with" list_name
             | "sorted" list_name
             | "unique" list_name
             | "items" number "through" number "of" list_name ;
search       = ("position" "of" expression "in" list_name)
             | ("count" expression "in" list_name) ;
summary      = ("sum" | "minimum" | "maximum" | "average") "of" list_name ;
```

Derived lists are separate values. Search and count require exact kind matches.
Position is one-based and returns `0` for no match. Sorting uses exact text or
number ordering. Unique values retain first occurrence order. Range bounds are
inclusive and must exist. Numeric summaries require a text-free numeric list.
These operations use existing list, text and step budgets. Optional values,
collection task calls and module resolution remain partial or proposed.

## Candidate repeat-while, constants and composed tasks

```ebnf
constant      = "keep" name ("as" scalar_type)? "to" expression ;
repeat_while  = "repeat" "while" condition NEWLINE block "end" "repeat" ;
procedure_call = "do" name [ "using" expression { "," expression } ] ;
```

`keep` requires a new name and makes later assignment or mutation an error.
A repeat-while condition is evaluated before every round and must be a yes/no
value or full comparison. The existing one-million-step limit terminates a
non-progressing loop. Task calls may compose acyclic tasks; direct and indirect
cycles are rejected at check time. Procedures end without `give back` and run
through `do`; they have private frames and cannot change caller names.

## Candidate control and collection checks

The following grammar is implemented for maintainer review but is not yet a
decided language rule:

```ebnf
range      = "repeat" "each" name "from" expression ("to" expression |
             "down" "to" expression) ["by" expression] NEWLINE
             block "end" "repeat" ;
break      = "break" ;
continue   = "continue" ;
membership = expression "is" "in" name ;
```

Range bounds and steps are evaluated when the loop starts. Start, end and step
must be whole numbers; a step must be positive. `break` and `continue` affect
the nearest `repeat`, range or `for each` loop. `value is in list` compares one
value with one list item using exact equality. `"field" is in record` checks
record field names exactly. Both can be negated with `not`.

Outside a loop, `break` and `continue` are check-time errors. Range overflow,
invalid steps and range arithmetic failures follow existing checked-number and
step-limit rules. The one-million-step limit, 32-block limit and collection
caps are unchanged. See [the implementation candidate](design/control-and-membership.md).
