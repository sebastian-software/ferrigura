// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{SourceStartup, pipeline::Stage};
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::{Error, Graph, Point};

#[derive(Deserialize)]
pub struct FirstRoutingScenario {
    graph: Graph,
    seed: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FirstRoutingReceipt {
    status: &'static str,
    before: Geometry,
    after: Option<Geometry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Geometry {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    cached_routing_costs: [String; 3],
}

#[derive(Serialize)]
struct Node {
    id: String,
    position: Option<[String; 2]>,
    size: [String; 2],
}

#[derive(Serialize)]
struct Edge {
    id: String,
    from: String,
    to: String,
    ports: Option<[[String; 2]; 2]>,
    points: Vec<[String; 2]>,
    curve: bool,
}

/// Observes the first routed geometry from Ferrigura's measured input.
/// The baseline also exposes the exact state at the preceding Rescale boundary.
///
/// # Errors
/// Returns an error if translation or the native pipeline fails before Rescale,
/// or if first routing reports an error other than an unsupported graph.
pub fn first_routing_checkpoint(input: FirstRoutingScenario) -> Result<impl Serialize, Error> {
    let mut placed = SourceStartup::new(
        GraphArena::from_layout_graph(LayoutGraph::translate(&input.graph)?),
        input.seed,
    );
    placed.run_through(Stage::Rescale)?;
    let before = geometry(&placed.arena);

    let mut routed = SourceStartup::new(
        GraphArena::from_layout_graph(LayoutGraph::translate(&input.graph)?),
        input.seed,
    );
    let (status, after) = match routed.run_through(Stage::EdgeRouting) {
        Ok(()) => ("routed", Some(geometry(&routed.arena))),
        Err(Error::UnsupportedGraph) => ("pendingNativeRouting", None),
        Err(other) => return Err(other),
    };
    Ok(FirstRoutingReceipt {
        status,
        before,
        after,
    })
}

fn geometry(arena: &GraphArena) -> Geometry {
    let view = arena.view(arena.root());
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id.to_string();
    let costs = view.routing_costs;
    Geometry {
        nodes: view
            .nodes
            .iter()
            .map(|&slot| {
                let body = &arena.ordered_graph.nodes[slot];
                Node {
                    id: id(slot),
                    position: arena.node_state[slot].top_left.map(point),
                    size: [body.width, body.height].map(bits),
                }
            })
            .collect(),
        edges: view
            .edges
            .iter()
            .map(|&slot| {
                let edge = &arena.ordered_graph.edges[slot];
                let points = arena.edge_routes.get(&slot).map_or(&[][..], Vec::as_slice);
                Edge {
                    id: edge.id.to_string(),
                    from: id(edge.from),
                    to: id(edge.to),
                    ports: points
                        .first()
                        .zip(points.last())
                        .map(|(&from, &to)| [point(from), point(to)]),
                    points: points.iter().copied().map(point).collect(),
                    curve: edge.is_curve,
                }
            })
            .collect(),
        cached_routing_costs: [costs.crossing, costs.turn, costs.non_center_port].map(bits),
    }
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn point(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}
