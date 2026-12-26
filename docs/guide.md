# ViLok in one page

Save your program as plain UTF-8 text with a name like `hello.vilok`. Write one command per line. Use lowercase commands and straight double quotes. Blank lines are fine. A line starting with `note` is a note; ViLok skips it.

```text
show "What is your name?"
ask for text as name
show "Hello!" with name
```

`with` joins text and values into one piece of text with a space between each part: `"Hello!" with name` shows `Hello! Sam`. Quotes tell ViLok to show the exact words inside them. Without quotes, `name` means the answer you stored. The prompt uses the name you choose, so choose something clear.

## Keep a running total

```text
set total to 0
repeat 3 times
    ask for a number as price
    set total to total + price
end repeat
show "Total:" with total
```

`set` stores a value or replaces it. The right side uses the previous value. You can also store text with `set color to "blue"`. Keep each name either text or a number; names are lowercase letters with `_` between words, like `item_price`. A number prompt asks again until it gets a whole number, including negative numbers like `-3`.

Numbers can be signed whole numbers or exact decimals. Use `+`, `-`, `*` and `/` with spaces around the sign. Chain the same sign: `total + price + tax`. To mix signs, add brackets: `price + (price * tax)`. Division rounds longer results to ten decimal places. Use `round (total / 3) to 2 places` for explicit rounding. Ties round away from zero.

Use a number or a stored count after `repeat`. ViLok reads the count once. A zero count skips the block, so set any running total before the repeat starts.

## Make a choice

```text
if total is 0
    show "Nothing to pay."
otherwise
    show "Please pay at the counter."
end if
```

Compare with `is`, `is not`, `is more than`, `is less than`, `is at least` or `is at most`. The four ordering words work on numbers only; `is` and `is not` compare two numbers or two pieces of text, and capitalization matters. Join whole checks with `and` or with `or`, never both in one `if`: `if age is at least 13 and age is at most 19`. Leave out `otherwise` and its lines if you only need the first choice. Indent to help readers. Always write the closing words.

## Keep a list

```text
set groceries to list of "milk", "bread", "eggs"
show "Items:" with length of groceries
show item 1 of groceries
add "apples" to groceries
replace item 2 of groceries with "wholegrain bread"
remove item 3 from groceries
show groceries
```

`list of` makes a list of text or numbers, all one kind. Item numbers start at 1. `add` puts an item at the end; `remove` and `replace` use an existing item number. A missing item is an error. A list literal needs an item; lists cannot be nested, compared or copied to another name yet, and `for each` has not been added.

## Work with text

```text
ask for text as photo
show "Letters:" with length of photo
if lowercase of photo ends with ".jpg"
    show uppercase of photo with "is a picture."
end if
```

`length of` counts the letters in text (or the items in a list). Check text with `contains`, `starts with` and `ends with`; capital letters matter, so use `lowercase of` or `uppercase of` on both sides to ignore them. Accented letters count as one letter each.

Tidy and take apart text the same way: `trimmed answer` drops spaces at both ends, `replace every "cat" with "dog" in story` changes all matches, `split row at ","` and `split sentence at spaces` make a list, `words joined by ", "` makes text again, and `letter 1 of name` or `letters 2 through 4 of name` pick letters, counting from 1. A letter number past the end is an error, and `try` can catch it.

## Skip a failed step

```text
set people to 0
try
    set share to 30 / people
    show "Each person pays" with share
otherwise
    show "Nobody to split with."
end try
```

If a step inside `try` fails, such as dividing by zero or asking for a missing item, ViLok skips the rest of the `try` steps and runs the `otherwise` steps. Steps that already ran stay done. `otherwise` is required, so a failure is never silent. Running out of steps or output, or a closed answer box, still stops the program.

A candidate `error message` value is available only inside `otherwise`:

```text
try
    set amount to number from answer
otherwise
    show error message
end try
```

## Change the quiz

Open `examples/quiz.vilok`. Change the question to `What is 6 + 6?`, the expected answer to `12`, and the hint to `The answer is 12.` Save the file. From the repository folder, run `cargo run -- run examples/quiz.vilok`.

Type `12` to see `Correct!`. Run it again and type `10` to see the hint. Try `examples/discount.vilok` to see a note, `*`, `-`, comparisons and `with`.

## Check your work

Run `vilok check hello.vilok`, then `vilok run hello.vilok`. From source, use `cargo run --` in place of `vilok`.

This preview supports only the commands above. Names use lowercase English letters with `_` only between letters; the named words (`set`, `to`, `is`, `show`, `ask`, `for`, `text`, `number`, `as`, `if`, `otherwise`, `end`, `repeat`, `times`, `try`, `contains`, `starts`, `ends`, `uppercase`, `lowercase`, `trimmed`, `every`, `split`, `spaces`, `joined`, `letter`, `letters`, `through`, `not`, `more`, `less`, `than`, `at`, `least`, `most`, `and`, `or`, `with`, `note`) are reserved. Text fits on one line without double quotes inside it. A program can nest 32 blocks and 32 brackets and run up to one million steps.

## Candidate control and membership syntax

The following executable syntax is a proposal waiting for maintainer approval:

```text
repeat each place from 1 to 5
    if place is 2
        continue
    end if
    show place
    if place is 4
        break
    end if
end repeat

set names to list of "Maya", "Asha"
if "Maya" is in names
    show "Found Maya"
end if
```

Ranges count upward by default and accept `down to` or a positive `by` step.
`continue` skips the rest of the current loop round. `break` leaves the nearest
loop. Both are errors outside a loop. See
[the implementation candidate](design/control-and-membership.md).

## Candidate list processing

The following derived-list forms are executable proposals, not approved syntax:

```text
set prices to list of 12.5, 30, 8.25
set location to position of 30 in prices
set matches to count 30 in prices
set selected to items 1 through 2 of prices
set ordered to sorted prices
show sum of prices
show minimum of prices
show maximum of prices
show average of prices
```

`position` returns `0` when no item matches. Item positions start at `1`, so
`0` is outside the list and is always missing for this operation. Copies,
reverse, combine, sort and unique operations make separate bounded lists.
Text and numeric kinds cannot be mixed. See
[the list-processing candidate](design/data-processing.md).

## Candidate repeat-while, constants and task composition

```text
keep limit to 5
set turn to 0
repeat while turn is less than limit
    set turn to turn + 1
    show turn
end repeat
```

`keep` creates a name that cannot be reassigned or mutated. `repeat while`
checks a full comparison or yes/no value before each round. `break` and
`continue` keep their nearest-loop behavior. See
[the control composition candidate](design/control-composition.md).

As another candidate, `repeat until` runs the body, then checks a full
comparison or yes/no value:

```text
set balance to 3
repeat until balance is 0
    set balance to balance - 1
end repeat
```

An executable candidate for additional choices is `otherwise if`:

```text
if age is more than 65
    show "Senior"
otherwise if age is more than 17
    show "Adult"
otherwise
    show "Child"
end if
```

Use one exact `otherwise if` chain and close the whole chain once with
`end if`. It is implemented for maintainer review and is not approved syntax.

Two more condition candidates are available for review:

```text
if score is between 50 and 100
    show "Passed"
end if

if name is not empty
    show name
end if
```

`between` includes both limits. `is empty` and `is not empty` currently work
on text.

A candidate range-wording slice also reads naturally:

```text
count from 1 to 10 as place
    show place
end count

count from 10 to 1 by 2 as place
    show place
end count
```

Inside candidate ranges, `stop repeating` leaves the loop and `skip this item`
continues at the next item. `break` and `continue` remain available aliases.

Candidate list insertion, clearing and natural membership can be combined:

```text
set numbers to list of 10, 20, 30
insert 15 at position 2 of numbers
if numbers contains 20
    show "Found"
end if
clear numbers
show length of numbers
```

Candidate Unicode-safe first and last character access:

```text
set message to "Hello!"
show first letter of message
show last letter of message
```

Candidate numeric and text helpers:

```text
show 2 to the power of 3
show square root of 81
show 15 percent of 200
show round 12.567 up
show round 12.567 down

set repeated to "Ha" repeated 3 times
set clean to remove "a" from "banana"
show before "-" in "Ada-Lovelace"
show after "-" in "Ada-Lovelace"
```

Candidate list transformation with typed tasks:

```text
set doubled to map numbers using double
set large to filter numbers using at_least_two
```

Candidate record and text helpers:

```text
set copied to copy of product
show fields of product
clear product
show padded left "Ada" to 5
show text from yes
```
