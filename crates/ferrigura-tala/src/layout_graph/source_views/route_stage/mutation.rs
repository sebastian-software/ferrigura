// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{route_stage_guard,snapshot}.go.

use std::collections::{HashMap, HashSet};

use super::super::record_metadata::EdgeMetadata;
use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::{
    Point,
    layout_graph::{
        LayoutEdge,
        source_views::{
            EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, RoutingCosts, SequenceEdgeFacts,
        },
    },
};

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

pub(in crate::layout_graph::source_views) struct EdgeMutation {
    slot: usize,
    values: EdgeGeometryValues,
    route: Option<Vec<Point>>,
    working_backing: Option<*const Point>,
}

#[derive(Clone)]
pub(in crate::layout_graph::source_views) struct EdgeGeometryValues {
    edge: LayoutEdge,
    label: Option<EdgeLabelState>,
    endpoint_labels: Option<EdgeEndpointLabels>,
    columns: Option<[Option<usize>; 2]>,
    arrowheads: Option<[String; 2]>,
    metadata: Option<EdgeRouteMetadata>,
    sequence_facts: Option<SequenceEdgeFacts>,
    raw: Option<EdgeMetadata>,
}

impl RouteMutations {
    pub(super) fn capture(
        arena: &mut GraphArena,
        view: ViewId,
        extra: &[usize],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        let mut inventory = Inventory {
            seen_nodes: HashSet::new(),
            nodes: Vec::new(),
            seen_edges: HashSet::new(),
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
        let costs = graph.routing_costs;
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
        let mut nodes = HashSet::new();
        let mut edges = HashSet::new();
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
            if !edges.contains(&edge.slot) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn restore(self, arena: &mut GraphArena) {
        let graph = arena.view_mut(self.view);
        graph.cell_size = self.cell_size;
        graph.routing_costs = self.costs;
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

impl EdgeMutation {
    pub(in crate::layout_graph::source_views) fn capture(
        arena: &mut GraphArena,
        slot: usize,
    ) -> Self {
        let route = arena.edge_routes.get_mut(&slot).map(|points| {
            let mut working = Vec::with_capacity(points.capacity());
            working.extend_from_slice(points);
            std::mem::replace(points, working)
        });
        Self {
            slot,
            values: EdgeGeometryValues::capture(arena, slot),
            route,
            working_backing: arena.edge_routes.get(&slot).map(|route| route.as_ptr()),
        }
    }

    pub(in crate::layout_graph::source_views) fn commit(self, arena: &mut GraphArena) {
        if let Some(mut original) = self.route
            && let Some(points) = arena.edge_routes.get_mut(&self.slot)
            && self.working_backing == Some(points.as_ptr())
            && original.capacity() == points.capacity()
        {
            // An in-place operation retains the source backing when points
            // change or the route shrinks. A replacement stays a replacement.
            original.clear();
            original.extend_from_slice(points);
            *points = original;
        }
    }

    pub(in crate::layout_graph::source_views) fn restore(self, arena: &mut GraphArena) {
        self.values.restore(arena, self.slot);
        restore(&mut arena.edge_routes, self.slot, self.route);
    }
}

impl EdgeGeometryValues {
    pub(in crate::layout_graph::source_views) fn capture(arena: &GraphArena, slot: usize) -> Self {
        Self {
            edge: arena.ordered_graph.edges[slot].clone(),
            label: arena.edge_labels.get(&slot).copied(),
            endpoint_labels: arena.edge_endpoint_labels.get(&slot).copied(),
            columns: arena.edge_columns.get(&slot).copied(),
            arrowheads: arena.edge_arrowheads.get(&slot).cloned(),
            metadata: arena.edge_route_metadata.get(&slot).cloned(),
            sequence_facts: arena.sequence_edge_facts.get(&slot).copied(),
            raw: arena.graph_json_metadata.capture_edge(slot),
        }
    }

    pub(in crate::layout_graph::source_views) fn restore(
        self,
        arena: &mut GraphArena,
        slot: usize,
    ) {
        arena.ordered_graph.edges[slot] = self.edge;
        restore(&mut arena.edge_labels, slot, self.label);
        restore(&mut arena.edge_endpoint_labels, slot, self.endpoint_labels);
        restore(&mut arena.edge_columns, slot, self.columns);
        restore(&mut arena.edge_arrowheads, slot, self.arrowheads);
        restore(&mut arena.edge_route_metadata, slot, self.metadata);
        restore(&mut arena.sequence_edge_facts, slot, self.sequence_facts);
        arena.graph_json_metadata.restore_edge(slot, self.raw);
    }
}

struct Inventory {
    seen_nodes: HashSet<usize>,
    nodes: Vec<usize>,
    seen_edges: HashSet<usize>,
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
        let capacity = arena.edge_routes.get(&slot).map_or(0, Vec::capacity);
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

fn restore<T>(map: &mut HashMap<usize, T>, slot: usize, value: Option<T>) {
    if let Some(value) = value {
        map.insert(slot, value);
    } else {
        map.remove(&slot);
    }
}
