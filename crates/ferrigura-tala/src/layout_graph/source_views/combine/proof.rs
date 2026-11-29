// SPDX-License-Identifier: MPL-2.0
// Live-Go witness for the source CombineSubgraphs operation.

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{GraphArena, ViewId};
use crate::layout_graph::source_views::{EdgeEndpointLabels, EdgeLabelState};
use crate::layout_graph::{Label, LayoutEdge, LayoutGraph, LayoutNode, PackingDecoration, Shape};
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::D2ShapeKind;
use crate::quality::Box;
use crate::route_output::Anchor;
use crate::{Error, Point};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ScenarioNode {
    id: Option<i64>,
    parent: Option<usize>,
    size: [f64; 2],
    position: Option<Point>,
    fixed: Option<Point>,
    shape: String,
    columns: usize,
    nears: Vec<usize>,
    label: Option<ScenarioCaption>,
    icon: Option<i8>,
    loop_offsets: Option<[f64; 4]>,
    margin: [f64; 4],
    is_3d: bool,
    is_multiple: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioCaption {
    size: [f64; 2],
    position: i8,
    fixed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioEdge {
    endpoints: [usize; 2],
    points: Vec<Point>,
    label: Option<ScenarioEdgeLabel>,
    arrowheads: Option<[String; 2]>,
    #[serde(default)]
    endpoint_labels: [Option<[f64; 2]>; 2],
    #[serde(default)]
    endpoint_label_text: [Option<String>; 2],
    stroke_width: Option<i32>,
    #[serde(default)]
    appearance: Option<crate::ovg_seed::flat_search::Appearance>,
    #[serde(default)]
    reversed_for_layout: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioEdgeLabel {
    size: [f64; 2],
    anchor: Anchor,
    percentage: f64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ScenarioView {
    nodes: Vec<usize>,
    edges: Vec<usize>,
    independent: bool,
}

/// Source positioned nodes, routes and ordered graph membership before combining.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombineSubgraphScenario {
    nodes: Vec<ScenarioNode>,
    edges: Vec<ScenarioEdge>,
    master: ScenarioView,
    components: Vec<ScenarioView>,
    obstacles: Vec<Box>,
    #[serde(default)]
    no_container_rows: bool,
    #[serde(default)]
    cancel_at: Option<usize>,
    #[serde(default)]
    observe_bounds: bool,
}

type ObservedBounds = [Option<[String; 4]>; 2];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CombineObservation {
    status: &'static str,
    nodes: Vec<usize>,
    edges: Vec<usize>,
    positions: Vec<Option<[String; 2]>>,
    routes: Vec<Vec<[String; 2]>>,
    owners: Vec<Option<usize>>,
    polls: usize,
    work: Option<i64>,
    snapshot_work: Option<i64>,
    component_bounds: Option<Vec<ObservedBounds>>,
    packed_bounds: Option<ObservedBounds>,
}

impl CombineSubgraphScenario {
    pub(super) fn run(self) -> Result<CombineObservation, Error> {
        let (mut arena, components) = self.arena()?;
        let master = arena.root();
        let component_bounds = self.observe_bounds.then(|| {
            components
                .iter()
                .map(|&component| describe_bounds(&arena, component))
                .collect()
        });
        let polls = Cell::new(0);
        let poll = || {
            let current = polls.get() + 1;
            polls.set(current);
            self.cancel_at
                .filter(|&at| current >= at)
                .map(|_| CancelReason::Cancelled)
        };
        let mut work = None;
        let mut snapshot_work = None;
        let result = arena.combine_subgraphs_observed(
            master,
            &components,
            &self.obstacles,
            Cancellation::Poll(&poll),
            |combine, snapshot| {
                work = Some(combine);
                snapshot_work = snapshot;
            },
        );
        let packed_bounds = self
            .observe_bounds
            .then(|| {
                result
                    .as_ref()
                    .ok()
                    .map(|&packed| describe_bounds(&arena, packed))
            })
            .flatten();
        let (status, nodes, edges) = match result {
            Ok(combined) => (
                "ok",
                arena.view(combined).nodes.clone(),
                arena.view(combined).edges.clone(),
            ),
            Err(error) => (
                match error {
                    Error::Cancelled => "cancelled",
                    Error::WorkLimit => "limit",
                    _ => "invalid",
                },
                Vec::new(),
                Vec::new(),
            ),
        };
        Ok(CombineObservation {
            status,
            nodes,
            edges,
            positions: arena
                .node_state
                .iter()
                .map(|state| state.top_left.map(point_bits))
                .collect(),
            routes: (0..self.edges.len())
                .map(|slot| {
                    arena.edge_routes[&slot]
                        .iter()
                        .copied()
                        .map(point_bits)
                        .collect()
                })
                .collect(),
            owners: arena
                .node_state
                .iter()
                .map(|state| state.graph.map(|view| view.0))
                .collect(),
            polls: polls.get(),
            work,
            snapshot_work,
            component_bounds,
            packed_bounds,
        })
    }

    pub(in crate::layout_graph::source_views) fn arena(
        &self,
    ) -> Result<(GraphArena, Vec<ViewId>), Error> {
        let mut graph = LayoutGraph {
            direction: None,
            roots: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
        };
        for (slot, node) in self.nodes.iter().enumerate() {
            graph.nodes.push(LayoutNode {
                id: node.id.unwrap_or(slot as i64 + 1),
                input_index: slot,
                absolute_id: slot.to_string(),
                parent: node.parent,
                children: Vec::new(),
                incident_edges: Vec::new(),
                direction: None,
                shape: Shape::Square,
                width: node.size[0],
                height: node.size[1],
                label: node.label.as_ref().map(|label| label_from_size(label.size)),
                desired_width: None,
                desired_height: None,
                fixed_top_left: node.fixed,
                packing_decoration: PackingDecoration {
                    label_position_fixed: node.label.as_ref().is_some_and(|label| label.fixed),
                    icon_position_fixed: node.icon.is_some(),
                    is_3d: node.is_3d,
                    is_multiple: node.is_multiple,
                    ..Default::default()
                },
            });
        }
        for (slot, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node.parent {
                graph
                    .nodes
                    .get_mut(parent)
                    .ok_or(Error::InvalidGraph)?
                    .children
                    .push(slot);
            } else if !self.no_container_rows {
                graph.roots.push(slot);
            }
        }
        for (slot, edge) in self.edges.iter().enumerate() {
            let [from, to] = edge.endpoints;
            graph.edges.push(LayoutEdge {
                id: slot as i64 + 1000,
                absolute_id: slot.to_string(),
                from,
                to,
                source_arrow: false,
                target_arrow: true,
                reversed_for_layout: edge.reversed_for_layout,
                min_width: 0.0,
                min_height: 0.0,
                label: edge.label.as_ref().map(|label| label_from_size(label.size)),
                is_curve: false,
                border_radius: None,
            });
            graph
                .nodes
                .get_mut(from)
                .ok_or(Error::InvalidGraph)?
                .incident_edges
                .push(slot);
            if to != from {
                graph
                    .nodes
                    .get_mut(to)
                    .ok_or(Error::InvalidGraph)?
                    .incident_edges
                    .push(slot);
            }
        }
        let mut arena = GraphArena::from_layout_graph(graph);
        let master = arena.root();
        for (slot, node) in self.nodes.iter().enumerate() {
            let state = &mut arena.node_state[slot];
            state.top_left = node.position;
            state.nears.extend(node.nears.iter().copied());
            let [top, right, bottom, left] = node.margin;
            state.margin = [left, top, right, bottom];
            state.loop_offsets = node.loop_offsets;
            state.source_shape = D2ShapeKind::from_type_name(&node.shape);
            state.source_shape_is_unset = node.shape.is_empty();
            state.table_columns = node.columns;
            arena.set_decoration_positions(
                slot,
                node.label.as_ref().map(|label| label.position),
                node.icon,
            );
        }
        for (slot, edge) in self.edges.iter().enumerate() {
            arena.edge_routes.insert(slot, edge.points.clone());
            if let Some(arrowheads) = &edge.arrowheads {
                arena.edge_arrowheads.insert(slot, arrowheads.clone());
            }
            if edge.appearance.is_some() || edge.endpoint_label_text.iter().any(Option::is_some) {
                arena.edge_route_metadata.insert(
                    slot,
                    crate::layout_graph::source_views::EdgeRouteMetadata {
                        appearance: edge.appearance.clone().unwrap_or_default(),
                        endpoint_text: edge.endpoint_label_text.clone(),
                        label_has_fill: false,
                    },
                );
            }
            if edge.stroke_width.is_some()
                || edge.endpoint_labels.iter().any(Option::is_some)
                || edge.endpoint_label_text.iter().any(Option::is_some)
            {
                arena.edge_endpoint_labels.insert(
                    slot,
                    EdgeEndpointLabels::from_authored(
                        edge.endpoint_labels,
                        edge.stroke_width,
                        edge.endpoint_label_text
                            .each_ref()
                            .map(|text| text.as_deref()),
                    ),
                );
            }
            if let Some(label) = &edge.label {
                arena.edge_labels.insert(
                    slot,
                    EdgeLabelState {
                        anchor: Some(label.anchor),
                        percentage: label.percentage,
                        fixed: true,
                    },
                );
            }
        }
        bind_view(&mut arena, master, &self.master)?;
        let mut views = Vec::with_capacity(self.components.len());
        for component in &self.components {
            let view = arena.new_view();
            if !component.independent {
                arena.copy_entities_from(view, master);
            }
            bind_view(&mut arena, view, component)?;
            views.push(view);
        }
        Ok((arena, views))
    }
}

fn bind_view(arena: &mut GraphArena, view: ViewId, input: &ScenarioView) -> Result<(), Error> {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for &node in &input.nodes {
        arena
            .node_state
            .get_mut(node)
            .ok_or(Error::InvalidGraph)?
            .graph = Some(view);
        nodes.push(node);
    }
    for &edge in &input.edges {
        if edge >= arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        edges.push(edge);
    }
    arena.view_mut(view).nodes = nodes;
    arena.view_mut(view).edges = edges;
    Ok(())
}

fn label_from_size([width, height]: [f64; 2]) -> Label {
    Label {
        text: "caption".into(),
        width,
        height,
    }
}

fn describe_bounds(arena: &GraphArena, view: ViewId) -> ObservedBounds {
    [true, false].map(|round| {
        arena
            .source_graph_bounds(view, round)
            .ok()
            .map(|[min, max]| {
                let [x1, y1] = point_bits(min);
                let [x2, y2] = point_bits(max);
                [x1, y1, x2, y2]
            })
    })
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(|value| {
        format!(
            "{:016x}",
            if value.is_nan() {
                0x7ff8_0000_0000_0000
            } else {
                value.to_bits()
            }
        )
    })
}

/// Captures positions, ordered node/edge views, owners and routes after packing.
/// # Errors
/// Rejects a fixture with missing node or edge slots.
pub fn combine_subgraph_checkpoints(
    input: Vec<CombineSubgraphScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(CombineSubgraphScenario::run)
        .collect::<Result<Vec<_>, _>>()
}
