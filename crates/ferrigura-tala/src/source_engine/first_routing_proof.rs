// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{SourceStartup, pipeline::Stage, stages_through};
use crate::layout_graph::{
    LayoutGraph,
    source_views::{
        GraphArena, ViewId,
        route_stage::{graph::VisibilitySnapshot, route_component::ComponentRouteSelection},
    },
};
use crate::limits::Cancellation;
use crate::route_output::{Anchor, LAYOUT_STROKE_WIDTH, RoutedLabel};
use crate::{Error, Graph, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstRoutingScenario {
    graph: Graph,
    seed: i64,
    #[serde(default)]
    through: Option<RoutingProofStage>,
    #[serde(default)]
    snapshots: bool,
}

#[derive(Deserialize)]
enum RoutingProofStage {
    StraightEdgesFallback,
    FixClusterEdgeBranching,
    TraceEdgesToShapeBorder,
    ReorderDuplicates,
    PlaceLabels,
    NudgeEdgeChannels,
    ShortcutEdgeRoutes,
    Normalize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FirstRoutingReceipt {
    status: &'static str,
    before: Geometry,
    after: Option<Geometry>,
    selections: Vec<RoutingSelection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshots: Option<Vec<Snapshot>>,
}

#[derive(Serialize)]
struct Snapshot {
    visibility: VisibilitySnapshot,
    graph: Geometry,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<EdgeLabel>,
}

#[derive(Serialize)]
struct EdgeLabel {
    anchor: Anchor,
    percentage: String,
    center: Option<[String; 2]>,
}

#[derive(Serialize)]
pub(super) struct RoutingSelection {
    nodes: Vec<String>,
    edges: Vec<String>,
    flavor: &'static str,
    distance: Option<String>,
    ports: Vec<SelectedPorts>,
}

#[derive(Serialize)]
struct SelectedPorts {
    edge: String,
    ports: [[String; 2]; 2],
}

impl RoutingSelection {
    pub(super) fn capture(
        arena: &GraphArena,
        view: ViewId,
        selection: ComponentRouteSelection,
    ) -> Self {
        let view = arena.view(view);
        let edge_id = |slot: usize| arena.ordered_graph.edges[slot].id.to_string();
        Self {
            nodes: view
                .nodes
                .iter()
                .map(|&slot| arena.ordered_graph.nodes[slot].id.to_string())
                .collect(),
            edges: view.edges.iter().map(|&slot| edge_id(slot)).collect(),
            flavor: selection.flavor.map_or("", |flavor| flavor.as_go_str()),
            distance: selection.distance.map(bits),
            ports: selection
                .ports
                .into_iter()
                .map(|(edge, ports)| SelectedPorts {
                    edge: edge_id(edge),
                    ports: ports.map(point),
                })
                .collect(),
        }
    }
}

/// Observes the first routed geometry from Ferrigura's measured input.
/// The baseline also exposes the exact state at the preceding Rescale boundary.
/// An opt-in snapshot records the whole graph and the completed subgraph's
/// visibility geometry at the routing callback.
///
/// # Errors
/// Returns an error if translation or the native pipeline fails before Rescale,
/// or if first routing reports an error other than an unsupported graph.
pub fn first_routing_checkpoint(input: FirstRoutingScenario) -> Result<impl Serialize, Error> {
    let initial = GraphArena::from_layout_graph(LayoutGraph::translate(&input.graph)?);
    let placed = SourceStartup::run_seed(
        &initial,
        input.seed,
        Some(stages_through(Stage::Rescale)?),
        Cancellation::None,
        false,
    )?;
    let before = geometry(&placed.arena, false);

    let boundary = match input.through {
        None => Stage::EdgeRouting,
        Some(RoutingProofStage::StraightEdgesFallback) => Stage::StraightEdgesFallback,
        Some(RoutingProofStage::FixClusterEdgeBranching) => Stage::FixClusterEdgeBranching,
        Some(RoutingProofStage::TraceEdgesToShapeBorder) => Stage::TraceEdgesToShapeBorder,
        Some(RoutingProofStage::ReorderDuplicates) => Stage::ReorderDuplicates,
        Some(RoutingProofStage::PlaceLabels) => Stage::PlaceLabels,
        Some(RoutingProofStage::NudgeEdgeChannels) => Stage::NudgeEdgeChannels,
        Some(RoutingProofStage::ShortcutEdgeRoutes) => Stage::ShortcutEdgeRoutes,
        Some(RoutingProofStage::Normalize) => Stage::Normalize,
    };
    let include_labels = matches!(
        boundary,
        Stage::PlaceLabels
            | Stage::NudgeEdgeChannels
            | Stage::ShortcutEdgeRoutes
            | Stage::Normalize
    );
    let (status, after, selections, snapshots) = match SourceStartup::run_seed_with_setup(
        &initial,
        input.seed,
        Some(stages_through(boundary)?),
        Cancellation::None,
        true,
        |stage| {
            stage.store_routing_snapshots = input.snapshots;
            Ok(())
        },
    ) {
        Ok(mut routed) => {
            let snapshots = routed.routing_stage.take_snapshots().map(|snapshots| {
                snapshots
                    .into_iter()
                    .map(|snapshot| Snapshot {
                        visibility: snapshot.visibility,
                        graph: geometry(&snapshot.graph, include_labels),
                    })
                    .collect()
            });
            (
                "routed",
                Some(geometry(&routed.arena, include_labels)),
                routed.routing_selections.unwrap_or_default(),
                input.snapshots.then_some(snapshots.unwrap_or_default()),
            )
        }
        Err(Error::UnsupportedGraph) => ("pendingNativeRouting", None, Vec::new(), None),
        Err(other) => return Err(other),
    };
    Ok(FirstRoutingReceipt {
        status,
        before,
        after,
        selections,
        snapshots,
    })
}

fn geometry(arena: &GraphArena, include_labels: bool) -> Geometry {
    let view = arena.view(arena.root());
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id.to_string();
    let costs = view.routing_costs();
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
                let points = arena
                    .edge_routes
                    .get(&slot)
                    .map_or(&[][..], |points| points.as_slice());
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
                    label: if include_labels {
                        edge_label(arena, slot, points)
                    } else {
                        None
                    },
                }
            })
            .collect(),
        cached_routing_costs: [costs.crossing, costs.turn, costs.non_center_port].map(bits),
    }
}

fn edge_label(arena: &GraphArena, slot: usize, points: &[Point]) -> Option<EdgeLabel> {
    let measured = arena.ordered_graph.edges[slot].label.as_ref()?;
    let state = arena.edge_labels.get(&slot)?;
    let anchor = state.anchor?;
    let label = RoutedLabel {
        anchor,
        percentage: state.percentage,
        width: measured.width,
        height: measured.height,
    };
    let center = label
        .source_top_left(points, LAYOUT_STROKE_WIDTH)
        .map(|top_left| {
            point(Point {
                x: top_left.x + label.width / 2.0,
                y: top_left.y + label.height / 2.0,
            })
        });
    Some(EdgeLabel {
        anchor,
        percentage: bits(state.percentage),
        center,
    })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn point(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}
