# Approved pure standard library (catalog 1.2.0)

The maintainer approved this source design on 2026-12-29. Functions are a
closed, versioned allowlist in the Rust interpreter, not dynamically imported
packages. Normal builds enable the compatible `candidate-library` feature;
`--no-default-features` opts out, and enabling the feature explicitly enables
its table, dictionary and nested-collection dependencies. No host permission
is required because all operations use supplied in-memory values.

```vilok
set result to library text.find using "café", "é"
show result
show library text.length using "café"
```

The function name is a literal qualified name, then `using`, then the
number of comma-separated inputs declared in the catalog. Inputs are existing
typed names or scalar literals. Calls are complete set/show expressions; use
an intermediate binding when composing several calls. No name or version is
computed from a string, no user code can register library entries, and an
unknown qualified name, incorrect arity, extra version clause or wrong kind
is a check-time error before any steps run. The catalog version is separate
from the package version. Existing tasks retain their positional grammar.

## Versioned index

| Catalog | Status | Host feature | Reference |
| --- | --- | --- | --- |
| 1.0.0 | Approved, included in 1.2.0 | `candidate-library` | [Text](#text), [JSON](#json), [CSV](#csv), [quantities and units](#quantities-and-units) |
| 1.1.0 | Approved, included in 1.2.0 | `candidate-library` | 1.0.0 plus [eight math, statistics and text calls](#math-statistics-and-text-added-in-110) |
| 1.2.0 | Approved | Default (`candidate-library`) | 1.1.0 plus [thirteen text, statistics and math calls](library-catalog-1-2.md) |
| 1.2.0-candidate | 1.2.0 plus sixteen opt-in aliases, not approved | Explicit `candidate-library-extended` | [Calls that repeat existing wording](library-extension.md#same-meaning-as-existing-wording) |
| Numerical helpers (candidate) | Four opt-in exact engineering calls, not approved | Explicit `candidate-numerical-helpers` | [Exact numerical helpers](#opt-in-exact-numerical-helpers) |
| Exact integer helpers (candidate) | Seven opt-in integer calls, not approved | Explicit `candidate-integer-helpers` | [Candidate exact integer helpers](#candidate-exact-integer-helpers) |
| No catalog | Compatibility opt-out | `--no-default-features` | Library calls are rejected before execution |

The feature names are historical; `candidate-library` is now approved.
The 1.2.0 catalog and its opt-in variant use the shared Rust interpreter (native CLI and WASM
playground when built with the matching features). The ordinary playground
does not enable the sixteen opt-in aliases. The catalog version is selected
by the host build, not by a ViLok statement. Error messages name it, such as
`catalog 1.2.0`.

From the repository root, check and run the complete approved example:

```sh
cargo run --locked -- check docs/design/pure-library-source.vilok
cargo run --locked -- run docs/design/pure-library-source.vilok
```

The eight 1.1.0 additions have their own
[runnable example](library-approved-extra.vilok):

```sh
cargo run --locked -- run docs/design/library-approved-extra.vilok
```

The thirteen approved 1.2.0 additions have their own
[runnable example](library-catalog-1-2.vilok) and
[reference](library-catalog-1-2.md):

```sh
cargo run --locked -- run docs/design/library-catalog-1-2.vilok
```

The sixteen opt-in aliases have separate [run instructions](library-extension.md);
a successful opt-in run does not make them part of the approved 1.2.0 catalog.

## Candidate local network analysis

`candidate-graph-library` adds a separate, default-off set of
`network.*` calls. It accepts a typed vertex-number list and an edge table with
the exact `source`, `target`, and `weight` number columns. Direction,
component, traversal, tie-breaking, and work-limit semantics are specified in
the [candidate graph reference](graph-library.md). This opt-in does not change
the approved catalog or make graph operations available in ordinary builds.

## Opt-in exact numerical helpers

The default-off `candidate-numerical-helpers` feature adds four pure calls to
the closed source library. These calls are proposals, not part of the
approved catalog; enabling them does not alter release grammar or existing
library names. They operate only on supplied Numbers and typed number lists.
Each helper has a bounded input size and uses the shared execution and list
budgets. Exact wide intermediate arithmetic is capped at 256 digits, 64
decimal places and 1,000,000 work units; a final result that cannot fit a
ViLok Number is reported as a catchable data error.

| Call | Inputs | Semantics |
| --- | --- | --- |
| `numerics.polynomial` | list of coefficients, x | Evaluate coefficients ordered highest degree first with Horner's method; requires 1–256 coefficients. |
| `numerics.sequence` | start, step, count | Produce up to 256 values using checked Number addition; count must be a whole number from 0 through 256. |
| `numerics.interpolate` | x0, y0, x1, y1, x, places | Linear interpolation or extrapolation, rounded once to 0–10 decimal places, ties away from zero; x endpoints must differ. |
| `numerics.trapezoidal_integral` | list of samples, spacing | Integrate 2–512 uniformly spaced supplied samples by the trapezoidal rule; the half-weight arithmetic is exact. |

The calls have no implicit data source, floating-point conversion, or
unbounded loop. Malformed kinds and arity fail during checking; empty or
oversized inputs, invalid precision, coincident interpolation endpoints and
Number overflow fail explicitly. The runnable calibration and sampled-load
example is [numerical-engineering.vilok](../../examples/candidates/numerical-engineering.vilok):

```sh
cargo run --locked --features candidate-numerical-helpers -- run examples/candidates/numerical-engineering.vilok
```

## Candidate exact integer helpers

The default-off `candidate-integer-helpers` feature registers seven pure
source calls: `integer.gcd`, `integer.lcm`, `integer.is_divisible`,
`integer.sign`, `integer.is_even`, `integer.is_odd`, and `integer.is_prime`.
All inputs must be whole Numbers in ViLok's signed 64-bit Number range.
Fractional inputs and a zero divisor are catchable data errors; prototype
overflow and shared step-budget failures stop the run. GCD/LCM reuse the
checked helpers from the whole-number prototype and charge the shared runtime
budget before each Euclidean division.

`integer.is_prime` is a deterministic, bounded Miller-Rabin test over the
positive signed Number range, using exact `u128` modular products and shared
step charges. Negative values, zero and one return `no`; values below `2^63`
are covered by the fixed 64-bit witness set. This operation has no external
data or side effects.

Related exact math is already registered and is not duplicated here:
`math.factorial` is in catalog 1.1.0; `math.absolute`, `math.minimum`,
`math.maximum` and `math.power` are existing opt-in `candidate-library-extended`
calls. No existing `is_prime` implementation was present, so this candidate
adds the explicitly requested bounded operation.

The runnable machine-maintenance scheduling example is
[integer-scheduling.vilok](../../examples/candidates/integer-scheduling.vilok):

```sh
cargo run --locked --features candidate-integer-helpers -- run examples/candidates/integer-scheduling.vilok
```

## Text

| Function | Input kinds | Result |
| --- | --- | --- |
| text.length | text | number |
| text.trim | text | text |
| text.find | text, text | number (one-based scalar position, or 0 if not found) |
| text.slice | text, number, number | text (inclusive scalar range) |
| text.contains, text.starts_with, text.ends_with | text, text | boolean |
| text.matches | text, pattern text | boolean |
| text.split_lines | text | list of text |
| text.join_lines | list of text | text |

Matching and indexing use Unicode scalar values, not grapheme clusters or
byte offsets. There is no invisible normalization or case folding. Empty
search needles, fractional/out-of-range positions and invalid wildcard
escapes are recoverable data errors. The wildcard matches the whole text:
`*` matches zero or more scalars, `?` one scalar, and a backslash escapes
only `*`, `?` or another backslash. The existing bounded wildcard model is
used, with a conservative cumulative work charge. Line splitting preserves
empty and trailing lines; CRLF pairs normalize to LF, and a lone CR or other
control character is rejected because text list items do not store controls. Joining uses LF. Existing unqualified text syntax remains
unchanged. Text differences (#199) are separate.

Try these calls together (the empty search in the last call is a
recoverable data error):

```vilok
show library text.length using "café"
show library text.trim using " tea "
show library text.find using "café", "é"
show library text.slice using "café", 2, 4
show library text.contains using "café", "fé"
show library text.starts_with using "café", "ca"
show library text.ends_with using "café", "é"
show library text.matches using "café", "ca?é"
set lines to list of "alpha", "", "omega"
set joined_text to library text.join_lines using lines
set split_text to library text.split_lines using joined_text
show length of split_text
try
    set invalid to library text.find using "café", ""
otherwise
    show "empty search"
end try
```

The outputs are `4`, `tea`, `4`, `afé`, four `yes` values, `3`,
and `empty search`, each on its own line.
[Text implementation and tests](../../src/engine/library_text.rs).

## JSON

`json.parse_text`, `json.parse_number`, and `json.parse_boolean` take JSON
text and return the named scalar. Reverse operations are
`json.format_text`, `json.format_number`, and `json.format_boolean`.
Append `_list`, `_dictionary` or `_nested_2` through `_nested_16` to the
typed name for a homogeneous list/dictionary or immutable nested-list shape.
The following signature shorthand is exhaustive: choose exactly one scalar
name (`text`, `number`, `boolean`) and one shape (scalar, list,
dictionary, or nested list of depth 2 through 16). Replace the placeholders
with those literal names; braces are not ViLok syntax.

| Function pattern | Input kind | Result kind |
| --- | --- | --- |
| json.parse_{scalar} | text | chosen scalar |
| json.format_{scalar} | chosen scalar | text |
| json.parse_{scalar}_list | text | list of chosen scalar |
| json.format_{scalar}_list | list of chosen scalar | text |
| json.parse_{scalar}_dictionary | text | dictionary of chosen scalar |
| json.format_{scalar}_dictionary | dictionary of chosen scalar | text |
| json.parse_{scalar}_nested_{depth} | text | immutable nested list of chosen scalar and depth |
| json.format_{scalar}_nested_{depth} | immutable nested list of chosen scalar and depth | text |

The parse result is an actual ViLok value; formatting returns text, not a
host object. Empty collections retain their declared kind. JSON numbers use
the existing exact Number range. Mixed or incompatible shapes, duplicate
object keys, unsupported numeric values, null and malformed JSON fail rather
than coercing. Object keys are sorted deterministically on serialization.
Supported strings retain Unicode, and JSON-special characters are escaped
on output. Scalar JSON text supports LF, CR and tab, and rejects other controls;
collection strings and keys reject controls to preserve existing ViLok storage
contracts. No missing value is silently invented. Use `ask for text` or
format values in ViLok rather than escaping quotes in a source literal.

Each shape can round-trip through text. The same typed naming rule works
for the other supported scalar kinds.

```vilok
set encoded to library json.format_text using "tea"
show library json.parse_text using encoded
set flags to list of yes, no
set encoded_flags to library json.format_boolean_list using flags
set decoded_flags to library json.parse_boolean_list using encoded_flags
show item 2 of decoded_flags
set prices to an empty dictionary of number
set key "tea" of prices to 12.50
set encoded_prices to library json.format_number_dictionary using prices
set decoded_prices to library json.parse_number_dictionary using encoded_prices
set tea_price to value of key "tea" in decoded_prices
show tea_price
set tree to nested numbers depth 2 from ((1, 2.5), ())
set encoded_tree to library json.format_number_nested_2 using tree
set decoded_tree to library json.parse_number_nested_2 using encoded_tree
show leaf at 1, 2 of decoded_tree
```

Expected: `tea`, `no`, `12.5`, `2.5`.
[JSON implementation and tests](../../src/engine/library_json.rs).

## CSV

```vilok
set expenses to table
    column item as text
    column amount as number
end table
add row "Tea, Masala", 12.50 to expenses
set encoded to library csv.format using expenses
set imported to library csv.parse using encoded, expenses
show cell amount of row 1 of imported
```

`csv.format(table) -> text`; `csv.parse(text, table) -> table`. The second
input supplies a checked schema, not initial rows. Imported tables have
a fresh binding, copied schema and independent ordered rows. The first CSV
row is a required exact header; every row must have the declared width
and exact types. Support quoted commas, doubled quotes, embedded LF/CRLF,
CRLF record endings, empty text and Unicode. Numbers are canonical exact
decimals; boolean CSV text is `true` or `false`. Serialization uses LF.
Text cells accept LF, CR and tab, but not terminal control sequences. No
filesystem access and no implicit spreadsheet formula execution. Both the
raw codec and typed-table bridge share the run work and retained storage
limits. Malformed or mismatched data fails atomically without mutating the
schema source. The example prints `12.5`.
[CSV implementation and tests](../../src/engine/library_csv.rs).

## Quantities and units

| Function | Input kinds | Result |
| --- | --- | --- |
| units.quantity | number, text unit | immutable quantity |
| units.convert | quantity, text unit | quantity |
| units.add, units.subtract | quantity, quantity | quantity |
| units.scale | quantity, number | quantity |
| units.area | length quantity, length quantity | area quantity |
| units.magnitude | quantity | number |
| units.unit, units.dimension | quantity | text |

Supported dimensions: length (mm, cm, m, km), area (cm2, m2, km2), mass
(g, kg, t), volume (ml, l, cm3, m3), duration (ms, s, min, h) and
temperature (celsius, fahrenheit, kelvin). Long unit names recognized by
the reviewed prototype are also accepted. Units are never guessed. Explicit
conversion uses exact checked arithmetic, including affine temperature
conversions, with no implicit floating point or rounding; a nonterminating
result or one outside the 12-decimal/ordinary Number bounds fails. Addition,
subtraction and scale of absolute temperatures are rejected. Ordinary numbers
are not quantities, cross-dimension arithmetic fails, and conversion never
changes the original quantity. Read magnitude and unit explicitly before
comparisons.

Use explicit conversion and inspect the result as a number and unit:

```vilok
set first_length to library units.quantity using 2, "m"
set second_length to library units.quantity using 50, "cm"
set combined to library units.add using first_length, second_length
show library units.magnitude using combined
set difference to library units.subtract using combined, second_length
show library units.magnitude using difference
set doubled to library units.scale using difference, 2
set converted to library units.convert using doubled, "cm"
show library units.magnitude using converted
show library units.unit using converted
show library units.dimension using converted
set width to library units.quantity using 3, "m"
set area_value to library units.area using first_length, width
show library units.magnitude using area_value
show library units.unit using area_value
```

Expected: `2.5`, `2`, `400`, `cm`, `length`, `6`, `m2`.
[Units implementation and tests](../../src/engine/library_units.rs).

## Shared limits and verification

Every call charges the shared run work ledger, then the operation charges
its input processing, output work and retained collection storage. The
same limits apply in native execution and the WASM playground. Size, storage,
depth and work limits terminate even inside `try`; malformed/invalid data can
be handled by `otherwise`. No operation opens a file, URL, subprocess or
credential.

| Failure category | Example | What happens |
| --- | --- | --- |
| Check-time | Unknown name, wrong argument kind or arity | No program steps execute |
| Recoverable data | Empty search, wrong JSON shape, malformed CSV, incompatible units or unrepresentable number | `try` ... `otherwise` may handle it |
| Resource termination | Size, depth, retained storage, exhausted cumulative work or failed checked allocation | The run stops; `otherwise` cannot catch it |

The default shared collection budget permits up to 10,000 items per list,
256 KiB of list text, 50,000 live collection elements, 1 MiB of live
collection text and 1,000,000 work steps per run. Individual operations may
have tighter limits: JSON accepts at most 65,536 bytes, depth 16 and 1,000
items per collection; CSV has a 65,536-byte, 512-row, 32-column and
1,024-byte cell cap; unit names are at most 64 bytes. Host value caps
and remaining shared work can reduce these limits. See
[shared budgets](../../src/list.rs), [JSON limits](../../src/json_prototype.rs)
and [CSV limits](../../src/csv_prototype.rs).

The [runnable combined example](pure-library-source.vilok) covers text,
quantity scaling, typed JSON dictionary round-trip, and independent CSV
tables. [Source tests](../../tests/pure_library_source.rs) check exact CLI and
playground output, wrong kinds/arity, JSON shape recovery and noncatchable
work exhaustion. The [native/WASM parity fixtures](../../tests/parity/fixtures.json)
include the combined program, unknown-name rejection, unit dimension recovery
and invalid JSON shape. The [parity guide](../parity-testing.md) describes
the actual host checks. The inline examples on this page and in the
candidate reference run through the shared playground engine in the
[documentation example tests](../../tests/library_reference_examples.rs),
which also exercise all 54 typed JSON parse/format pairs.

## Related proposals and existing syntax

Not every pure prototype has a library name or executable ViLok syntax.
The following links are explicitly **not** additional catalog entries.

| Area | Current status |
| --- | --- |
| Dates and times | [Calendar dates](../calendar-dates.md), [time of day](../time-of-day.md) and [durations](../duration.md): proposal-only, no runnable public syntax |
| Scheduling | [Local interval merging](interval-merge.md): isolated prototype, not callable |
| Matrix and vector analysis | [Candidate exact matrix and vector calls](matrix-library.md): source-callable only with `candidate-matrix-library`; not part of the approved catalog |
| Formatting | [Named text formatting](../text-format.md) and [unified formatting](../unified-format.md): proposal-only, no runnable public syntax |
| Numeric statistics | [Approved core statistics](../stats-library.md) use ordinary expressions, not library calls; qualified math/statistics in [1.1.0](#math-statistics-and-text-added-in-110) and [1.2.0](library-catalog-1-2.md) are approved; other aliases remain opt-in |
| Collections | [Approved collection examples](combined-collection-source.vilok) use normal source syntax; [collections and ranges](../collections-ranges-surface.md) describes a separate proposal |

## Math, statistics and text added in 1.1.0

Catalog 1.1.0 adds eight calls that say something the core cannot. They work
in every build with the pure library enabled, follow the shared limits above
and are described in the [extension reference](library-extension.md):

| Function | Input kinds | Result | Details |
| --- | --- | --- | --- |
| math.truncate | number | number | [Math](library-extension.md#math) |
| math.factorial | number | number | [Math](library-extension.md#math) |
| math.combinations | number, number | number | [Math](library-extension.md#math) |
| math.permutations | number, number | number | [Math](library-extension.md#math) |
| stats.product | list of numbers | number | [Statistics](library-extension.md#statistics) |
| stats.variance | list of numbers | number | [Statistics](library-extension.md#statistics) |
| stats.sample_variance | list of numbers | number | [Statistics](library-extension.md#statistics) |
| text.reverse | text | text | [Text](library-extension.md#text) |

The other sixteen extension calls repeat wording the core already has, such
as `stats.sum` beside `sum of` and `math.square_root` beside `square root of`.
They are opt-in aliases behind the `candidate-library-extended` feature and
are not part of the approved 1.2.0 catalog; see
[the list](library-extension.md#same-meaning-as-existing-wording).
