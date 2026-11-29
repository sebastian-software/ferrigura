// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_snapshot}.go.

use std::collections::{HashMap, HashSet};

use super::rollback::{copy_slice, stage};
use super::{ClusterId, GraphArena, SnapshotError, TreeId, ViewId};
use crate::layout_graph::source_views::{
    Direction, EdgeEndpointLabels, EdgeLabelState, SequenceEdgeFacts,
};
use crate::layout_graph::{LayoutEdge, leaf_clusters::Arrangement};
use crate::limits::WorkGuard;
use crate::{Error, Point};

struct GeometryState {
    view: ViewId,
    active_nodes: Vec<usize>,
    nodes: Vec<NodeGeometry>,
    clusters: Vec<ClusterGeometry>,
    edges: Vec<EdgeGeometry>,
    trees: Vec<(TreeId, Option<Direction>)>,
}

struct NodeGeometry {
    slot: usize,
    origin: Option<Point>,
    width: f64,
    height: f64,
}

struct ClusterGeometry {
    id: ClusterId,
    arrangement: Option<Arrangement>,
    desired_arrangement: Option<Arrangement>,
    padding: f64,
}

struct EdgeGeometry {
    slot: usize,
    body: LayoutEdge,
    points: Option<Vec<Point>>,
    label: Option<EdgeLabelState>,
    endpoint_labels: Option<EdgeEndpointLabels>,
    columns: Option<[Option<usize>; 2]>,
    arrowheads: Option<[String; 2]>,
    sequence_facts: Option<SequenceEdgeFacts>,
}

impl GraphArena {
    /// Captures the source placement rollback point with edge route capture on.
    /// The caller's work and external RNG progress survive rollback.
    pub(crate) fn geometry_transaction<T>(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        operation: impl FnOnce(&mut Self, &mut WorkGuard<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let state =
            GeometryState::capture(self, view, work).map_err(SnapshotError::into_layout_error)?;
        let mut pending = Pending {
            arena: self,
            state: Some(state),
        };
        let result = operation(pending.arena, work);
        if result.is_ok()
            && let Some(state) = pending.state.take()
        {
            state.commit(pending.arena);
        }
        result
    }
}

struct Pending<'a> {
    arena: &'a mut GraphArena,
    state: Option<GeometryState>,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            state.restore(self.arena);
        }
    }
}

impl GeometryState {
    fn capture(
        arena: &mut GraphArena,
        view: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, SnapshotError> {
        let nodes = arena.snapshot_geometry_prefix(view, work)?;
        let mut edges = HashSet::with_capacity(arena.view(view).edges.len());
        for &edge in &arena.view(view).edges {
            work.step()?;
            if arena.ordered_graph.edges.get(edge).is_none() {
                return Err(SnapshotError::InvalidReference("geometry edge"));
            }
            edges.insert(edge);
        }
        for &node in &nodes {
            work.step()?;
            let body = arena
                .ordered_graph
                .nodes
                .get(node)
                .ok_or(SnapshotError::InvalidReference("geometry node"))?;
            for &edge in &body.incident_edges {
                work.step()?;
                edges.insert(edge);
            }
        }
        for &edge in &edges {
            if arena.ordered_graph.edges.get(edge).is_none() {
                return Err(SnapshotError::InvalidReference("geometry edge"));
            }
            for _ in 0..=arena.point_capacity(edge) {
                work.step()?;
            }
        }
        let mut trees = Vec::new();
        if let Some(index) = arena.node_to_tree(view) {
            trees.reserve(index.len());
            for &id in index.values() {
                work.step()?;
                let tree = arena
                    .tree_records
                    .get(id.0)
                    .ok_or(SnapshotError::InvalidReference("node-tree"))?;
                trees.push((id, tree.orientation));
            }
        }
        work.finish()?;
        work.finish()?;

        let nodes = nodes
            .into_iter()
            .map(|slot| {
                let body = &arena.ordered_graph.nodes[slot];
                NodeGeometry {
                    slot,
                    origin: arena.node_state[slot].top_left,
                    width: body.width,
                    height: body.height,
                }
            })
            .collect();
        let clusters = arena
            .clusters(view)
            .values()
            .map(|&id| {
                let cluster = &arena.cluster_records[id.0];
                ClusterGeometry {
                    id,
                    arrangement: cluster.arrangement,
                    desired_arrangement: cluster.desired_arrangement,
                    padding: cluster.padding,
                }
            })
            .collect();
        let edges = edges
            .into_iter()
            .map(|slot| EdgeGeometry {
                slot,
                body: arena.ordered_graph.edges[slot].clone(),
                points: arena
                    .edge_routes
                    .get_mut(&slot)
                    .map(|points| stage(points, copy_slice)),
                label: arena.edge_labels.get(&slot).copied(),
                endpoint_labels: arena.edge_endpoint_labels.get(&slot).copied(),
                columns: arena.edge_columns.get(&slot).copied(),
                arrowheads: arena.edge_arrowheads.get(&slot).cloned(),
                sequence_facts: arena.sequence_edge_facts.get(&slot).copied(),
            })
            .collect();
        Ok(Self {
            view,
            active_nodes: stage(&mut arena.view_mut(view).nodes, copy_slice),
            nodes,
            clusters,
            edges,
            trees,
        })
    }

    fn commit(self, arena: &mut GraphArena) {
        let active = &mut arena.view_mut(self.view).nodes;
        if active.capacity() == self.active_nodes.capacity() && *active == self.active_nodes {
            *active = self.active_nodes;
        }
        for edge in self.edges {
            if let Some(original) = edge.points
                && let Some(current) = arena.edge_routes.get_mut(&edge.slot)
                && current.capacity() == original.capacity()
                && current.len() == original.len()
                && current
                    .iter()
                    .zip(&original)
                    .all(|(a, b)| a.x.to_bits() == b.x.to_bits() && a.y.to_bits() == b.y.to_bits())
            {
                *current = original;
            }
        }
    }

    fn restore(self, arena: &mut GraphArena) {
        arena.view_mut(self.view).nodes = self.active_nodes;
        for node in self.nodes {
            arena.node_state[node.slot].top_left = node.origin;
            let body = &mut arena.ordered_graph.nodes[node.slot];
            body.width = node.width;
            body.height = node.height;
        }
        for cluster in self.clusters {
            let record = &mut arena.cluster_records[cluster.id.0];
            record.arrangement = cluster.arrangement;
            record.desired_arrangement = cluster.desired_arrangement;
            record.padding = cluster.padding;
        }
        for edge in self.edges {
            arena.ordered_graph.edges[edge.slot] = edge.body;
            restore_edge_field(&mut arena.edge_routes, edge.slot, edge.points);
            restore_edge_field(&mut arena.edge_labels, edge.slot, edge.label);
            restore_edge_field(
                &mut arena.edge_endpoint_labels,
                edge.slot,
                edge.endpoint_labels,
            );
            restore_edge_field(&mut arena.edge_columns, edge.slot, edge.columns);
            restore_edge_field(&mut arena.edge_arrowheads, edge.slot, edge.arrowheads);
            restore_edge_field(
                &mut arena.sequence_edge_facts,
                edge.slot,
                edge.sequence_facts,
            );
        }
        for (id, orientation) in self.trees {
            arena.tree_records[id.0].orientation = orientation;
        }
    }
}

fn restore_edge_field<T>(map: &mut HashMap<usize, T>, slot: usize, value: Option<T>) {
    if let Some(value) = value {
        map.insert(slot, value);
    } else {
        map.remove(&slot);
    }
}
