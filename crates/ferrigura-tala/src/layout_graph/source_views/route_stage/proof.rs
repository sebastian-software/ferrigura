// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceRouteGuard, ViewId};
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, EdgeEndpointLabels, EdgeRouteMetadata, HierarchyId, HierarchyView,
    RoutingCosts, SequenceId, SequenceView, SourceEdgeAbduction,
    combine::proof::CombineSubgraphScenario,
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Point};

#[cfg(test)]
mod balance_order;

/// Positioned live graph and route-stage work and cancellation witness.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRouteStageScenario {
    graph: CombineSubgraphScenario,
    clusters: Vec<Group>,
    #[serde(default)]
    sequences: Vec<(Option<usize>, Vec<usize>)>,
    route_capacities: Vec<usize>,
    #[serde(default)]
    initial_costs: Option<[f64; 3]>,
    #[serde(default)]
    line_at: Option<usize>,
    #[serde(default)]
    estimate_at: Option<usize>,
    #[serde(default)]
    bounded_line: bool,
    #[serde(default)]
    hierarchy: Vec<usize>,
    #[serde(default)]
    table_columns: Vec<usize>,
    #[serde(default)]
    edge_port_metadata: Vec<PortMetadata>,
    #[serde(default)]
    swap_at: Option<usize>,
    #[serde(default)]
    fan_at: Option<usize>,
    pub(super) limit: u64,
    pub(super) cancel_at: usize,
    pub(super) panic_at: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    vessel: usize,
    members: Vec<usize>,
    edges: Vec<usize>,
    #[serde(default)]
    arrangement: Option<Arrangement>,
    #[serde(default)]
    desired_arrangement: Option<Arrangement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortMetadata {
    #[serde(default)]
    arrowheads: [String; 2],
    #[serde(default)]
    columns: [Option<usize>; 2],
    #[serde(default)]
    captions: [Option<String>; 2],
    #[serde(default)]
    curved: bool,
    #[serde(default)]
    appearance: crate::layout_graph::Appearance,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    status: &'static str,
    polls: usize,
    used: u64,
    routes: Vec<Vec<[String; 2]>>,
    capacities: Vec<usize>,
    backing_preserved: Vec<bool>,
    costs: [String; 3],
    cell: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_positions: Option<Vec<Option<[String; 2]>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<Option<LineOutcome>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimate: Option<Option<String>>,
}

#[derive(Serialize)]
struct LineOutcome {
    points: [[String; 2]; 2],
    cost: String,
}

/// Runs the source Crosshatch stage on independently positioned fixtures.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_crosshatch_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(scenarios, super::crosshatch::STAGE, GraphArena::crosshatch)
}

/// Runs the source cluster branching stage on positioned route fixtures.
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_cluster_branching_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::cluster_branching::STAGE,
        GraphArena::fix_live_cluster_branches,
    )
}

/// Observes source duplicate route reordering, including original backing.
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_reorder_duplicates_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::reorder_duplicates::STAGE,
        GraphArena::reorder_source_duplicates_with_guard,
    )
}

/// Runs the source SimplifyEdgeRoutes stage on positioned route fixtures.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_simplify_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::simplify::STAGE,
        GraphArena::simplify_live_routes,
    )
}

/// Observes source SwapAllEdgePorts and the source internal single-node kernels.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_swap_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::swap_ports::STAGE,
        GraphArena::swap_live_edge_ports,
    )
}

/// Runs source StraightEdgesFallback on already positioned route fixtures.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_straight_fallback_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::straight_fallback::STAGE,
        |arena, view, guard| arena.straight_source_fallback_with_guard(view, guard),
    )
}

/// Runs the source BalanceEdgeSegments stage on positioned route fixtures.
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_balance_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::balance_segments::STAGE,
        GraphArena::balance_live_edge_segments,
    )
}

/// Runs source TraceEdgesToShapeBorder on already positioned route fixtures.
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_trace_border_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::trace_border::STAGE,
        GraphArena::trace_live_edge_borders,
    )
}

/// Observes the complete source ShortcutEdgeRoutes transaction.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_shortcut_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
) -> Result<impl Serialize, Error> {
    stage_checkpoints(
        scenarios,
        super::shortcut::STAGE,
        GraphArena::shortcut_live_routes,
    )
}

fn stage_checkpoints(
    scenarios: Vec<SourceRouteStageScenario>,
    location: &'static str,
    stage: fn(&mut GraphArena, ViewId, &mut SourceRouteGuard<'_>) -> Result<(), Error>,
) -> Result<Vec<Outcome>, Error> {
    scenarios
        .into_iter()
        .map(|scenario| observe(scenario, location, stage))
        .collect()
}

const COSTS: RoutingCosts = RoutingCosts {
    crossing: 3.0,
    turn: 5.0,
    non_center_port: 7.0,
};
const CELL: f64 = 42.5;

impl SourceRouteStageScenario {
    pub(super) fn arena(&self) -> Result<(GraphArena, ViewId), Error> {
        let (mut arena, _) = self.graph.arena()?;
        let view = arena.root();
        if self.route_capacities.len() != arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        arena.view_mut(view).cell_size = CELL;
        *arena.view_mut(view).routing_costs_mut() =
            self.initial_costs
                .map_or(COSTS, |[crossing, turn, non_center_port]| RoutingCosts {
                    crossing,
                    turn,
                    non_center_port,
                });
        let active = arena.view(view).nodes.clone();
        if let Some(roots) = arena.containers_mut(view).get_mut(&None) {
            roots.retain(|slot| active.contains(slot));
        }
        for (slot, &cap) in self.route_capacities.iter().enumerate() {
            let route = arena.edge_routes.remove(&slot).ok_or(Error::InvalidGraph)?;
            if route.len() > cap {
                return Err(Error::InvalidGraph);
            }
            let mut points = Vec::with_capacity(cap);
            points.extend(route);
            arena.edge_routes.insert(slot, points);
        }
        for group in &self.clusters {
            let cluster = ClusterId(arena.cluster_records.len());
            for &member in &group.members {
                arena.node_state[member].cluster = Some(cluster);
            }
            arena.node_state[group.vessel].is_cluster_vessel = true;
            let abductions = group
                .edges
                .iter()
                .map(|&edge| {
                    let record = &arena.ordered_graph.edges[edge];
                    SourceEdgeAbduction {
                        identity: SourceEdgeAbduction::new_identity(),
                        edge,
                        original_from: Some(record.from),
                        original_to: Some(record.to),
                        current_from: Some(record.from),
                        current_to: Some(record.to),
                    }
                })
                .collect();
            arena.cluster_records.push(ClusterView {
                owner: Some(view),
                vessel: Some(group.vessel),
                nodes: group.members.clone().into(),
                abductions,
                arrangement: group.arrangement,
                desired_arrangement: group.desired_arrangement,
                ..ClusterView::default()
            });
            arena.clusters_mut(view).insert(group.vessel, cluster);
        }
        for (vessel, members) in &self.sequences {
            let sequence = SequenceId(arena.sequence_records.len());
            for &member in members {
                arena.node_state[member].sequence = Some(sequence);
            }
            arena.sequence_records.push(SequenceView {
                owner: Some(view),
                vessel: *vessel,
                nodes: members.clone().into(),
                ..SequenceView::default()
            });
            if let Some(vessel) = *vessel {
                arena.sequences_mut(view).insert(vessel, sequence);
            }
        }
        if !self.hierarchy.is_empty() {
            let hierarchy = HierarchyId(arena.hierarchy_records.len());
            arena.hierarchy_records.push(HierarchyView::default());
            for &slot in &self.hierarchy {
                arena.node_state[slot].hierarchy = Some(hierarchy);
            }
        }
        for (slot, &columns) in self.table_columns.iter().enumerate() {
            arena
                .node_state
                .get_mut(slot)
                .ok_or(Error::InvalidGraph)?
                .table_columns = columns;
        }
        for (edge, metadata) in self.edge_port_metadata.iter().enumerate() {
            if edge >= arena.ordered_graph.edges.len() {
                return Err(Error::InvalidGraph);
            }
            arena
                .edge_arrowheads
                .insert(edge, metadata.arrowheads.clone());
            arena.edge_columns.insert(edge, metadata.columns);
            arena.edge_route_metadata.insert(
                edge,
                EdgeRouteMetadata {
                    appearance: metadata.appearance.clone(),
                    endpoint_text: metadata.captions.clone(),
                    label_has_fill: false,
                },
            );
            arena.ordered_graph.edges[edge].is_curve = metadata.curved;
            let captions = metadata.captions.each_ref().map(Option::as_deref);
            let sizes = captions.map(|caption| caption.map(|_| [20.0, 10.0]));
            arena.edge_endpoint_labels.insert(
                edge,
                EdgeEndpointLabels::from_authored(sizes, None, captions),
            );
        }
        Ok((arena, view))
    }
}

fn observe(
    scenario: SourceRouteStageScenario,
    location: &'static str,
    stage: fn(&mut GraphArena, ViewId, &mut SourceRouteGuard<'_>) -> Result<(), Error>,
) -> Result<Outcome, Error> {
    let (mut arena, view) = scenario.arena()?;
    let original = backings(&arena);
    let polls = Cell::new(0);
    let poll = || {
        let count = polls.get() + 1;
        polls.set(count);
        assert_ne!(scenario.panic_at, count, "source route proof interruption");
        (scenario.cancel_at != 0 && count >= scenario.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let mut guard = None;
    let mut line = None;
    let mut estimate = None;
    let result = catch_unwind(AssertUnwindSafe(|| {
        if location == super::reorder_duplicates::STAGE {
            guard = Some(SourceRouteGuard::unbounded(cancellation)?);
            return stage(&mut arena, view, guard.as_mut().expect("initialized guard"))
                .map(|()| None);
        }
        if location == super::straight_fallback::STAGE {
            guard = Some(if scenario.bounded_line {
                SourceRouteGuard::new(cancellation, scenario.limit)?
            } else {
                SourceRouteGuard::unbounded(cancellation)?
            });
            let work = guard.as_mut().expect("route guard is available");
            if let Some(edge) = scenario.line_at {
                let edges = arena.view(view).edges.clone();
                line = arena
                    .source_route_line(view, edge, &edges, None, work)?
                    .map(|line| LineOutcome {
                        points: line.points.map(|point| [bits(point.x), bits(point.y)]),
                        cost: bits(line.cost),
                    });
                return Ok(None);
            }
            if let Some(edge) = scenario.estimate_at {
                estimate = Some(bits(arena.source_estimate_route_cost(
                    arena.port_path(edge),
                    Some(edge),
                    &arena.view(view).edges,
                    work,
                )?));
                return Ok(None);
            }
            return stage(&mut arena, view, work).map(|()| None);
        }
        if let Some(node) = scenario.fan_at {
            guard = Some(SourceRouteGuard::new(cancellation, scenario.limit)?);
            let work = guard.as_mut().expect("route guard is available");
            return arena.proof_order_source_fan_ports(node, work).map(Some);
        }
        if location == super::shortcut::STAGE && !arena.shortcut_admitted(view, cancellation)? {
            return Ok(None);
        }
        arena
            .validate_source_view(view, cancellation, location)
            .map_err(
                crate::layout_graph::source_views::preflight::PreflightError::into_layout_error,
            )?;
        guard = Some(SourceRouteGuard::new(cancellation, scenario.limit)?);
        let work = guard.as_mut().expect("route guard is available");
        let extra = scenario
            .swap_at
            .map(|node| arena.ordered_graph.nodes[node].incident_edges.clone())
            .unwrap_or_default();
        arena.validate_source_route_geometry(view, &extra, work)?;
        arena.source_route_transaction(view, &extra, work, |arena, guard| {
            if let Some(node) = scenario.swap_at {
                arena.swap_ports_at(node, guard).map(Some)
            } else {
                stage(arena, view, guard).map(|()| None)
            }
        })
    }));
    let status = match result {
        Ok(Ok(_)) => "ok",
        Ok(Err(Error::Cancelled)) => "cancelled",
        Ok(Err(Error::WorkLimit)) => "limit",
        Ok(Err(_)) => "invalid",
        Err(_) => "panic",
    };
    let cost = arena.view(view).routing_costs();
    let slots = 0..arena.ordered_graph.edges.len();
    Ok(Outcome {
        status,
        polls: polls.get(),
        used: guard.as_ref().map_or(0, SourceRouteGuard::used),
        routes: slots
            .clone()
            .map(|slot| {
                arena.edge_routes[&slot]
                    .iter()
                    .copied()
                    .map(|point| [bits(point.x), bits(point.y)])
                    .collect()
            })
            .collect(),
        capacities: slots
            .map(|slot| arena.edge_routes[&slot].capacity())
            .collect(),
        backing_preserved: original
            .into_iter()
            .zip(backings(&arena))
            .map(|(a, b)| a == b)
            .collect(),
        costs: [cost.crossing, cost.turn, cost.non_center_port].map(bits),
        cell: bits(arena.view(view).cell_size),
        node_positions: (location == super::trace_border::STAGE).then(|| {
            arena
                .node_state
                .iter()
                .map(|node| node.top_left.map(|point| [bits(point.x), bits(point.y)]))
                .collect()
        }),
        line: scenario.line_at.map(|_| line),
        estimate: scenario.estimate_at.map(|_| estimate),
        changed: if scenario.swap_at.is_some() || scenario.fan_at.is_some() {
            Some(matches!(result, Ok(Ok(Some(true)))))
        } else {
            None
        },
    })
}

fn backings(arena: &GraphArena) -> Vec<Option<*const Point>> {
    (0..arena.ordered_graph.edges.len())
        .map(|slot| {
            let route = &arena.edge_routes[&slot];
            (route.capacity() != 0).then_some(route.as_ptr())
        })
        .collect()
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
