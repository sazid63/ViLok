# ViLok examples index

Every example in this index is covered by `tests/examples.rs` unless noted
otherwise. Examples marked **Candidate** use syntax that is implemented in the
interpreter but not yet approved as stable language behavior.

| Example | Status | Demonstrates |
| --- | --- | --- |
| [decimal.vilok](../examples/decimal.vilok) | Stable | Exact decimals, multiplication, division and rounding |
| [discount.vilok](../examples/discount.vilok) | Stable | Notes, arithmetic, comparisons and alternatives |
| [expense-ledger.vilok](../examples/expense-ledger.vilok) | Candidate ([decisions](decisions.md)) | Expense summaries and list processing |
| [inventory-calculator.vilok](../examples/inventory-calculator.vilok) | Candidate ([decisions](decisions.md)) | Records, quantities and inventory totals |
| [list-basics.vilok](../examples/list-basics.vilok) | Candidate ([decisions](decisions.md)) | List creation and bounded mutation |
| [list-search.vilok](../examples/list-search.vilok) | Candidate ([decisions](decisions.md)) | Search and membership expressions |
| [menu-calculator.vilok](../examples/menu-calculator.vilok) | Candidate ([decisions](decisions.md)) | Reusable tasks and menu calculations |
| [packing.vilok](../examples/packing.vilok) | Stable | Repeat input, text checks and totals |
| [practice.vilok](../examples/practice.vilok) | Stable | Quiz rounds and answer feedback |
| [price.vilok](../examples/price.vilok) | Stable | A basic calculation |
| [quiz.vilok](../examples/quiz.vilok) | Stable | Interactive input and retry behavior |
| [range-control.vilok](../examples/range-control.vilok) | Candidate ([decisions](decisions.md)) | Candidate ranges and membership |
| [reading.vilok](../examples/reading.vilok) | Stable | Text and reading examples |
| [record-basics.vilok](../examples/record-basics.vilok) | Candidate ([decisions](decisions.md)) | Candidate record creation and field updates |
| [approved-core-syntax.vilok](../examples/approved-core-syntax.vilok) | Stable ([decisions](decisions.md#core-grammar)) | All eight approved grammar choices, compatibility alias and nearest-loop control |
| [candidate-score-report.vilok](../examples/candidate-score-report.vilok) | Stable ([decision table](design/core-candidates.md)) | Tasks, records, loops, typed variables and list processing in one report |
| [classroom-seating-matrix.vilok](../examples/classroom-seating-matrix.vilok) | Stable ([fixed collections](design/fixed-collections-preview.md)) | Matrix dimensions, seat updates and handling an invalid row with `try` |
| [response-times.vilok](../examples/response-times.vilok) | Stable ([semantics](stats-library.md)) | Median, percentile and spread without changing the input |
| [savings.vilok](../examples/savings.vilok) | Stable | Repeat input and savings totals |
| [shopping.vilok](../examples/shopping.vilok) | Stable | Shopping totals and customer input |
| [student-marks.vilok](../examples/student-marks.vilok) | Candidate ([decisions](decisions.md)) | Numeric list summaries and sorting |
| [task-composition.vilok](../examples/task-composition.vilok) | Candidate ([decisions](decisions.md)) | Candidate task composition |
| [task-order.vilok](../examples/task-order.vilok) | Stable ([guide](guide.md)) | Map and filter with tasks written later in the file |
| [task-list-calculator.vilok](../examples/task-list-calculator.vilok) | Candidate ([decisions](decisions.md)) | Candidate tasks with list inputs |
| [text-tidy.vilok](../examples/text-tidy.vilok) | Stable | Text cleanup, split, join and search |
| [try-basics.vilok](../examples/try-basics.vilok) | Stable ([specification](specification.md)) | Approved `try` failure handling |
| [control-flow-candidates.vilok](../examples/control-flow-candidates.vilok) | Candidate ([decisions](decisions.md)) | Candidate otherwise-if, repeat-until, empty text and count ranges |
| [text-adventure.vilok](../examples/text-adventure.vilok) | Stable | Interactive choice and text comparison |
| [contact-list.vilok](../examples/contact-list.vilok) | Candidate ([decisions](decisions.md)) | In-memory candidate records |
| [unit-converter.vilok](../examples/unit-converter.vilok) | Stable | Decimal and percentage-style conversion |
| [recipe-scaling.vilok](../examples/recipe-scaling.vilok) | Stable | Serving ratios, validation and decimal ingredient quantities |
| [restaurant-billing.vilok](../examples/restaurant-billing.vilok) | Stable | Subtotal, tax and total |
| [room-paint-calculator.vilok](../examples/room-paint-calculator.vilok) | Stable | Explicit units, decimal arithmetic, rounding and paint quantity calculation |
| [word-frequency.vilok](../examples/word-frequency.vilok) | Candidate ([decisions](decisions.md)) | Splitting and counting list values |
| [workshop-attendees.vilok](../examples/workshop-attendees.vilok) | Stable ([sets](sets.md)) | Unique workshop attendees with a scalar set |
| [todo-list.vilok](../examples/todo-list.vilok) | Candidate ([decisions](decisions.md)) | Adding, replacing and removing list items |
| [payroll-demo.vilok](../examples/payroll-demo.vilok) | Candidate ([decisions](decisions.md)) | Fictional payroll records and deductions |
| [interactive-calculator.vilok](../examples/interactive-calculator.vilok) | Candidate ([decisions](decisions.md)) | Candidate task composition and reusable arithmetic |
| [measurement-conversion.vilok](../examples/measurement-conversion.vilok) | Stable | Fixed tuple returned by a task and atomic unpack of a number and unit |
| [stock-count.vilok](../examples/stock-count.vilok) | Stable | Typed number dictionary, key replacement, insertion order and missing-key handling |
| [network-route-planning.vilok](../examples/candidates/network-route-planning.vilok) | Candidate (`candidate-graph-library`) | Directed route planning, breadth-first and weighted paths, degree and weak components |

### Try the recipe scaling example

Run `vilok run examples/recipe-scaling.vilok`. Enter two positive
numbers: the original serving count and the desired serving count.
The fictional original quantities are 250 g flour, 375 mL milk and 12.5 g
sugar. Each quantity is multiplied by the desired serving count, divided
by the original count, then rounded to two decimal places.

Sample input (one answer per line):

```text
4
6
```

Result (after the serving prompts):

```text
Scaled fictional ingredients:
Flour (g): 375
Milk (mL): 562.5
Sugar (g): 18.75
```

Try `3` and `2` instead for fractional quantities. If either count is zero
or negative, the example prints a validation message without dividing.
These quantities are fictional arithmetic fixtures, not a tested recipe.

### Try the measurement-conversion tuple example

Run `vilok run examples/measurement-conversion.vilok`. It needs no input.
A task returns a fixed tuple holding a converted number and its unit, and
the example unpacks both values into existing names together, so the number
and unit stay paired.

Sample output:

```text
Converted length: 250
Unit: cm
```

### Try the dictionary stock-count example

Run `vilok run examples/stock-count.vilok`. It needs no input. The fictional
stock counts show that setting the `notebook` key again replaces its value
while keeping it first in insertion order, and a missing `eraser` key is
handled with `try`.

Expected output:

```text
Notebook stock: 12
Items in insertion order:
notebook
pencil
ruler
Eraser is not in stock.
```

### Try the classroom seating matrix example

Run `vilok run examples/classroom-seating-matrix.vilok`. It needs no input.
Rows and columns start at 1. The example changes the learner number in
row 1, column 2 from 102 to 120. The chart has only two rows, so reading
`cell 3, 1` inside `try` runs the `otherwise` block.

The program prints these lines.

```text
Classroom seating chart (fictional learner numbers)
Rows: 2
Columns: 3
Seat 1, 2: 102
Updated seat 1, 2: 120
Seat 3, 1 is outside the classroom.
```

### Additional approved source examples

- [Fixed arrays and matrices](design/fixed-collections-preview.vilok) — exact shape, scalar reads and writes.
- [Immutable nested values](design/nested-values-preview.vilok) — ragged typed groups and one-based paths.
- [BigDecimal](../examples/candidates/big-decimal.vilok) — exact high precision and explicit rounding.
- [Combined collections and BigDecimal](../examples/candidates/combined-source-preview.vilok) — all three and approved numeric statistics. Historical file names are retained for compatibility.

## `workshop-attendees.vilok` sample output

```text
set of text ["Asha", "Ravi", "Meera"]
3
yes
set of text ["Asha", "Ravi", "Meera"]
```
