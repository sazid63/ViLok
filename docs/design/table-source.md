# Typed table source design (#103)

Status: Sajid approved these words and semantics on December 29, 2026. Normal builds include the source implementation; `--no-default-features` opts out, and the host selects features at build time. The original [bounded table prototype](typed-tables-preview.md), contributed by Lillhoss134 in #236, is retained and used by the shared source interpreter.

```vilok
set expenses to table
    column item as text
    column amount as number
    column paid as boolean
end table
add row "Coffee", 250, yes to expenses
add row "Tea", 120.50, no to expenses
set total to cell amount of row 1 of expenses
show total
set cell amount of row 1 of expenses to 250.25
show cell amount of row 1 of expenses
show cell paid of row 2 of expenses
show rows of expenses
remove row 1 from expenses
show cell item of row 1 of expenses
show rows of expenses
```

Output:

```text
250
250.25
no
2
Tea
1
```

A table has a nonempty, fixed schema of unique lowercase column names and scalar kinds: text, ordinary exact Number, and boolean (yes/no). The prototype's Flag maps to the public boolean kind. A newly declared table has no rows. Each row supplies exactly one checked expression per column, in schema order. Use commas followed by spaces; bracket any expression containing an internal comma (such as a matrix cell). Empty schemas, wrong kinds/counts, unknown columns or mismatched schemas across branches are rejected before execution. Unknown-column messages name both the table and the attempted column, and wrong-kind messages name the column, its declared kind and the supplied kind. Wrong row widths report the exact number of columns. Row positions start at one; deleting a row shifts later rows, and insertion always appends. Invalid numeric or fractional row positions are recoverable data failures; the runtime reports the requested position, current bounds or empty-table status, and the positive whole-number rule. A non-number position is rejected by the checker. Cell reads return independent scalar values, not mutable aliases. A table itself cannot be copied, compared, printed, passed to a task or nested in a collection. Sorting/filtering/grouping, CSV conversion and joins are separate work.

Numbers are the existing exact Decimal values, not binary floating point or unrestricted decimal strings; the source adapter canonically renders and reads them from the prototype. No implicit BigDecimal conversion. All declarations, inserts and updates are validated before changing state; failed row mutations leave existing data and live counters unchanged.

## Limits and accounting

The prototype's bounded defaults are 512 rows, 32 columns, 64 KiB stored bytes (including names and canonical cell contents), and 1 KiB per cell. The shared run budget claims one element per column, one per row and one per cell; stored bytes count toward the shared collection byte limit and release on update/removal/drop. Preflight checks happen before model storage allocation. The underlying prototype revalidates existing rows on insertion/update, so the adapter charges a conservative bound covering retained cells and bytes, plus pending work before calling the model. This can terminate long work sequences before the per-table row cap, as expected for a host-selected run budget. Resource or memory errors are never recoverable via `try`. No filesystem, network, shell, secret access or new dependencies.

```sh
cargo run --locked -- run docs/design/table-source.vilok
cargo test --locked --test table_source
cargo test --locked --no-default-features --features candidate-tables --test table_source
```

The normal playground uses the same parser/checker and runtime through WebAssembly.

## Candidate: charge only for changed rows

The default-off feature `candidate-table-costs` changes how much work an insert or update does and charges. It adds no syntax and changes no result. A long run can do more before it reaches the shared run budget.

Rows are checked when they are written, and only checked code can write them. With the feature, inserting or updating does not read the other rows again. If a caller passes tighter limits than the retained rows are known to fit, the model scans them all, as it does without the feature.

- **Insert:** one step per cell, one for the row and one per byte. When the row lists are full they move to twice the room, which costs two more steps per retained row. That moment is modeled, so it is the same on every platform. Removing rows keeps the room, and imported lists start full.
- **Update:** the column names, one step per column, the requested name, the old bytes, the new bytes and one for the cell.
- **Remove and read:** unchanged.

Work is charged before the table changes.
