// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::fast_hash::FastHashMap;
use crate::layout_graph::LayoutGraph;
use crate::layout_graph::source_views::{HierarchyId, HierarchyView};
use crate::{Edge, Graph, Node};

#[cfg(test)]
mod tests;

/// A direct source edge-order or route-flavor selection witness.
#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SourceRouteFlavorScenario {
    Order {
        nodes: Vec<[String; 4]>,
        edges: Vec<[usize; 2]>,
        order: Vec<usize>,
        clustered: Vec<usize>,
        ranked: Vec<usize>,
        flavor: SourceRouteFlavor,
    },
    Responses {
        declared: Vec<SourceRouteFlavor>,
        responses: Vec<FlavorResponse>,
        optional_tree_fallback: bool,
    },
}

/// A captured result from an already joined flavor worker.
#[derive(Deserialize)]
pub struct FlavorResponse {
    flavor: SourceRouteFlavor,
    id: usize,
    distance: String,
    error: Option<String>,
    effect: Option<String>,
}

/// Compares source order, float distances, filtering and declared-order ties.
///
/// # Errors
/// Returns an error for malformed witness data.
pub fn source_route_flavor_checkpoints(
    inputs: Vec<SourceRouteFlavorScenario>,
) -> Result<Vec<Value>, Error> {
    inputs.into_iter().map(observe).collect()
}

fn observe(input: SourceRouteFlavorScenario) -> Result<Value, Error> {
    match input {
        SourceRouteFlavorScenario::Order {
            nodes,
            edges,
            order,
            clustered,
            ranked,
            flavor,
        } => observe_order(nodes, edges, order, clustered, ranked, flavor),
        SourceRouteFlavorScenario::Responses {
            declared,
            responses,
            optional_tree_fallback,
        } => observe_responses(declared, responses, optional_tree_fallback),
    }
}

fn observe_order(
    nodes: Vec<[String; 4]>,
    edges: Vec<[usize; 2]>,
    mut order: Vec<usize>,
    clustered: Vec<usize>,
    ranked: Vec<usize>,
    flavor: SourceRouteFlavor,
) -> Result<Value, Error> {
    let input = Graph {
        direction: None,
        nodes: (0..nodes.len())
            .map(|index| Node {
                id: format!("n{index}"),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .into_iter()
            .enumerate()
            .map(|(index, [from, to])| Edge {
                id: format!("e{index}"),
                source: format!("n{from}"),
                target: format!("n{to}"),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input)?);
    for (slot, [x, y, width, height]) in nodes.into_iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point {
            x: from_bits(&x)?,
            y: from_bits(&y)?,
        });
        arena.ordered_graph.nodes[slot].width = from_bits(&width)?;
        arena.ordered_graph.nodes[slot].height = from_bits(&height)?;
    }
    if !ranked.is_empty() {
        let hierarchy = HierarchyId(arena.hierarchy_records.len());
        arena.hierarchy_records.push(HierarchyView::default());
        for index in ranked {
            arena
                .node_state
                .get_mut(index)
                .ok_or(Error::InvalidGraph)?
                .hierarchy = Some(hierarchy);
        }
    }
    let distances = order
        .iter()
        .map(|&edge| float_bits(arena.source_route_edge_distance(edge)))
        .collect::<Vec<_>>();
    arena.sort_source_route_edges(flavor, &mut order, &clustered.into_iter().collect())?;
    let flavors = arena
        .source_route_flavors(arena.root())
        .iter()
        .map(|flavor| flavor.as_go_str())
        .collect::<Vec<_>>();
    Ok(json!({"flavors":flavors,"order":order,"distances":distances}))
}

fn observe_responses(
    declared: Vec<SourceRouteFlavor>,
    responses: Vec<FlavorResponse>,
    optional_tree_fallback: bool,
) -> Result<Value, Error> {
    let responses = responses
        .into_iter()
        .map(|input| {
            let result = if let Some(error) = input.error {
                Err(parse_error(&error)?)
            } else {
                Ok(SourceRouteFlavorCandidate {
                    distance: from_bits(&input.distance)?,
                    value: (input.id, input.effect),
                })
            };
            Ok(SourceRouteFlavorResponse {
                flavor: input.flavor,
                result,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let responses: Vec<_> = responses
        .into_iter()
        .filter(|entry| {
            !optional_tree_fallback
                || !matches!(entry.result, Err(SourceRouteFlavorError::SearchLimit))
        })
        .collect();
    let mut successful = if optional_tree_fallback && responses.is_empty() {
        FastHashMap::default()
    } else {
        match successful_source_route_flavor_responses(responses) {
            Ok(successful) => successful,
            Err(error) => {
                return Ok(
                    json!({"error":error_name(error), "visits":[], "winner":null, "successful":[]}),
                );
            }
        }
    };
    let mut successes = successful
        .iter()
        .map(|(flavor, candidate)| {
            (
                flavor.as_go_str(),
                candidate.value.0,
                float_bits(candidate.distance),
            )
        })
        .collect::<Vec<_>>();
    successes.sort_unstable_by_key(|row| row.0);
    let mut visits = Vec::new();
    let result = select_source_route_flavor(&declared, &mut successful, |value| {
        visits.push(value.0);
        match value.1.as_deref() {
            Some("reject") => Ok(false),
            Some("error") => Err(SourceRouteFlavorError::Other(Error::InvalidGraph)),
            _ => Ok(true),
        }
    });
    let (winner, error) = match result {
        Ok(winning) => (winning.map(SourceRouteFlavor::as_go_str), None),
        Err(error) => (None, Some(error_name(error))),
    };
    Ok(json!({"error":error, "visits":visits,"winner":winner,"successful":successes}))
}

fn parse_error(raw: &str) -> Result<SourceRouteFlavorError, Error> {
    let error = match raw {
        "aggregateLimit" => SourceRouteFlavorError::AggregateLimit,
        "searchLimit" => SourceRouteFlavorError::SearchLimit,
        "invalid" => SourceRouteFlavorError::Other(Error::InvalidGraph),
        "unsupported" => SourceRouteFlavorError::Other(Error::UnsupportedGraph),
        "cancelled" => SourceRouteFlavorError::Other(Error::Cancelled),
        _ => return Err(Error::InvalidGraph),
    };
    Ok(error)
}

fn error_name(error: SourceRouteFlavorError) -> &'static str {
    match error {
        SourceRouteFlavorError::AggregateLimit => "aggregateLimit",
        SourceRouteFlavorError::SearchLimit => "searchLimit",
        SourceRouteFlavorError::NoResponses => "noResponses",
        SourceRouteFlavorError::WorkerPanic(_) => "workerPanic",
        SourceRouteFlavorError::Other(Error::UnsupportedGraph) => "unsupported",
        SourceRouteFlavorError::Other(Error::Cancelled) => "cancelled",
        SourceRouteFlavorError::Other(_) => "invalid",
    }
}

fn from_bits(raw: &str) -> Result<f64, Error> {
    u64::from_str_radix(raw, 16)
        .map(f64::from_bits)
        .map_err(|_| Error::InvalidGraph)
}

fn float_bits(value: f64) -> String {
    if value.is_nan() {
        "nan".into()
    } else {
        format!("{:016x}", value.to_bits())
    }
}
