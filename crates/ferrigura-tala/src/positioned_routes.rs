// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,patch}.go and
// internal/routing/{standalone_router,coordinator}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::compound::{EdgeCaptionLocation, EdgeCaptionSelection, PositionedNodeCaption};
use crate::flat::{body_box, ordinary_edge};
use crate::labeling::{initialized_caption, place_new_edges};
use crate::layout_graph::{LayoutGraph, Shape};
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS, WorkError, WorkGuard};
use crate::ovg_seed::{PortShape, flat_search, linked_visibility_with_port_shapes};
use crate::route_output::{Anchor, RoutedLabel};
use crate::routing::{LoopOrderEntry, plan_selected_rectangle_loops};
use crate::{Edge, Error, Graph, NodeGeometry, Point};

const MAX_INPUT_EDGES: usize = 50_000;
const MAX_ROUTE_WORK: usize = 50_000_000;
const MAX_COORDINATE: f64 = 1_000_000_000.0;

#[cfg(test)]
mod tests;

/// Positioned node bodies and authored edge routes, in caller order.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PositionedLayout {
    pub nodes: Vec<NodeGeometry>,
    pub edges: Vec<PositionedRoute>,
}

/// A route in authored direction, including its saved caption placement.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedRoute {
    pub id: String,
    pub points: Vec<Point>,
    pub label: Option<PositionedRouteLabel>,
    pub is_curve: bool,
}

/// The saved edge-caption anchor and optional authored route percentage.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct PositionedRouteLabel {
    pub anchor: Anchor,
    pub percentage: Option<f64>,
}

/// Reroutes selected connectors and self-loops on ordinary rectangles in their
/// existing absolute coordinates. Each selection must borrow an edge from `graph.edges`.
/// Existing routes and saved captions reserve space while new routes are found.
///
/// # Errors
/// Returns an error for invalid selections, incomplete positioned geometry,
/// unsupported routing topology, exhausted work, or cancellation. The complete
/// patch is prepared before any selected edge is updated.
pub fn route_edges(
    graph: &Graph,
    layout: &mut PositionedLayout,
    requested: &[&Edge],
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let requested = requested_indices(graph, requested)?;
    let guard = WorkGuard::new(cancellation, "RouteEdges", i64::MAX)
        .map_err(WorkError::into_layout_error)?;
    let prepared = Prepared::new(graph, layout, &requested, &guard)?;
    if requested.is_empty() {
        return Ok(());
    }
    let patch = prepared.route(&requested, &guard, cancellation)?;
    guard.finish().map_err(WorkError::into_layout_error)?;
    for update in patch {
        let edge = &mut layout.edges[update.slot];
        edge.points = update.points;
        edge.is_curve = false;
        if let Some(label) = update.label {
            edge.label = Some(label);
        }
    }
    Ok(())
}

fn requested_indices(graph: &Graph, requested: &[&Edge]) -> Result<Vec<usize>, Error> {
    if requested.len() > MAX_INPUT_EDGES {
        return Err(Error::WorkLimit);
    }
    let mut seen = HashSet::with_capacity(requested.len());
    for &edge in requested {
        if !seen.insert(std::ptr::from_ref(edge)) {
            return Err(Error::InvalidGraph);
        }
    }
    if graph.edges.len() > MAX_INPUT_EDGES {
        return Err(Error::WorkLimit);
    }
    if requested.len() > graph.edges.len() {
        return Err(Error::InvalidGraph);
    }
    let slots: HashMap<_, _> = graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (std::ptr::from_ref(edge), slot))
        .collect();
    requested
        .iter()
        .map(|&edge| {
            slots
                .get(&std::ptr::from_ref(edge))
                .copied()
                .ok_or(Error::InvalidGraph)
        })
        .collect()
}

struct Prepared {
    graph: LayoutGraph,
    nodes: Vec<NodeGeometry>,
    edge_slots: Vec<usize>,
    paths: Vec<Vec<Point>>,
    locations: Vec<Option<EdgeCaptionLocation>>,
    selected: Vec<bool>,
}

struct RouteUpdate {
    slot: usize,
    points: Vec<Point>,
    label: Option<PositionedRouteLabel>,
}

impl Prepared {
    fn new(
        input: &Graph,
        layout: &PositionedLayout,
        requested: &[usize],
        guard: &WorkGuard<'_>,
    ) -> Result<Self, Error> {
        let graph = LayoutGraph::translate(input)?;
        if input.nodes.len() != layout.nodes.len() || input.edges.len() != layout.edges.len() {
            return Err(Error::InvalidGraph);
        }
        let node_slots = index_by_id(layout.nodes.iter().map(|node| node.id.as_str()))?;
        let edge_slots = index_by_id(layout.edges.iter().map(|edge| edge.id.as_str()))?;
        let mut nodes = Vec::with_capacity(layout.nodes.len());
        for node in &graph.nodes {
            guard.check().map_err(WorkError::into_layout_error)?;
            let id = input.nodes[node.input_index].id.as_str();
            let body = &layout.nodes[*node_slots.get(id).ok_or(Error::InvalidGraph)?];
            validate_body(body)?;
            nodes.push(body.clone());
        }
        let edge_slots = input
            .edges
            .iter()
            .map(|edge| {
                edge_slots
                    .get(edge.id.as_str())
                    .copied()
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut selected = vec![false; input.edges.len()];
        for &edge in requested {
            selected[edge] = true;
        }
        let (mut paths, mut locations) = (Vec::new(), Vec::new());
        let mut total_points = 0_usize;
        for (index, (&slot, edge)) in edge_slots.iter().zip(&graph.edges).enumerate() {
            guard.check().map_err(WorkError::into_layout_error)?;
            let existing = &layout.edges[slot];
            total_points = total_points.saturating_add(existing.points.len());
            if total_points > MAX_POSITIONED_ROUTE_POINTS {
                return Err(Error::WorkLimit);
            }
            validate_path(&existing.points, existing.is_curve)?;
            if !requested.is_empty() && !selected[index] && existing.points.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            let location = existing
                .label
                .map(|label| input_label_location(label, edge.reversed_for_layout))
                .transpose()?;
            let mut points = existing.points.clone();
            if edge.reversed_for_layout {
                points.reverse();
            }
            paths.push(points);
            locations.push(location);
        }
        if !requested.is_empty()
            && (input.nodes.iter().any(|node| node.is_group)
                || graph.nodes.iter().any(|node| {
                    node.parent.is_some()
                        || !node.children.is_empty()
                        || node.shape != Shape::Square
                }))
        {
            return Err(Error::UnsupportedGraph);
        }
        Ok(Self {
            graph,
            nodes,
            edge_slots,
            paths,
            locations,
            selected,
        })
    }

    fn route(
        mut self,
        requested: &[usize],
        guard: &WorkGuard<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<RouteUpdate>, Error> {
        let mut work = MAX_ROUTE_WORK;
        self.plan_loops(requested, guard)?;
        let connectors = self
            .graph
            .edges
            .iter()
            .map(|edge| ordinary_edge([edge.from, edge.to], [edge.source_arrow, edge.target_arrow]))
            .collect::<Vec<_>>();
        let bodies = self.nodes.iter().map(body_box).collect::<Vec<_>>();
        let node_captions = self
            .graph
            .nodes
            .iter()
            .zip(&bodies)
            .map(|(node, &body)| {
                node.label.as_ref().map(|label| PositionedNodeCaption {
                    bounds: initialized_caption(body, PortShape::Square, label, false),
                    outside: false,
                })
            })
            .collect::<Vec<_>>();
        self.search(requested, &connectors, &node_captions, &mut work)?;
        guard.check().map_err(WorkError::into_layout_error)?;
        crate::balance::balance_selected(
            &self.nodes,
            &mut self.paths,
            &self.selected,
            requested,
            |index| {
                let edge = &self.graph.edges[index];
                edge.from == edge.to
            },
            &mut work,
        )?;
        let labeled = self
            .graph
            .edges
            .iter()
            .map(|edge| edge.label.is_some())
            .collect::<Vec<_>>();
        flat_search::reorder_duplicate_routes_for_selection(
            &connectors,
            &mut self.paths,
            &labeled,
            None,
            Some(requested),
            &mut work,
            cancellation,
        )?;
        let captions = EdgeCaptionSelection {
            requested: requested.to_vec(),
            edge_locations: self.locations,
            node_captions,
            node_icons: Vec::new(),
            arrowhead_boxes: Vec::new(),
        };
        let labels = place_new_edges(
            &self.graph,
            &bodies,
            &self.paths,
            &[],
            &captions,
            cancellation,
        )?;
        let obstacles = labels
            .edge_boxes
            .iter()
            .flatten()
            .chain(
                captions
                    .node_captions
                    .iter()
                    .flatten()
                    .map(|caption| &caption.bounds),
            )
            .map(|area| flat_search::Rectangle {
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height,
            })
            .collect::<Vec<_>>();
        flat_search::refine_ordinary_fan_lanes(
            &self.nodes,
            &connectors,
            &mut self.paths,
            &labeled,
            &obstacles,
            requested,
            &mut work,
        )?;
        requested
            .iter()
            .map(|&index| {
                guard.check().map_err(WorkError::into_layout_error)?;
                let mut points = std::mem::take(&mut self.paths[index]);
                let reversed = self.graph.edges[index].reversed_for_layout;
                if reversed {
                    points.reverse();
                }
                points.dedup();
                validate_path(&points, false)?;
                if points.len() < 2 {
                    return Err(Error::InvalidGraph);
                }
                Ok(RouteUpdate {
                    slot: self.edge_slots[index],
                    points,
                    label: labels.edge_labels[index]
                        .map(|label| output_label_location(label, reversed)),
                })
            })
            .collect()
    }

    fn plan_loops(&mut self, requested: &[usize], guard: &WorkGuard<'_>) -> Result<(), Error> {
        let mut planned_hosts = HashSet::new();
        for &index in requested {
            let edge = &self.graph.edges[index];
            if edge.from != edge.to || !planned_hosts.insert(edge.from) {
                continue;
            }
            guard.check().map_err(WorkError::into_layout_error)?;
            let host = edge.from;
            let loops = self.graph.nodes[host]
                .incident_edges
                .iter()
                .copied()
                .filter(|&index| self.graph.edges[index].from == self.graph.edges[index].to);
            let moving = loops
                .clone()
                .filter(|&index| self.selected[index])
                .map(|index| {
                    let edge = &self.graph.edges[index];
                    LoopOrderEntry {
                        index,
                        arrows: [edge.source_arrow, edge.target_arrow],
                        label_dimensions: edge
                            .label
                            .as_ref()
                            .map_or([0.0; 2], |label| [label.width, label.height]),
                    }
                });
            let retained = loops.filter(|&index| !self.selected[index]).map(|index| {
                let caption = self.graph.edges[index].label.as_ref().and_then(|label| {
                    self.locations[index].map(|saved| RoutedLabel {
                        anchor: saved.anchor,
                        percentage: saved.percentage,
                        width: label.width,
                        height: label.height,
                    })
                });
                (self.paths[index].as_slice(), caption)
            });
            for (edge, points) in plan_selected_rectangle_loops(&self.nodes[host], moving, retained)
            {
                self.paths[edge] = points.to_vec();
                if self.graph.edges[edge].label.is_some() {
                    self.locations[edge] = Some(EdgeCaptionLocation {
                        anchor: Anchor::OutsideTopCenter,
                        percentage: self.locations[edge].map_or(0.0, |saved| saved.percentage),
                        fixed: true,
                    });
                }
            }
        }
        Ok(())
    }

    fn search(
        &mut self,
        requested: &[usize],
        connectors: &[flat_search::OrdinaryEdge],
        node_captions: &[Option<PositionedNodeCaption>],
        work: &mut usize,
    ) -> Result<(), Error> {
        let fixed = (0..self.selected.len())
            .filter(|&index| !self.selected[index])
            .collect::<Vec<_>>();
        let (loops, ordinary): (Vec<_>, Vec<_>) = requested.iter().copied().partition(|&index| {
            let edge = &connectors[index];
            edge.owners[0] == edge.owners[1]
        });
        let order = loops
            .iter()
            .chain(&fixed)
            .chain(&ordinary)
            .copied()
            .collect::<Vec<_>>();
        let edges = order
            .iter()
            .map(|&index| connectors[index].clone())
            .collect::<Vec<_>>();
        let owners = connectors
            .iter()
            .map(|edge| edge.owners)
            .collect::<Vec<_>>();
        let weights = flat_search::Weights::from_graph(&self.nodes, &owners)?;
        let shapes = vec![PortShape::Square; self.nodes.len()];
        let mut visibility = linked_visibility_with_port_shapes(&self.nodes, &owners, 0, &shapes)?;
        let retained = visibility.retain_positioned_paths(
            fixed
                .iter()
                .map(|&index| (owners[index], self.paths[index].as_slice())),
            work,
        )?;
        let loop_history = loops
            .iter()
            .enumerate()
            .map(|(edge, &index)| flat_search::FixedLoop {
                edge,
                points: &self.paths[index],
            })
            .collect::<Vec<_>>();
        let history = loop_history
            .iter()
            .map(flat_search::FixedPath::Loop)
            .chain(retained.iter().enumerate().map(|(slot, vertices)| {
                flat_search::FixedPath::Retained {
                    edge: loops.len() + slot,
                    vertices,
                }
            }))
            .collect::<Vec<_>>();
        let labels = node_captions
            .iter()
            .map(|caption| {
                caption.map(|caption| flat_search::Rectangle {
                    x: caption.bounds.x,
                    y: caption.bounds.y,
                    width: caption.bounds.width,
                    height: caption.bounds.height,
                })
            })
            .collect::<Vec<_>>();
        let search = flat_search::FlatSearch::new(&visibility, &self.nodes, &labels, weights)?;
        let ids = self
            .graph
            .nodes
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>();
        let winner = search
            .select_flavor_with_topology(&ids, &edges, &history, &HashSet::new(), work)?
            .ok_or(Error::UnsupportedGraph)?;
        let mut additional = vec![Vec::new(); edges.len()];
        search.materialize_additional_routes(&winner, history.len(), &mut additional, work)?;
        for (index, points) in order.into_iter().zip(additional).skip(history.len()) {
            self.paths[index] = points;
        }
        search.straight_edges_fallback_for(
            connectors,
            &mut self.paths,
            ordinary,
            flat_search::StraightPolicies::default(),
            work,
        )
    }
}

fn index_by_id<'a>(
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<HashMap<&'a str, usize>, Error> {
    let mut slots = HashMap::new();
    for (slot, id) in ids.into_iter().enumerate() {
        if slots.insert(id, slot).is_some() {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(slots)
}

fn validate_body(body: &NodeGeometry) -> Result<(), Error> {
    if ![body.x, body.y, body.x + body.width, body.y + body.height]
        .into_iter()
        .all(valid_coordinate)
        || !(0.0..=MAX_COORDINATE).contains(&body.width)
        || !(0.0..=MAX_COORDINATE).contains(&body.height)
    {
        return Err(Error::InvalidGraph);
    }
    Ok(())
}

fn validate_path(path: &[Point], curve: bool) -> Result<(), Error> {
    if path.len() == 1
        || path
            .iter()
            .any(|point| !valid_coordinate(point.x) || !valid_coordinate(point.y))
        || !curve && path.windows(2).any(|pair| pair[0] == pair[1])
    {
        return Err(Error::InvalidGraph);
    }
    Ok(())
}

fn valid_coordinate(value: f64) -> bool {
    (-MAX_COORDINATE..=MAX_COORDINATE).contains(&value)
}

fn input_label_location(
    label: PositionedRouteLabel,
    reversed: bool,
) -> Result<EdgeCaptionLocation, Error> {
    let mut anchor = label.anchor;
    let mut percentage = label.percentage.unwrap_or(0.0);
    if !(0.0..=1.0).contains(&percentage) {
        return Err(Error::InvalidGraph);
    }
    let unlocked = matches!(
        anchor,
        Anchor::UnlockedTop | Anchor::UnlockedMiddle | Anchor::UnlockedBottom
    );
    if reversed {
        anchor = anchor.mirrored();
        if label.percentage.is_some() || unlocked {
            percentage = 1.0 - percentage;
        }
    }
    Ok(EdgeCaptionLocation {
        anchor,
        percentage,
        // The adapter loads the saved D2 position as a placement hint. The
        // requested edge can move its caption; the other edges reserve theirs.
        fixed: false,
    })
}

fn output_label_location(label: RoutedLabel, reversed: bool) -> PositionedRouteLabel {
    if reversed {
        PositionedRouteLabel {
            anchor: label.anchor.mirrored(),
            percentage: Some(1.0 - label.percentage),
        }
    } else {
        PositionedRouteLabel {
            anchor: label.anchor,
            percentage: Some(label.percentage),
        }
    }
}
