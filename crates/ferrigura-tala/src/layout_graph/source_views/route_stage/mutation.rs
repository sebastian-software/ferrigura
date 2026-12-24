// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{route_stage_guard,snapshot}.go.

use super::super::{RoutingCosts, edge_snapshot::EdgeMutation};
use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::Point;
use crate::fast_hash::FastHashSet;

pub(super) struct RouteMutations {
    view: ViewId,
    cell_size: f64,
    costs: RoutingCosts,
    nodes: Vec<NodeMutation>,
    edges: Vec<EdgeMutation>,
}

struct NodeMutation {
    slot: usize,
    top_left: Option<Point>,
    position_identity: u64,
    owner: Option<ViewId>,
}

impl RouteMutations {
    pub(super) fn capture(
        arena: &mut GraphArena,
        view: ViewId,
        extra: &[usize],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        let mut inventory = Inventory {
            seen_nodes: FastHashSet::default(),
            nodes: Vec::new(),
            seen_edges: FastHashSet::default(),
            edges: Vec::new(),
        };
        let graph = arena.view(view);
        for &edge in &graph.edges {
            inventory.edge(arena, edge, guard)?;
        }
        for &node in &graph.nodes {
            inventory.node(arena, node, guard)?;
            for &edge in &arena.ordered_graph.nodes[node].incident_edges {
                inventory.edge(arena, edge, guard)?;
            }
        }
        for &edge in extra {
            inventory.edge(arena, edge, guard)?;
        }
        let mut next = 0;
        while let Some(&node) = inventory.nodes.get(next) {
            let owner = arena.node_state[node].graph.unwrap_or(view);
            if arena.node_state[node].is_container
                && let Some(children) = arena.containers(owner).get(&Some(node))
            {
                for &child in children {
                    inventory.node(arena, child, guard)?;
                }
            }
            if arena.node_state[node].is_cluster_vessel
                && let Some(cluster) = arena.clusters(owner).get(&node)
            {
                for &child in &arena.cluster_records[cluster.0].nodes {
                    inventory.node(arena, child, guard)?;
                }
            }
            if let Some(sequence) = arena.sequences(owner).get(&node) {
                for &child in &arena.sequence_records[sequence.0].nodes {
                    inventory.node(arena, child, guard)?;
                }
            }
            next += 1;
        }
        guard.finish()?;
        let cell_size = graph.cell_size;
        let costs = graph.routing_costs();
        let nodes = inventory
            .nodes
            .into_iter()
            .map(|slot| {
                let state = &arena.node_state[slot];
                NodeMutation {
                    slot,
                    top_left: state.top_left,
                    position_identity: state.position_identity,
                    owner: state.graph,
                }
            })
            .collect();
        let edges = inventory
            .edges
            .into_iter()
            .map(|slot| EdgeMutation::capture(arena, slot))
            .collect();
        Ok(Self {
            view,
            cell_size,
            costs,
            nodes,
            edges,
        })
    }

    pub(super) fn channel_inventory_is_closed(
        &self,
        arena: &GraphArena,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut nodes = FastHashSet::default();
        let mut edges = FastHashSet::default();
        let graph = arena.view(self.view);
        for &node in &graph.nodes {
            guard.step()?;
            nodes.insert(node);
        }
        for &edge in &graph.edges {
            guard.step()?;
            edges.insert(edge);
        }
        for node in &self.nodes {
            guard.step()?;
            if !nodes.contains(&node.slot) {
                return Ok(false);
            }
        }
        for edge in &self.edges {
            guard.step()?;
            if !edges.contains(&edge.slot()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn restore(self, arena: &mut GraphArena) {
        let graph = arena.view_mut(self.view);
        graph.cell_size = self.cell_size;
        *graph.routing_costs_mut() = self.costs;
        for node in self.nodes {
            let state = &mut arena.node_state[node.slot];
            state.top_left = node.top_left;
            state.position_identity = node.position_identity;
            state.graph = node.owner;
        }
        for edge in self.edges {
            edge.restore(arena);
        }
    }

    fn commit(self, arena: &mut GraphArena) {
        for edge in self.edges {
            edge.commit(arena);
        }
    }
}

struct Inventory {
    seen_nodes: FastHashSet<usize>,
    nodes: Vec<usize>,
    seen_edges: FastHashSet<usize>,
    edges: Vec<usize>,
}

impl Inventory {
    fn node(
        &mut self,
        arena: &GraphArena,
        slot: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        guard.step()?;
        if self.seen_nodes.insert(slot) {
            if arena.node_state.get(slot).is_none() {
                return Err(Error::InvalidGraph);
            }
            self.nodes.push(slot);
        }
        Ok(())
    }

    fn edge(
        &mut self,
        arena: &GraphArena,
        slot: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        guard.step()?;
        if !self.seen_edges.insert(slot) {
            return Ok(());
        }
        let edge = arena
            .ordered_graph
            .edges
            .get(slot)
            .ok_or(Error::InvalidGraph)?;
        let capacity = arena
            .edge_routes
            .get(&slot)
            .map_or(0, |points| points.capacity());
        for _ in 0..capacity {
            guard.step()?;
        }
        self.edges.push(slot);
        self.node(arena, edge.from, guard)?;
        self.node(arena, edge.to, guard)
    }
}

pub(super) struct PendingRouteStage<'a> {
    arena: &'a mut GraphArena,
    snapshot: Option<RouteMutations>,
}

impl<'a> PendingRouteStage<'a> {
    pub(super) fn new(arena: &'a mut GraphArena, snapshot: RouteMutations) -> Self {
        Self {
            arena,
            snapshot: Some(snapshot),
        }
    }

    pub(super) fn arena(&mut self) -> &mut GraphArena {
        self.arena
    }

    pub(super) fn commit(mut self) {
        self.snapshot
            .take()
            .expect("captured route stage")
            .commit(self.arena);
    }
}

impl Drop for PendingRouteStage<'_> {
    fn drop(&mut self) {
        if let Some(snapshot) = self.snapshot.take() {
            snapshot.restore(self.arena);
        }
    }
}
