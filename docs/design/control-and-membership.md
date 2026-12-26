# Control flow ranges and collection membership

**Status: source implementation candidate, not a maintainer-approved language
decision.** The syntax in this document runs in the normal Rust interpreter
and WebAssembly engine, but it remains proposal-only until Sajid records the
wording and scope in `docs/decisions.md`.

## Numeric ranges

```text
repeat each day from 1 to 7
    show day
end repeat

repeat each day from 7 down to 1
    show day
end repeat

repeat each day from 1 to 9 by 2
    show day
end repeat
```

The item name is a new name available only inside the range block. It holds
the current whole number. Ascending ranges stop after the end value; descending
ranges stop after the end value. The default step is `1`. An explicit step must
be a positive whole number.

Expressions may supply the start, end and step. Each expression is evaluated
once when the range starts. Zero, negative and fractional steps stop with a
plain-English error. Arithmetic overflow in the range step also stops with an
overflow error. The one-million-step run limit and existing list and block
limits still apply.

## Break and continue

```text
repeat 10 times
    set turn to turn + 1
    if turn is 2
        continue
    end if
    if turn is 5
        break
    end if
    show turn
end repeat
```

`break` leaves the nearest repeat, range or `for each` loop. `continue` skips
the rest of the current round and starts the next round. Both names are
reserved. Using either outside a loop is a check-time error. A break or
continue nested inside `if` or `try` still applies to the nearest loop.

The loop item name in `for each` and range loops is local and not available
after `end for` or `end repeat`.

## List and record membership

```text
set names to list of "Maya", "Asha"
if "Maya" is in names
    show "Found Maya"
end if

set product to record
name: "Notebook"
quantity: 3
end record
if "name" is in product
    show "The name is present"
end if
```

Membership uses exact equality and is available only in `if` checks:

- `value is in list` checks one bounded list.
- `"field" is in record` checks an exact record field name.
- Text is case-sensitive.
- A list value must match the list's scalar kind.
- Records cannot contain nested collections.
- Missing and unknown fields produce `no` for the membership check; they do not
  change or create a field.
- `not` can negate membership: `if not "Sam" is in names`.

## Scope and safety

This syntax does not enable recursion, modules, file access, networking or
arbitrary host code. Range updates use checked i64 arithmetic. Step values,
loops and list visits continue to use the existing one-million-step budget.
Nested blocks remain capped at 32 levels.
