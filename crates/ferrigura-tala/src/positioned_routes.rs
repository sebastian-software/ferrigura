// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,patch}.go and
// internal/routing/{standalone_router,coordinator}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::layout_graph::{
    LayoutGraph,
    source_views::{
        EdgeLabelState, GraphArena,
        route_stage::{MAX_ROUTE_STAGE_WORK, OvgBuildLimits},
    },
};
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS, WorkError, WorkGuard};
use crate::route_output::Anchor;
use crate::{Edge, Error, Graph, NodeGeometry, Point};

const MAX_INPUT_EDGES: usize = 50_000;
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

/// Reroutes selected connectors in their existing absolute
/// coordinates. Each selection must borrow an edge from `graph.edges`.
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
    route_edges_with_limits(
        graph,
        layout,
        requested,
        OvgBuildLimits::default(),
        MAX_ROUTE_STAGE_WORK,
        cancellation,
    )
}

fn route_edges_with_limits(
    graph: &Graph,
    layout: &mut PositionedLayout,
    requested: &[&Edge],
    ovg_limits: OvgBuildLimits,
    work_limit: u64,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let requested = requested_indices(graph, requested)?;
    let guard = WorkGuard::new(cancellation, "RouteEdges", i64::MAX)
        .map_err(WorkError::into_layout_error)?;
    let prepared = Prepared::new(graph, layout, &requested, &guard)?;
    if requested.is_empty() {
        return Ok(());
    }
    let patch = prepared.route(&requested, &guard, ovg_limits, work_limit)?;
    guard.finish().map_err(WorkError::into_layout_error)?;
    for update in patch {
        let edge = &mut layout.edges[update.slot];
        edge.points = update.points;
        edge.is_curve = update.is_curve;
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
    arena: GraphArena,
    edge_slots: Vec<usize>,
}

pub(crate) struct RouteUpdate {
    pub(crate) slot: usize,
    pub(crate) points: Vec<Point>,
    pub(crate) is_curve: bool,
    pub(crate) label: Option<PositionedRouteLabel>,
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
        let mut arena = GraphArena::from_layout_graph(graph);
        for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
            guard.check().map_err(WorkError::into_layout_error)?;
            let id = input.nodes[node.input_index].id.as_str();
            let body = &layout.nodes[*node_slots.get(id).ok_or(Error::InvalidGraph)?];
            validate_body(body)?;
            [node.width, node.height] = [body.width, body.height];
            arena.node_state[slot].top_left = Some(Point {
                x: body.x,
                y: body.y,
            });
        }
        let selected: HashSet<_> = requested.iter().copied().collect();
        let mut total_points = 0_usize;
        for (index, (&slot, edge)) in edge_slots
            .iter()
            .zip(&mut arena.ordered_graph.edges)
            .enumerate()
        {
            guard.check().map_err(WorkError::into_layout_error)?;
            let existing = &layout.edges[slot];
            total_points = total_points.saturating_add(existing.points.len());
            if total_points > MAX_POSITIONED_ROUTE_POINTS {
                return Err(Error::WorkLimit);
            }
            validate_path(&existing.points, existing.is_curve)?;
            if !requested.is_empty() && !selected.contains(&index) && existing.points.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            edge.is_curve = existing.is_curve;
            if let Some(label) = existing.label {
                arena.edge_labels.insert(
                    index,
                    input_label_location(label, edge.reversed_for_layout)?,
                );
            }
            if !existing.points.is_empty() {
                let mut points = existing.points.clone();
                if edge.reversed_for_layout {
                    points.reverse();
                }
                arena.edge_routes.insert(index, points);
            }
        }
        Ok(Self { arena, edge_slots })
    }

    fn route(
        self,
        requested: &[usize],
        guard: &WorkGuard<'_>,
        ovg_limits: OvgBuildLimits,
        work_limit: u64,
    ) -> Result<Vec<RouteUpdate>, Error> {
        let graph = self.arena.view(self.arena.root());
        // The measured input carries no route style attributes that veto this pass.
        let refine = graph.nodes.len() <= 256 && graph.edges.len() <= 256;
        source_positioned_route_updates(
            self.arena,
            requested,
            &self.edge_slots,
            refine,
            (ovg_limits, work_limit),
            guard,
        )
    }
}

pub(crate) fn source_positioned_route_updates(
    mut arena: GraphArena,
    requested: &[usize],
    output_slots: &[usize],
    refine: bool,
    (ovg_limits, work_limit): (OvgBuildLimits, u64),
    guard: &WorkGuard<'_>,
) -> Result<Vec<RouteUpdate>, Error> {
    let view = arena.root();
    let cancellation = guard.cancellation();
    arena.route_source_positioned_edges_with_limits(
        view,
        requested,
        ovg_limits,
        work_limit,
        cancellation,
    )?;
    if refine {
        arena.refine_source_ordinary_fan(view, requested, cancellation)?;
    }
    source_positioned_projection(&mut arena, requested, output_slots, guard)
}

pub(crate) fn source_positioned_projection(
    arena: &mut GraphArena,
    requested: &[usize],
    output_slots: &[usize],
    guard: &WorkGuard<'_>,
) -> Result<Vec<RouteUpdate>, Error> {
    requested
        .iter()
        .map(|&index| {
            guard.check().map_err(WorkError::into_layout_error)?;
            let mut points = arena
                .edge_routes
                .remove(&index)
                .ok_or(Error::InvalidGraph)?
                .into_points();
            let edge = &arena.ordered_graph.edges[index];
            let reversed = edge.reversed_for_layout;
            if reversed {
                points.reverse();
            }
            if !edge.is_curve {
                points.dedup();
            }
            validate_path(&points, edge.is_curve)?;
            if points.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            let label = arena.edge_labels.get(&index).and_then(|state| {
                Some(output_label_location(
                    state.anchor?,
                    state.percentage,
                    reversed,
                ))
            });
            Ok(RouteUpdate {
                slot: *output_slots.get(index).ok_or(Error::InvalidGraph)?,
                points,
                is_curve: edge.is_curve,
                label,
            })
        })
        .collect()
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
) -> Result<EdgeLabelState, Error> {
    let mut anchor = label.anchor;
    let mut percentage = label.percentage.unwrap_or(0.0);
    if !(0.0..=1.0).contains(&percentage) {
        return Err(Error::InvalidGraph);
    }
    let fixed = !matches!(
        anchor,
        Anchor::UnlockedTop | Anchor::UnlockedMiddle | Anchor::UnlockedBottom
    );
    if reversed {
        anchor = anchor.mirrored();
        if label.percentage.is_some() || !fixed {
            percentage = 1.0 - percentage;
        }
    }
    Ok(EdgeLabelState {
        anchor: Some(anchor),
        percentage,
        fixed,
    })
}

fn output_label_location(anchor: Anchor, percentage: f64, reversed: bool) -> PositionedRouteLabel {
    if reversed {
        PositionedRouteLabel {
            anchor: anchor.mirrored(),
            percentage: Some(1.0 - percentage),
        }
    } else {
        PositionedRouteLabel {
            anchor,
            percentage: Some(percentage),
        }
    }
}
