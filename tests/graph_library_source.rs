#![forbid(unsafe_code)]
#[cfg(feature = "candidate-graph-library")]
use std::process::Command;

const SOURCE: &str = include_str!("../examples/candidates/network-route-planning.vilok");
#[cfg(feature = "candidate-graph-library")]
const EXPECTED: &[u8] =
    b"5\n5\n1\n205, 310\n2\nyes\nno\n101, 205, 450\n101, 310, 205, 450\n5\n999\n";

fn play(source: &str) -> vilok::web::play::PlayResult {
    vilok::web::play::run(source, "", 4096)
}

#[cfg(feature = "candidate-graph-library")]
fn execute(source: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    vilok::engine::check(source)?.run(&mut &b""[..], &mut output)?;
    Ok(output)
}

#[test]
#[cfg(not(feature = "candidate-graph-library"))]
fn candidate_names_stay_disabled_by_default() {
    let result = play(SOURCE);
    assert!(!result.ok);
    assert!(result.output.is_empty());
    assert!(result.message.contains("network.vertex_count"));
}

#[cfg(feature = "candidate-graph-library")]
#[test]
fn route_planning_example_matches_native_and_playground() {
    let native = Command::new(env!("CARGO_BIN_EXE_vilok"))
        .args(["run", "examples/candidates/network-route-planning.vilok"])
        .output()
        .unwrap();
    let web = play(SOURCE);
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    assert!(web.ok, "{}", web.message);
    assert_eq!(native.stdout, EXPECTED);
    assert_eq!(web.output, EXPECTED);
}

#[cfg(feature = "candidate-graph-library")]
#[test]
fn candidate_input_errors_are_checked_or_recoverable() {
    use vilok::engine::check;

    let prefix = r#"set locations to list of 1, 2, 3
set roads to table
column source as number
column target as number
column weight as number
end table
"#;
    let malformed = format!(
        "{prefix}set malformed to table\ncolumn source as number\ncolumn target as number\ncolumn weight as text\nend table\ntry\n    set answer to library network.vertex_count using locations, malformed, yes\notherwise\n    show \"bad schema\"\nend try"
    );
    assert_eq!(execute(&malformed).unwrap(), b"bad schema\n");

    let duplicate_vertex = format!(
        "{prefix}set duplicate_ids to list of 1, 1\ntry\n    set answer to library network.vertex_count using duplicate_ids, roads, yes\notherwise\n    show \"duplicate vertex\"\nend try"
    );
    assert_eq!(execute(&duplicate_vertex).unwrap(), b"duplicate vertex\n");

    let malformed_edges = format!(
        "{prefix}set locations to list of 1, 2\nadd row 1, 3, 3 to roads\ntry\n    set answer to library network.shortest_cost using locations, roads, yes, 1, 2\notherwise\n    show \"unknown vertex\"\nend try"
    );
    assert_eq!(execute(&malformed_edges).unwrap(), b"unknown vertex\n");

    for weight in ["-3", "3"] {
        let edges = if weight == "3" {
            "add row 1, 2, 3 to roads\nadd row 1, 2, 3 to roads\n"
        } else {
            "add row 1, 2, -3 to roads\n"
        };
        let source = format!(
            "{prefix}set locations to list of 1, 2\n{edges}try\n    set answer to library network.shortest_cost using locations, roads, yes, 1, 2\notherwise\n    show \"invalid edge\"\nend try"
        );
        assert_eq!(execute(&source).unwrap(), b"invalid edge\n");
    }

    let missing_route = format!(
        "{prefix}set locations to list of 1, 2, 3\ntry\n    set cost to library network.shortest_cost using locations, roads, yes, 3, 1\notherwise\n    show \"no route\"\nend try"
    );
    assert_eq!(execute(&missing_route).unwrap(), b"no route\n");

    let undirected = r#"set locations to list of 1, 2
set roads to table
column source as number
column target as number
column weight as number
end table
add row 1, 2, 0 to roads
show library network.degree using locations, roads, no, 2
show library network.reachable using locations, roads, no, 2, 1
show library network.shortest_path using locations, roads, no, 2, 1
show library network.component_count using locations, roads, no"#;
    assert_eq!(execute(undirected).unwrap(), b"1\nyes\n2, 1\n1\n");

    let overflowing = r#"set locations to list of 1, 2, 3
set roads to table
column source as number
column target as number
column weight as number
end table
add row 1, 2, 9223372036854775807 to roads
add row 2, 3, 9223372036854775807 to roads
try
    set cost to library network.shortest_cost using locations, roads, yes, 1, 3
otherwise
    show "overflow"
end try"#;
    assert_eq!(execute(overflowing).unwrap(), b"overflow\n");

    let unsupported_schema = format!(
        "{prefix}set malformed to table\ncolumn source as number\ncolumn target as number\ncolumn weight as number\ncolumn memo as text\nend table\nshow library network.vertex_count using locations, malformed, yes"
    );
    let checked_schema = check(&unsupported_schema);
    assert!(checked_schema.is_ok(), "{:?}", checked_schema.err());
    assert!(execute(&unsupported_schema).is_err());

    let ids = (0..=128)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let oversized = format!(
        "set locations to list of {ids}\nset roads to table\ncolumn source as number\ncolumn target as number\ncolumn weight as number\nend table\nset total_vertices to library network.vertex_count using locations, roads, yes"
    );
    assert!(
        check(&oversized)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .is_err()
    );

    let edge_rows = (0..=256)
        .map(|row| format!("add row 1, 1, {row} to roads\n"))
        .collect::<String>();
    let too_many_edges = format!(
        "set locations to list of 1\nset roads to table\ncolumn source as number\ncolumn target as number\ncolumn weight as number\nend table\n{edge_rows}set count to library network.vertex_count using locations, roads, yes"
    );
    assert!(
        check(&too_many_edges)
            .unwrap()
            .run(&mut &b""[..], &mut Vec::new())
            .is_err()
    );

    let vertices = (0..128)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mut input = format!(
        "set locations to list of {vertices}\nset roads to table\ncolumn source as number\ncolumn target as number\ncolumn weight as number\nend table\n"
    );
    for source in 0..128 {
        input.push_str(&format!(
            "add row {source}, {}, 1 to roads\n",
            (source + 1) % 128
        ));
        input.push_str(&format!(
            "add row {source}, {}, 1 to roads\n",
            (source + 2) % 128
        ));
    }
    for suffix in [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
    ] {
        input.push_str(&format!(
            "set count_{suffix} to library network.vertex_count using locations, roads, yes\n"
        ));
    }
    input.push_str("show \"finished\"");
    let mut output = Vec::new();
    let error = check(&input)
        .unwrap()
        .run(&mut &b""[..], &mut output)
        .expect_err("cumulative calls across the repeated network.vertex_count calls should exhaust the run's shared list-step budget");
    assert!(
        error.contains("list steps"),
        "expected the run's list-step budget-exhaustion diagnostic, got: {error}"
    );
    assert!(
        output.is_empty(),
        "expected no output once the budget was exhausted partway through the repeated calls, got: {:?}",
        String::from_utf8_lossy(&output)
    );
}

#[cfg(feature = "candidate-graph-library")]
#[test]
fn weak_component_query_crosses_self_loop_and_reverse_edge() {
    // network.component_count/component_members compute weak (undirected)
    // connectivity even on a directed graph: a self-loop (source == target)
    // contributes no cross-vertex adjacency, and an explicit reverse edge
    // pair (1 -> 2 and 2 -> 1, two distinct directed arcs, not a duplicate)
    // must still merge 1 and 2 into one weak component. Vertex 3 stays its
    // own component. Sizes here are ordinary and well within the supported
    // MAX_VERTICES/MAX_EDGES bounds.
    let source = r#"set locations to list of 1, 2, 3
set roads to table
column source as number
column target as number
column weight as number
end table
add row 1, 1, 0 to roads
add row 1, 2, 1 to roads
add row 2, 1, 1 to roads
show library network.component_count using locations, roads, yes
show library network.component_members using locations, roads, yes, 1
show library network.component_members using locations, roads, yes, 3"#;
    assert_eq!(execute(source).unwrap(), b"2\n1, 2\n3\n".to_vec());
}
