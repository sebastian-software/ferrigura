// SPDX-License-Identifier: MPL-2.0
// Observes the source D2 adapter before seed geometry or positioned routing.

use serde::{Deserialize, Serialize};

use crate::{
    Error, Graph, Point,
    layout_graph::{
        AuthoredEdge, AuthoredEdgeError, AuthoredObjectConstraints, LayoutGraph, MAX_EDGES,
        source_views::GraphArena,
    },
    limits::Cancellation,
    route_output::Anchor,
};

pub(super) mod positioned;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceAuthoredEdgeScenario {
    graph: Graph,
    objects: Vec<AuthoredObjectConstraints>,
    edges: Vec<AuthoredEdge>,
    edge_order: Option<Vec<Option<usize>>>,
    #[serde(default)]
    missing_edges: usize,
    missing_route: Option<[usize; 2]>,
    #[serde(default)]
    positioned: bool,
    #[serde(default)]
    observe_label_geometry: bool,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct EdgeAdapterResult {
    error: Option<AuthoredEdgeError>,
    edges: Vec<EdgeState>,
    incidence: Vec<Vec<usize>>,
    detached: Vec<DetachedState>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct EdgeState {
    id: String,
    key: String,
    endpoints: [usize; 2],
    reversed: bool,
    columns: [Option<usize>; 2],
    arrowheads: [String; 2],
    route: Vec<Point>,
    minimum: [f64; 2],
    label: Option<(Anchor, f64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label_geometry: Option<LabelGeometry>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct LabelGeometry {
    placed: bool,
    percentage: f64,
    origin: Option<Point>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetachedState {
    edge_slot: usize,
    actor_slot: usize,
    destination_id: String,
}

/// Replays source edge preflight and normalizes authored endpoints on the real arena.
/// # Errors
/// Returns an inconsistent measured fixture or object binding error.
pub fn source_authored_edge_checkpoints(
    inputs: Vec<SourceAuthoredEdgeScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(mut input: SourceAuthoredEdgeScenario) -> Result<EdgeAdapterResult, Error> {
    let graph = LayoutGraph::translate(&input.graph)?;
    let mut arena = GraphArena::from_layout_graph(graph);
    arena
        .apply_source_object_constraints(&input.objects, input.positioned, Cancellation::None)
        .map_err(|_| Error::InvalidGraph)?;
    let order = if input.missing_edges != 0 {
        vec![None; input.missing_edges.min(MAX_EDGES + 1)]
    } else {
        input
            .edge_order
            .unwrap_or_else(|| (0..input.edges.len()).map(Some).collect())
    };
    if let Some([edge, count]) = input.missing_route {
        input
            .edges
            .get_mut(edge)
            .ok_or(Error::InvalidGraph)?
            .repeat_missing_route_points(count);
    }
    let detached = match arena.bind_source_authored_edges(
        &input.objects,
        &input.edges,
        &order,
        input.positioned,
        Cancellation::None,
    ) {
        Ok(detached) => detached,
        Err(error) => {
            return Ok(EdgeAdapterResult {
                error: Some(error),
                edges: Vec::new(),
                incidence: Vec::new(),
                detached: Vec::new(),
            });
        }
    };
    let author_slot = |slot: usize| arena.ordered_graph.nodes[slot].input_index;
    let edges = arena
        .ordered_graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| {
            let placement = arena
                .edge_labels
                .get(&slot)
                .and_then(|label| label.anchor.map(|anchor| (anchor, label.percentage)));
            let label_geometry = if input.observe_label_geometry {
                Some(LabelGeometry {
                    placed: placement.is_some(),
                    percentage: placement.map_or(0.0, |(_, percentage)| percentage),
                    origin: if placement.is_some() {
                        arena.source_route_label_top_left(slot)?
                    } else {
                        None
                    },
                })
            } else {
                None
            };
            Ok(EdgeState {
                id: edge.id.to_string(),
                key: edge.absolute_id.clone(),
                endpoints: [author_slot(edge.from), author_slot(edge.to)],
                reversed: edge.reversed_for_layout,
                columns: arena.edge_columns.get(&slot).copied().unwrap_or_default(),
                arrowheads: arena.edge_arrowheads[&slot].clone(),
                route: arena
                    .edge_routes
                    .get(&slot)
                    .map(|points| points.to_vec())
                    .unwrap_or_default(),
                minimum: [edge.min_width, edge.min_height],
                label: placement,
                label_geometry,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let mut incidence = vec![Vec::new(); arena.ordered_graph.nodes.len()];
    for node in &arena.ordered_graph.nodes {
        incidence[node.input_index] = node.incident_edges.clone();
    }
    let detached = detached
        .into_iter()
        .map(|result| DetachedState {
            edge_slot: result.edge_slot,
            actor_slot: author_slot(result.actor_slot),
            destination_id: result.destination_id,
        })
        .collect();
    Ok(EdgeAdapterResult {
        error: None,
        edges,
        incidence,
        detached,
    })
}
