# Static Work-Estimate Intervals (Proposal #456)

**Status:** Isolated proposal only (`src/static_work_estimate_prototype.rs` and
`tests/static_work_estimate_prototype.rs`). Not connected to `src/lib.rs`, the parser,
the checker, or the interpreter. No source syntax, dependencies, permissions, or
runtime budgets are changed.

## Purpose

Computes conservative static logical-step intervals `[min, max]` over a small
supplied checked representation with explicit loop bounds.

- Distinct from **#425** (constant folding / optimization) and **#426** (observed
  trace aggregation in `src/task_perf_report_prototype.rs`).
- Does **not** execute programs or replace ViLok's runtime execution budget.

## Checked representation and logical-step model

- `CheckedProgram { tasks: Vec<TaskDef>, entry: WorkNode }`
- `WorkNode`:
  - `Fixed { steps }` — fixed logical cost
  - `Sequence { items }` — ordered composition (empty sequence costs `0`)
  - `Branch { condition_steps, then_branch, else_branch }` — evaluates condition
    once, then exactly one arm
  - `Repeat { setup_steps, per_iter_steps, bound, body }` — charges `setup_steps`
    once before the loop and `per_iter_steps` on each executed iteration
  - `CallTask { call_steps, task }` — charges `call_steps` plus the called task's
    cached interval
- All structural overheads (`condition_steps`, `setup_steps`, `per_iter_steps`,
  `call_steps`) are explicit caller-supplied `u64` values.

## Lower and upper interval semantics

`WorkInterval { min: u64, max: UpperBound }` where `UpperBound` is either
`Exact(u64)` (with `min <= max`) or `Unknown` (never a numeric sentinel).

- `Fixed(s)` → `[s, Exact(s)]`
- `Sequence([x_1, ..., x_k])` → componentwise checked sum starting from `[0, Exact(0)]`
- `Branch(c, T, E)` → `[c, Exact(c)] + [min(T.min, E.min), max(T.max, E.max)]`
- `Repeat(setup, per_iter, bound, body)`:
  - If `bound.max_iters == Some(0)` → `[setup, Exact(setup)]` (after validating `body`)
  - Otherwise let `iter = [per_iter, Exact(per_iter)] + body`:
    `[setup, Exact(setup)] + [min_iters * iter.min, max_iters * iter.max]`
- `CallTask(c, task)` → `[c, Exact(c)] + interval(task)`

## Unknown-bound, overflow, and invalid-input behavior

- `UpperBound::Unknown` propagates through sequence addition, branch join, and
  non-zero repetition without turning into a sentinel value.
- `RepeatBound::exact(0)` resolves the loop's upper bound to `Exact(setup_steps)`
  even when the body has `UpperBound::Unknown`. The body is still validated for
  structural limits, unknown tasks, invalid bounds, and cycles.
- Checked `u64` overflow (`checked_add` / `checked_mul`) returns
  `EstimateError::ArithmeticOverflow` and is **never** silently converted to
  `UpperBound::Unknown`.
- `min_iters > max_iters`, empty task names, duplicate task declarations, unknown
  task references, and direct/indirect recursive cycles return typed errors
  atomically. Cycle witnesses list real call edges with `path.first() == path.last()`.

## Resource limits

| Limit | Default | What it bounds (inclusive) |
| --- | --- | --- |
| `max_nodes` | `4_096` | AST nodes inspected across entry and uniquely evaluated tasks |
| `max_nesting_depth` | `64` | Structural AST nesting depth (entry/task body starts at `1`) |
| `max_tasks` | `512` | Declared task definitions |
| `max_task_expansions` | `16_384` | `CallTask` references resolved (including cached hits) |
| `max_call_depth` | `256` | Active task-call stack depth |
| `max_name_bytes` | `128` | Single task name or call target UTF-8 byte length |
| `max_total_name_bytes` | `1_048_576` | Sum of declared task name UTF-8 bytes |

Defaults align with `reachability_diag_prototype` and `CheckerLimits` in
`src/checker.rs`. Resource-limit errors report `is_uncatchable() == true`.
Repetition counts are multiplied algebraically rather than expanded into iterations.

## Deterministic behavior

Evaluation uses an explicit iterative frame stack, a `BTreeMap` task index, and a
three-color task cache (`0 = unvisited`, `1 = visiting`, `2 = done`). Each cached
entry stores both the task's `WorkInterval` and its `max_subtree_depth` so a task
evaluated in a shallow call path cannot bypass `max_call_depth` when later reused
from a deeper path. Every `CallTask` site (including cached hits) counts toward
`max_task_expansions`. Unreachable task definitions in `CheckedProgram::tasks` are
validated for `max_tasks`, name length, total declared name bytes, and duplicate
names, but their bodies are not traversed unless called. Repeated calls to the same
inputs always return the exact same `EstimateReport` or `EstimateError`, independent
of task declaration order.

## Complexity

Let `N` be the number of uniquely inspected AST nodes, `T` the number of declared
tasks, and `C` the number of resolved `CallTask` sites:

- **Time:** `O(T log T)` task indexing plus `O(N + C log T)` iterative evaluation
  and cached task reuse (independent of loop iteration magnitudes).
- **Space:** `O(T + max_nesting_depth + max_call_depth)` for task index, cache,
  call stack, and explicit frame stack (plus bounded task name bytes).

## Inventory-report fixture results

The integration test builds a bounded two-level inventory report (`1..=3`
warehouses, `0..=5` SKUs each, reorder branch calling `format_reorder_line`, plus
`warehouse_summary`) and compares static bounds against an independent synthetic
trace simulator:

- Static estimate (bounded `0..=5` SKUs): **`[13, 222]`**
- Minimum trace (1 warehouse, 0 SKUs): **`13`**
- Maximum trace (3 warehouses, 5 urgent reorders each): **`222`**
- Mixed realistic traces (normal/urgent/stocked): all fall inside `[13, 222]`
- Dynamic SKU bound (`at_least(0)`): **`[13, unknown]`**, containing all traces

## Reuse and duplication rationale

Existing checker limits (`src/checker.rs`) and sibling analysis prototypes
(`task_perf_report_prototype`, `task_effect_summary_prototype`,
`reachability_diag_prototype`) are private or unexported `#[path]` harnesses for
different domains. Keeping this prototype `std`-only preserves isolation and keeps
`Cargo.lock` dependency-free.

## Remaining limitations and runtime budgets

- Does not parse ViLok source files or model exact interpreter step costs.
- Does not model path-sensitive feasibility (both branch arms are always included).
- Rejects recursive task calls rather than computing symbolic recurrences.
- Uses `u64` checked bounds; wider intervals overflow cleanly rather than widening.
- **Runtime execution budgets remain mandatory:** static estimates depend on
  caller-supplied bounds and cannot protect against unknown input sizes, dynamic
  paths, or mismatched cost models.
