//! Default-off, pure source adapter for the bounded weighted graph prototype.
use super::*;
use crate::table_prototype::ColumnKind;
use crate::weighted_graph_prototype::{Error as GraphError, Graph, Limits};

const MAX_VERTICES: usize = 128;
const MAX_EDGES: usize = 256;
const MAX_ARCS: usize = 512;
const GRAPH_WORK: usize = 400_000;

fn inputs() -> Vec<Kind> {
    vec![Kind::List(ElementKind::Decimal), Kind::Table, Kind::Boolean]
}

pub(super) fn signature(name: &str) -> Option<(Vec<Kind>, Kind)> {
    let mut parameters = inputs();
    let result = match name {
        "network.vertex_count" | "network.edge_count" | "network.component_count" => Kind::Number,
        "network.degree" | "network.neighbors" | "network.component_members" => {
            parameters.push(Kind::Number);
            if name.ends_with("members") || name.ends_with("neighbors") {
                Kind::List(ElementKind::Decimal)
            } else {
                Kind::Number
            }
        }
        "network.reachable"
        | "network.breadth_first_path"
        | "network.shortest_path"
        | "network.shortest_cost" => {
            parameters.push(Kind::Number);
            parameters.push(Kind::Number);
            if name == "network.reachable" {
                Kind::Boolean
            } else if name == "network.shortest_cost" {
                Kind::Number
            } else {
                Kind::List(ElementKind::Decimal)
            }
        }
        _ => return None,
    };
    Some((parameters, result))
}

fn graph_fault(error: GraphError) -> Fault {
    match error {
        GraphError::Limit => Fault::from("The graph operation exceeded its work or output limit."),
        GraphError::DuplicateNode => Fault::skippable("The vertex list contains a duplicate ID."),
        GraphError::UnknownNode => Fault::skippable("An edge or query names an unknown vertex."),
        GraphError::DuplicateEdge => Fault::skippable("The edge table contains a duplicate edge."),
        GraphError::NegativeWeight => Fault::skippable("Edge weights must be nonnegative."),
        GraphError::Overflow => Fault::skippable("The exact path cost exceeds the Number range."),
    }
}

fn numeric_id(value: Decimal) -> Result<u32, Fault> {
    value
        .to_i64()
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| {
            Fault::skippable("Vertex IDs must be whole numbers from 0 through 4294967295.")
        })
}

fn vertices(value: &Value, budget: &EvalBudget) -> Result<Vec<u32>, Fault> {
    let Value::List(list) = value else {
        return Err("Expected a typed number list of vertex IDs.".into());
    };
    let list = list.borrow();
    if list.len() > MAX_VERTICES {
        return Err(format!("A network may contain at most {MAX_VERTICES} vertices.").into());
    }
    budget
        .lists
        .charge_steps(list.len())
        .map_err(|error| error.to_string())?;
    let mut ids = Vec::new();
    ids.try_reserve_exact(list.len())
        .map_err(|_| Fault::from("Could not reserve network vertices."))?;
    for index in 0..list.len() {
        match list
            .get(index)
            .map_err(|error| Fault::from(error.to_string()))?
        {
            ListElement::Decimal(number) => ids.push(numeric_id(*number)?),
            ListElement::Number(number) => ids.push(u32::try_from(*number).map_err(|_| {
                Fault::skippable("Vertex IDs must be whole numbers from 0 through 4294967295.")
            })?),
            _ => return Err("Vertex IDs must be numbers.".into()),
        }
    }
    Ok(ids)
}

fn work_cost(vertices: usize, edges: usize, directed: bool, query: &str) -> Option<usize> {
    let arcs = edges.checked_mul(if directed { 1 } else { 2 })?;
    let build = vertices
        .checked_mul(vertices)?
        .checked_add(edges.checked_mul(vertices)?.checked_mul(2)?)?
        .checked_add(arcs.checked_mul(arcs)?)?
        .checked_add(edges.checked_mul(2)?)?;
    let linear = |factor: usize| {
        vertices
            .checked_mul(factor)?
            .checked_add(arcs)?
            .checked_add(4)
    };
    let search = match query {
        "network.vertex_count" | "network.edge_count" => 1,
        "network.degree" => vertices.checked_add(1)?,
        "network.neighbors" => linear(1)?,
        "network.component_members" => linear(3)?,
        "network.reachable" => linear(3)?,
        "network.breadth_first_path" => linear(5)?,
        "network.component_count" => vertices
            .checked_mul(vertices)?
            .checked_add(arcs)?
            .checked_add(vertices.checked_mul(3)?)?
            .checked_add(4)?,
        "network.shortest_path" | "network.shortest_cost" => vertices
            .checked_mul(vertices)?
            .checked_add(arcs)?
            .checked_add(vertices.checked_mul(6)?)?
            .checked_add(4)?,
        _ => return None,
    };
    build.checked_add(search)
}

fn checked_graph(args: &[Value], query: &str, budget: &EvalBudget) -> Result<Graph, Fault> {
    let ids = vertices(&args[0], budget)?;
    let Value::Table(table) = &args[1] else {
        return Err("Expected a typed edge table.".into());
    };
    let directed = match &args[2] {
        Value::Boolean(value) => *value,
        _ => return Err("Expected a directed yes/no value.".into()),
    };
    let table = table.borrow();
    let schema = table.csv_model().schema();
    if schema.len() != 3
        || ["source", "target", "weight"].iter().any(|name| {
            schema
                .iter()
                .find(|column| column.name == *name)
                .is_none_or(|column| column.kind != ColumnKind::Number)
        })
    {
        return Err(Fault::skippable(
            "An edge table needs exactly three number columns: source, target, and weight.",
        ));
    }
    let edge_count = table.row_count();
    if edge_count > MAX_EDGES {
        return Err(format!("A network may contain at most {MAX_EDGES} edges.").into());
    }
    let work = work_cost(ids.len(), edge_count, directed, query)
        .ok_or_else(|| Fault::from("Network work estimate overflowed."))?;
    budget
        .lists
        .charge_steps(work)
        .map_err(|error| error.to_string())?;
    let mut edges = Vec::new();
    edges
        .try_reserve_exact(edge_count)
        .map_err(|_| Fault::from("Could not reserve network edges."))?;
    for row in 0..edge_count {
        let row_number = Decimal::from(
            i64::try_from(row + 1).map_err(|_| Fault::from("Edge row index overflowed."))?,
        );
        let source = table.get(row_number, "source", &budget.lists)?;
        let target = table.get(row_number, "target", &budget.lists)?;
        let weight = table.get(row_number, "weight", &budget.lists)?;
        let (Value::Number(source), Value::Number(target), Value::Number(weight)) =
            (source, target, weight)
        else {
            return Err(Fault::skippable(
                "Edge source, target, and weight cells must be numbers.",
            ));
        };
        edges.push((numeric_id(source)?, numeric_id(target)?, weight));
    }
    let graph = Graph::new(
        &ids,
        &edges,
        directed,
        Limits {
            nodes: MAX_VERTICES,
            arcs: MAX_ARCS,
            work: GRAPH_WORK,
            output: MAX_VERTICES,
        },
    )
    .map_err(graph_fault)?;
    Ok(graph)
}

fn number(value: usize) -> Result<Value, Fault> {
    let value = i64::try_from(value).map_err(|_| Fault::from("Network count overflowed."))?;
    Ok(Value::Number(Decimal::from(value)))
}

fn number_list(values: Vec<u32>, budget: &EvalBudget) -> Result<Value, Fault> {
    let mut list = List::new_typed(ElementKind::Decimal, ListLimits::default(), &budget.lists);
    for value in values {
        list.add(ListElement::decimal(Decimal::from(i64::from(value))))
            .map_err(|error| error.to_string())?;
    }
    Ok(Value::List(Rc::new(RefCell::new(list))))
}

pub(super) fn call(name: &str, args: Vec<Value>, budget: &EvalBudget) -> Result<Value, Fault> {
    let graph = checked_graph(&args, name, budget)?;
    let query_id = |index: usize| -> Result<u32, Fault> {
        let Value::Number(value) = &args[index] else {
            return Err("A vertex query needs a number ID.".into());
        };
        numeric_id(*value)
    };
    match name {
        "network.vertex_count" => number(graph.vertex_count()),
        "network.edge_count" => number(graph.edge_count()),
        "network.degree" => number(graph.degree(query_id(3)?).map_err(graph_fault)?),
        "network.neighbors" => {
            number_list(graph.neighbors(query_id(3)?).map_err(graph_fault)?, budget)
        }
        "network.component_count" => number(graph.component_count().map_err(graph_fault)?),
        "network.component_members" => number_list(
            graph.component_members(query_id(3)?).map_err(graph_fault)?,
            budget,
        ),
        "network.reachable" => {
            let source = query_id(3)?;
            let target = query_id(4)?;
            graph
                .reachable(source, target)
                .map(Value::Boolean)
                .map_err(graph_fault)
        }
        "network.breadth_first_path" => {
            let path = graph
                .breadth_first(query_id(3)?, query_id(4)?)
                .map_err(graph_fault)?
                .unwrap_or_default();
            number_list(path, budget)
        }
        "network.shortest_path" => {
            let path = graph
                .shortest(query_id(3)?, query_id(4)?)
                .map_err(graph_fault)?
                .map_or_else(Vec::new, |(_, path)| path);
            number_list(path, budget)
        }
        "network.shortest_cost" => {
            let (cost, _) = graph
                .shortest(query_id(3)?, query_id(4)?)
                .map_err(graph_fault)?
                .ok_or_else(|| Fault::skippable("There is no route between those vertices."))?;
            Ok(Value::Number(cost))
        }
        _ => Err("Unknown graph library function.".into()),
    }
}
