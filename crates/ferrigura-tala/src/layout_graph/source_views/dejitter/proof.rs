// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};

use super::{Cancellation, Error, GraphArena, Point, STAGE, ViewId, WorkError, WorkGuard};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, RoutingCosts, SequenceId, SequenceView, TreeId, TreeView,
    combine::proof::CombineSubgraphScenario,
};
use crate::limits::CancelReason;

#[cfg(test)]
mod tests;

const MEMO_KEY: u64 = 0xdecafbad;

/// Positioned node and route inputs with a shared placement work allowance.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceDejitterScenario {
    graph: CombineSubgraphScenario,
    cell: f64,
    route_capacities: Vec<usize>,
    limit: i64,
    cancel_at: usize,
    panic_at: usize,
    clusters: Vec<Cluster>,
    sequences: Vec<(usize, Vec<usize>)>,
    tree_nodes: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cluster {
    vessel: usize,
    members: Vec<usize>,
    arrangement: Arrangement,
    padding: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    status: &'static str,
    changed: bool,
    used: i64,
    polls: usize,
    boxes: Vec<[String; 4]>,
    paths: Vec<Vec<[String; 2]>>,
    capacities: Vec<usize>,
    positions_preserved: Vec<bool>,
    backings_preserved: Vec<bool>,
    costs: [String; 3],
    cell: String,
    memo: Option<String>,
    memo_len: usize,
}

/// Runs live native Dejitter for independently prepared routed fixtures.
///
/// # Errors
/// Returns an error for malformed fixture topology.
pub fn source_dejitter_checkpoints(
    scenarios: Vec<SourceDejitterScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

impl SourceDejitterScenario {
    fn arena(&self) -> Result<(GraphArena, ViewId), Error> {
        let (mut arena, _) = self.graph.arena()?;
        let view = arena.root();
        if self.route_capacities.len() != arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        let active = arena.view(view).nodes.clone();
        if let Some(roots) = arena.containers_mut(view).get_mut(&None) {
            roots.retain(|slot| active.contains(slot));
        }
        let graph = arena.view_mut(view);
        graph.cell_size = self.cell;
        *graph.routing_costs_mut() = RoutingCosts {
            crossing: 3.0,
            turn: 5.0,
            non_center_port: 7.0,
        };
        graph.edge_length_cache.insert(MEMO_KEY, 11.0);
        for (slot, &capacity) in self.route_capacities.iter().enumerate() {
            let original = arena.edge_routes.remove(&slot).ok_or(Error::InvalidGraph)?;
            if original.len() > capacity {
                return Err(Error::InvalidGraph);
            }
            let mut points = Vec::with_capacity(capacity);
            points.extend(original);
            arena.edge_routes.insert(slot, points);
            arena.ordered_graph.edges[slot].target_arrow = false;
        }
        for cluster in &self.clusters {
            let id = ClusterId(arena.cluster_records.len());
            for &node in &cluster.members {
                arena.node_state[node].cluster = Some(id);
            }
            arena.node_state[cluster.vessel].is_cluster_vessel = true;
            arena.cluster_records.push(ClusterView {
                owner: Some(view),
                vessel: Some(cluster.vessel),
                nodes: cluster.members.clone().into(),
                arrangement: Some(cluster.arrangement),
                desired_arrangement: Some(cluster.arrangement),
                padding: cluster.padding,
                ..ClusterView::default()
            });
            arena.clusters_mut(view).insert(cluster.vessel, id);
        }
        for (vessel, steps) in &self.sequences {
            let id = SequenceId(arena.sequence_records.len());
            for &step in steps {
                arena.node_state[step].sequence = Some(id);
            }
            arena.sequence_records.push(SequenceView {
                owner: Some(view),
                vessel: Some(*vessel),
                nodes: steps.clone().into(),
                ..SequenceView::default()
            });
            arena.sequences_mut(view).insert(*vessel, id);
        }
        if !self.tree_nodes.is_empty() {
            let mut trees = FastHashMap::default();
            for &node in &self.tree_nodes {
                let id = TreeId(arena.tree_records.len());
                arena.tree_records.push(TreeView {
                    node,
                    parent: None,
                    children: Default::default(),
                    sentinel_edge: None,
                    orientation: None,
                });
                trees.insert(node, id);
            }
            arena.replace_node_to_tree(view, trees);
        }
        Ok((arena, view))
    }
}

fn observe(scenario: SourceDejitterScenario) -> Result<Outcome, Error> {
    let (mut arena, view) = scenario.arena()?;
    let original_positions = arena
        .node_state
        .iter()
        .map(|state| state.position_identity)
        .collect::<Vec<_>>();
    let original_routes = backings(&arena);
    let polls = Cell::new(0);
    let poll = || {
        let count = polls.get() + 1;
        polls.set(count);
        assert_ne!(count, scenario.panic_at, "source Dejitter interruption");
        (scenario.cancel_at != 0 && count >= scenario.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let mut guard = None;
    let result = catch_unwind(AssertUnwindSafe(|| {
        guard = Some(
            WorkGuard::new(cancellation, STAGE, scenario.limit)
                .map_err(WorkError::into_layout_error)?,
        );
        arena.dejitter_source_routes_with_guard(
            view,
            cancellation,
            guard.as_mut().expect("shared transaction work"),
        )
    }));
    let (status, changed) = match result {
        Ok(Ok(changed)) => ("ok", changed),
        Ok(Err(Error::Cancelled)) => ("cancelled", false),
        Ok(Err(Error::WorkLimit)) => ("limit", false),
        Ok(Err(_)) => ("invalid", false),
        Err(_) => ("panic", false),
    };
    let graph = arena.view(view);
    let raw = graph.routing_costs();
    let edges = 0..arena.ordered_graph.edges.len();
    Ok(Outcome {
        status,
        changed,
        used: guard.as_ref().map_or(0, WorkGuard::used),
        polls: polls.get(),
        boxes: (0..arena.node_state.len())
            .map(|slot| {
                let area = arena.node_box(slot)?.ok_or(Error::InvalidGraph)?;
                Ok([area.x, area.y, area.width, area.height].map(bits))
            })
            .collect::<Result<Vec<_>, _>>()?,
        paths: edges
            .clone()
            .map(|slot| {
                arena.edge_routes[&slot]
                    .iter()
                    .map(|point| [bits(point.x), bits(point.y)])
                    .collect()
            })
            .collect(),
        capacities: edges
            .map(|slot| arena.edge_routes[&slot].capacity())
            .collect(),
        positions_preserved: original_positions
            .into_iter()
            .zip(&arena.node_state)
            .map(|(identity, state)| identity == state.position_identity)
            .collect(),
        backings_preserved: original_routes
            .into_iter()
            .zip(backings(&arena))
            .map(|(first, last)| first == last)
            .collect(),
        costs: [raw.crossing, raw.turn, raw.non_center_port].map(bits),
        cell: bits(graph.cell_size),
        memo: graph.edge_length_cache.get(&MEMO_KEY).map(bits),
        memo_len: graph.edge_length_cache.len(),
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
