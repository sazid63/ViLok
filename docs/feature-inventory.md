# ViLok feature inventory

This inventory is checked against the shared Rust interpreter on 2026-12-29.
It distinguishes approved behavior, implemented proposals, and work that is
not implemented. Approval lives only in [decisions.md](decisions.md).

## Approved and implemented

| Area | Implemented syntax |
| --- | --- |
| Values | `set`, exact numbers, text, decimal arithmetic, `with` |
| Input and output | `ask for text`, `ask for a number`, `show`, `note` |
| Conditions | `if`, `otherwise`, `is`, `is not`, ordering words, `and`, `or` |
| Repetition | `repeat N times`, nested blocks, step and output budgets |
| Lists | literals, length, one-based item access, add, remove, replace |
| Text | length, case, contains, starts, ends, trim, replace, split, join, letters |
| Failures | `try ... otherwise ... end try` |
| Arithmetic | exact decimal `+`, `-`, `*`, `/`, `round` |

| Tasks and bindings | Typed tasks, acyclic calls and no-result `do`; `set ... as number`, `keep ... as text` |
| Records | Fixed record construction, field reads and updates |
| Iteration | `for each`, `repeat each`, `down to`, `by`, `break`, `continue`, `repeat while`, `repeat until` |
| List processing | Same-kind map, filter, inclusive sublists |
| Statistics | Median, nearest-rank percentile, spread and tied modes ([semantics](stats-library.md)) |
| Matrix arithmetic | Approved transpose, addition, scalar scaling and multiplication with exact checked Number values ([design](design/matrix-arithmetic.md)) |
| Fixed-shape collections | Fixed numeric/text arrays (including stable `for each` iteration) and rectangular numeric matrices; [approved grammar](design/fixed-collections-preview.md) |
| Immutable nested collections | Explicit typed nested scalar trees with depth and path reads; [approved grammar](design/nested-values-preview.md) |
| Typed tables | Approved fixed column schemas, ordered rows, scalar cell reads/updates, deletion and row count ([details](design/table-source.md)) |
| Fixed tuples | Approved ordered heterogeneous scalars, literal position reads, atomic unpack and task returns ([details](design/bounded-tuples.md)) |
| FIFO and priority queues | Approved scalar FIFO and priority order with stable ties, shared budgets, checked dequeue ([details](design/bounded-queues.md)) |
| Ordered scalar sets | Approved exact unique values, insertion-order display, membership, addition and removal ([details](sets.md)) |
| Typed dictionaries | Approved source grammar with homogeneous scalar values, exact text keys, checked reads/updates/deletion and ordered snapshots ([details](design/bounded-dictionaries.md)) |
| High-precision numbers | Separate BigDecimal kind, explicit text conversion and division precision; [approved grammar](design/big-decimal.md) |
| Pure standard library | Closed checked qualified calls for Unicode text, typed JSON, typed CSV tables, and exact dimensional quantities ([catalog](design/pure-library-source.md)) |
| Library catalog 1.1.0 | `math.truncate`, `math.factorial`, `math.combinations`, `math.permutations`, `stats.product`, `stats.variance`, `stats.sample_variance`, `text.reverse` in every build with the pure library enabled ([details](design/pure-library-source.md#math-statistics-and-text-added-in-110)) |
| Library catalog 1.2.0 | `text.trim_start`, `text.trim_end`, `text.remove_prefix`, `text.remove_suffix`, `text.find_last`, `text.is_number`, `stats.standard_deviation`, `stats.sample_standard_deviation`, `stats.weighted_mean`, `stats.cumulative_sums`, `stats.sliding_sums`, `stats.moving_averages`, `math.percent_change` in every build with the pure library enabled ([details](design/library-catalog-1-2.md)) |

Compatibility: `count from ... to ... as place` remains accepted by the approved numeric-range decision. `stop repeating` and `skip this item` are implemented aliases, not canonical teaching syntax.

## Implemented but not approved

| Area | Syntax or behavior |
| --- | --- |
| Additional yes/no behavior | General bare checks and boolean container values beyond the approved condition/filter slice |
| Additional explicit types | Boolean and collection annotation decisions outside approved examples |
| Numeric helpers | remainder, absolute value, smaller/larger, numeric and text conversion |
| Membership beyond sets | `value is in collection` for ordinary lists and records |
| Additional list processing | copy, reverse, combine, sort, unique, position, count, other summaries |
| List insert and clear | `insert value at position N of list`, `clear list`, natural `list contains value` |
| First and last text letters | `first letter of text`, `last letter of text` |
| Caught error text | `error message` inside candidate `try` / `otherwise` |
| User-defined failures | `fail with text`, catchable by `try` |
| Numeric helpers | `to the power of`, `square root of`, `percent of`, `round ... up/down` |
| Text helpers | repeated text, remove text, text before/after separators |
| Text search | `position of text in text`, `count text in text` (Unicode character positions; non-overlapping counts) |
| Record equality | structural `is` / `is not` comparison for fixed records |
| List endpoints | `first item of list`, `last item of list` |
| Record copy/fields/clear | `copy of record`, `fields of record`, `clear record` |
| Boolean/text conversion | `text from yes/no value`; candidate `boolean from text` accepts exactly lowercase `yes` or `no` |
| Text padding | `padded left/right text to width` |
| Diagnostics JSON | `vilok diagnostics file.vilok` |
| Condition candidates | `otherwise if`, `is between`, `is empty` |
| Library aliases (1.2.0-candidate) | 16 `math.*`, `stats.*` and `text.*` calls that repeat existing wording, behind the opt-in `candidate-library-extended` feature ([list](design/library-extension.md#same-meaning-as-existing-wording)) |
| Named modules | Host-named task files and `module.task` calls, behind the opt-in `candidate-modules` feature ([rules](named-modules.md)) |
| Local graph analysis | Candidate-only `network.*` calls over number vertex lists and typed edge tables; requires `candidate-graph-library` ([contracts and limits](design/graph-library.md)) |
| Exact numerical helpers | `numerics.polynomial`, `numerics.sequence`, `numerics.interpolate`, and `numerics.trapezoidal_integral`, behind `candidate-numerical-helpers` ([details](design/pure-library-source.md#opt-in-exact-numerical-helpers)) |
| Exact integer helpers | `integer.gcd`, `integer.lcm`, `integer.is_divisible`, `integer.sign`, `integer.is_even`, `integer.is_odd`, and bounded `integer.is_prime`, behind `candidate-integer-helpers` ([details](design/pure-library-source.md#candidate-exact-integer-helpers)) |
| Type inspection | `type of value`; static checks `is a number`, `is text`, `is a boolean/list/record` |
| Exact matrix and vector library | `matrix.identity`, `matrix.diagonal`, square checks, trace, determinant, inverse, solve and checked vector operations behind opt-in `candidate-matrix-library` ([details](design/matrix-library.md)) |

The forms in this table run in the shared interpreter, but they must remain
proposal-only until [decisions.md](decisions.md) records explicit approval.

## Not implemented or disabled

| Area | Status |
| --- | --- |
| File commands | Disabled; permission design and isolated proof only |
| Networking | Disabled |
| Shell execution | Disabled |
| Secret access | Disabled |
| Windows and buttons | Design only |
| Modules | Proposal only |
| Recursion | Rejected |
| Cyclic task calls | Rejected |
| Arbitrary host extensions | Disabled |
