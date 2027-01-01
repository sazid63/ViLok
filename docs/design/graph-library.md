# Candidate local graph library

This source-callable graph slice is an opt-in proposal, not approved language
behavior. It is absent from default builds. Enable it explicitly with
`--features candidate-graph-library`; that feature includes the existing pure
library and typed tables. The calls use the shared Rust interpreter, so native
CLI and WASM builds use the same implementation when compiled with the feature.

Every call receives the same three values: a number list of vertex IDs, an edge
table, and a directed yes/no flag. The edge table must have exactly three
number columns named `source`, `target`, and `weight`. IDs are whole values in
the `u32` range, and weights are exact nonnegative ViLok Numbers. Edges must
reference declared vertices; duplicate vertices and duplicate directed arcs
are rejected. In undirected mode each row adds a reverse arc (except for a
self-loop), and a repeated/reversed row that duplicates an arc is rejected.

| Candidate call | Result and semantics |
| --- | --- |
| `network.vertex_count` | Number of declared vertices |
| `network.edge_count` | Number of input edge rows, not stored arcs |
| `network.degree` | Out-degree for directed networks; incident adjacency count for undirected networks |
| `network.neighbors` | Adjacent IDs in edge-table declaration order |
| `network.component_count` | Weakly connected component count, including isolated vertices |
| `network.component_members` | IDs in a vertex's weak component, in vertex-list order |
| `network.reachable` | Directed reachability when directed; ordinary connectivity otherwise |
| `network.breadth_first_path` | Minimum-edge path; ties follow edge-table order |
| `network.shortest_path` | Minimum exact total weight; ties settle by vertex-list order and equal distances keep the first predecessor |
| `network.shortest_cost` | Exact minimum route weight; a missing route is a recoverable data error |

The path calls return a number list and return an empty list when no path
exists. `shortest_cost` instead reports a catchable no-route error. Dijkstra's
algorithm accepts zero-weight edges, rejects negative weights, and reports
checked Number overflow rather than wrapping. Components are always weak
components—even for directed graphs—so two vertices belong together if a path
exists between them after ignoring edge direction.

The per-call caps are 128 vertices, 256 edge rows, 512 stored arcs, and a
400,000-step graph-prototype work allowance. A conservative estimate is
charged up front to the interpreter's shared run-step budget before table
extraction and graph construction; table reads and returned lists also use
their existing shared budgets. Calls reconstruct a bounded graph from their
inputs each time: there is no graph alias, mutation, persistent state, file,
network, or host access.

Run the route-planning example with the opt-in feature:

```sh
cargo run --locked --no-default-features --features candidate-graph-library -- check examples/candidates/network-route-planning.vilok
cargo run --locked --no-default-features --features candidate-graph-library -- run examples/candidates/network-route-planning.vilok
```

The example models one-way delivery links. Its cheapest route from 101 to 450
is `101, 310, 205, 450`, with exact total weight `5`; breadth-first search
instead returns `101, 205, 450`, because it minimizes edge count rather than
weight. Vertex 999 is isolated. A default build rejects the candidate names.
