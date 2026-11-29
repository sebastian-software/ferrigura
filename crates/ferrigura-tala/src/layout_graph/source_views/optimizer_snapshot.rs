// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimization_guard.go.

use std::collections::{HashMap, HashSet};

use super::{ClusterId, GraphArena, HerdAssignment, HerdId, RoutingCosts, ViewId};
use crate::layout_graph::{MAX_NODES, leaf_clusters::Arrangement};
use crate::limits::{OptimizationError, OptimizationWorkGuard};
use crate::{Error, Point};

mod proof;
pub use proof::optimizer_mutation_checkpoints;

struct NodeMutation {
    slot: usize,
    position: Option<Point>,
    position_identity: u64,
    dimensions: [f64; 2],
}

struct ClusterMutation {
    id: ClusterId,
    arrangement: Option<Arrangement>,
    desired: Option<Arrangement>,
    padding: f64,
}

struct SavedCosts {
    routing: RoutingCosts,
    edge_lengths: HashMap<u64, f64>,
}

/// One reusable checkpoint for a source optimizer pass. The work guard and
/// random stream belong to the caller and deliberately outlive rollback.
#[derive(Default)]
pub(crate) struct OptimizerMutationSnapshot {
    committed_view: Option<ViewId>,
    nodes: Vec<NodeMutation>,
    clusters: Vec<ClusterMutation>,
    herds: Vec<(HerdId, HerdAssignment)>,
    costs: Option<SavedCosts>,
    seen_nodes: HashSet<usize>,
    seen_clusters: HashSet<ClusterId>,
    seen_herds: HashSet<HerdId>,
}

impl OptimizerMutationSnapshot {
    pub(crate) fn capture(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), Error> {
        self.release();
        let graph = arena.view(view);
        if graph.nodes.len() > MAX_NODES
            || arena.containers(view).len() > MAX_NODES + 1
            || arena.clusters(view).len() > MAX_NODES
            || arena.sequences(view).len() > MAX_NODES
            || graph.edge_length_cache.len() > super::preflight::REFERENCE_LIMIT
        {
            return Err(Error::WorkLimit);
        }

        for _ in 0..graph.edge_length_cache.len() {
            step(work)?;
        }
        let costs = SavedCosts {
            routing: graph.routing_costs,
            edge_lengths: graph.edge_length_cache.clone(),
        };
        work.finish()
            .map_err(OptimizationError::into_layout_error)?;
        self.costs = Some(costs);

        for &node in &graph.nodes {
            self.enqueue(arena, node, work)?;
        }
        let mut next = 0;
        while let Some(node) = self.nodes.get(next) {
            let slot = node.slot;
            next += 1;
            let children = arena.containers(view).get(&Some(slot));
            let cluster = arena
                .clusters(view)
                .get(&slot)
                .map(|id| arena.cluster_records.get(id.0).ok_or(Error::InvalidGraph))
                .transpose()?
                .map(|record| &record.nodes);
            let sequence = arena
                .sequences(view)
                .get(&slot)
                .map(|id| arena.sequence_records.get(id.0).ok_or(Error::InvalidGraph))
                .transpose()?
                .map(|record| &record.nodes);
            for members in [children, cluster, sequence].into_iter().flatten() {
                if members.len() > MAX_NODES {
                    return Err(Error::WorkLimit);
                }
                for &child in members {
                    self.enqueue(arena, child, work)?;
                }
            }
        }

        for &id in arena.clusters(view).values() {
            step(work)?;
            if self.seen_clusters.insert(id) {
                let cluster = arena.cluster_records.get(id.0).ok_or(Error::InvalidGraph)?;
                self.clusters.push(ClusterMutation {
                    id,
                    arrangement: cluster.arrangement,
                    desired: cluster.desired_arrangement,
                    padding: cluster.padding,
                });
            }
        }
        for node in &self.nodes {
            step(work)?;
            if let Some(id) = arena.node_state[node.slot].herd
                && self.seen_herds.insert(id)
            {
                let herd = arena.herd_records.get(id.0).ok_or(Error::InvalidGraph)?;
                self.herds.push((id, herd.clone()));
            }
        }
        self.committed_view = Some(view);
        Ok(())
    }

    fn enqueue(
        &mut self,
        arena: &GraphArena,
        slot: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), Error> {
        step(work)?;
        if self.seen_nodes.contains(&slot) {
            return Ok(());
        }
        if self.seen_nodes.len() >= MAX_NODES {
            return Err(Error::WorkLimit);
        }
        let node = arena
            .ordered_graph
            .nodes
            .get(slot)
            .ok_or(Error::InvalidGraph)?;
        let state = arena.node_state.get(slot).ok_or(Error::InvalidGraph)?;
        self.seen_nodes.insert(slot);
        self.nodes.push(NodeMutation {
            slot,
            position: state.top_left,
            position_identity: state.position_identity,
            dimensions: [node.width, node.height],
        });
        Ok(())
    }

    pub(crate) fn restore(&self, arena: &mut GraphArena) {
        let Some(view) = self.committed_view else {
            return;
        };
        for node in &self.nodes {
            let state = &mut arena.node_state[node.slot];
            state.top_left = node.position;
            state.position_identity = node.position_identity;
            let body = &mut arena.ordered_graph.nodes[node.slot];
            [body.width, body.height] = node.dimensions;
        }
        for cluster in &self.clusters {
            let state = &mut arena.cluster_records[cluster.id.0];
            state.arrangement = cluster.arrangement;
            state.desired_arrangement = cluster.desired;
            state.padding = cluster.padding;
        }
        for (id, saved) in &self.herds {
            arena.herd_records[id.0] = saved.clone();
        }
        let costs = self.costs.as_ref().expect("committed snapshot");
        let graph = arena.view_mut(view);
        graph.routing_costs = costs.routing;
        graph.edge_length_cache.clear();
        graph
            .edge_length_cache
            .extend(costs.edge_lengths.iter().map(|(&key, &value)| (key, value)));
    }

    pub(super) fn release(&mut self) {
        self.committed_view = None;
        self.costs = None;
        self.nodes.clear();
        self.clusters.clear();
        self.herds.clear();
        self.seen_nodes.clear();
        self.seen_clusters.clear();
        self.seen_herds.clear();
    }
}

fn step(work: &mut OptimizationWorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(OptimizationError::into_layout_error)
}
