// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_snapshot}.go.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use super::rollback::{copy_slice, stage};
use super::slots::SnapshotSlots;
use super::{ClusterId, GraphArena, SnapshotError, TreeId, ViewId};
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_views::{
    Direction,
    edge_snapshot::{EdgeGeometryValues, EdgeMutation},
};
use crate::limits::WorkGuard;
use crate::{Error, Point};

pub(in crate::layout_graph::source_views) struct GeometryState {
    view: ViewId,
    active_nodes: Vec<usize>,
    values: GeometryValues,
    edges: Vec<EdgeMutation>,
}

#[derive(Default)]
pub(super) struct GeometryValues {
    nodes: SnapshotSlots,
    clusters: Vec<ClusterGeometry>,
    trees: Vec<(TreeId, Option<Direction>)>,
    pub(super) has_fixed_top_left: bool,
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug))]
pub(super) struct BodyGeometry {
    pub(super) origin: Option<Point>,
    position_identity: u64,
    shared_top_left: Option<(usize, u64)>,
    pub(super) width: f64,
    pub(super) height: f64,
}

struct ClusterGeometry {
    id: ClusterId,
    arrangement: Option<Arrangement>,
    desired_arrangement: Option<Arrangement>,
    padding: f64,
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
    pub(in crate::layout_graph::source_views) fn capture(
        arena: &mut GraphArena,
        view: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, SnapshotError> {
        let nodes = arena.snapshot_geometry_prefix(view, work)?;
        let edges = route_snapshot_slots(arena, view, &nodes, work)?;
        let values = GeometryValues::capture(arena, view, nodes, work)?;
        let edges = edges
            .into_iter()
            .map(|slot| EdgeMutation::capture(arena, slot))
            .collect();
        Ok(Self {
            view,
            active_nodes: stage(&mut arena.view_mut(view).nodes, copy_slice),
            values,
            edges,
        })
    }

    pub(in crate::layout_graph::source_views) fn commit(self, arena: &mut GraphArena) {
        let active = &mut arena.view_mut(self.view).nodes;
        if active.capacity() == self.active_nodes.capacity() && *active == self.active_nodes {
            *active = self.active_nodes;
        }
        for edge in self.edges {
            edge.commit(arena);
        }
    }

    pub(in crate::layout_graph::source_views) fn restore(self, arena: &mut GraphArena) {
        arena.view_mut(self.view).nodes = self.active_nodes;
        self.values.restore(arena);
        for edge in self.edges {
            edge.restore(arena);
        }
    }
}

fn route_snapshot_slots(
    arena: &GraphArena,
    view: ViewId,
    nodes: &[usize],
    work: &mut WorkGuard<'_>,
) -> Result<HashSet<usize>, SnapshotError> {
    let mut edges = HashSet::with_capacity(arena.view(view).edges.len());
    for &edge in &arena.view(view).edges {
        work.step()?;
        if arena.ordered_graph.edges.get(edge).is_none() {
            return Err(SnapshotError::InvalidReference("geometry edge"));
        }
        edges.insert(edge);
    }
    for &node in nodes {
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
    Ok(edges)
}

pub(super) struct PositionedRouteValues {
    rows: HashMap<usize, PositionedEdgeValues>,
}

struct PositionedEdgeValues {
    metadata: EdgeGeometryValues,
    route: Option<SavedRoute>,
}

struct SavedRoute {
    values: Vec<Point>,
    backing: usize,
    retained: Mutex<Option<Vec<Point>>>,
}

impl PositionedRouteValues {
    pub(super) fn stage(&self, arena: &mut GraphArena) -> Vec<(usize, usize)> {
        let mut staged = Vec::new();
        for (&slot, saved) in &self.rows {
            let Some((saved, live)) = saved.route.as_ref().zip(arena.edge_routes.get_mut(&slot))
            else {
                continue;
            };
            if live.as_ptr() as usize != saved.backing {
                continue;
            }
            let working = copy_slice(live);
            staged.push((slot, working.as_ptr() as usize));
            // Keep the rollback allocation alive even when a trial grows or
            // replaces its route. A preserved geometry context shares it.
            *saved.retained.lock().expect("placement route backing") =
                Some(std::mem::replace(live, working));
        }
        staged
    }

    pub(super) fn commit(&self, arena: &mut GraphArena, staged: Vec<(usize, usize)>) {
        for (slot, working) in staged {
            let saved = self.rows[&slot]
                .route
                .as_ref()
                .expect("staged placement route");
            let mut retained = saved.retained.lock().expect("placement route backing");
            if let Some(live) = arena.edge_routes.get_mut(&slot)
                && live.as_ptr() as usize == working
                && retained
                    .as_ref()
                    .is_some_and(|original| original.capacity() == live.capacity())
            {
                let mut original = retained.take().expect("checked retained allocation");
                restore_route_values(&mut original, live);
                *live = original;
            }
        }
    }

    pub(super) fn restore(&self, arena: &mut GraphArena) {
        for (&slot, saved) in &self.rows {
            saved.metadata.clone().restore(arena, slot);
            let Some(saved) = &saved.route else {
                arena.edge_routes.remove(&slot);
                continue;
            };
            if let Some(mut original) = saved
                .retained
                .lock()
                .expect("placement route backing")
                .take()
            {
                restore_route_values(&mut original, &saved.values);
                arena.edge_routes.insert(slot, original);
            } else if let Some(live) = arena.edge_routes.get_mut(&slot)
                && live.capacity() == saved.values.capacity()
            {
                restore_route_values(live, &saved.values);
            } else {
                arena.edge_routes.insert(slot, copy_slice(&saved.values));
            }
        }
    }
}

fn restore_route_values(live: &mut Vec<Point>, values: &[Point]) {
    live.clear();
    live.extend_from_slice(values);
}

impl GeometryValues {
    pub(super) fn capture_route_values(
        arena: &GraphArena,
        view: ViewId,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<PositionedRouteValues, SnapshotError> {
        let edges = route_snapshot_slots(arena, view, nodes, work)?;
        let rows = edges
            .into_iter()
            .map(|slot| {
                let route = arena.edge_routes.get(&slot).map(|points| SavedRoute {
                    values: copy_slice(points),
                    backing: points.as_ptr() as usize,
                    retained: Mutex::new(None),
                });
                let metadata = EdgeGeometryValues::capture(arena, slot);
                (slot, PositionedEdgeValues { metadata, route })
            })
            .collect();
        Ok(PositionedRouteValues { rows })
    }

    pub(super) fn clear(&mut self) {
        self.nodes.clear();
        self.clusters.clear();
        self.trees.clear();
        self.has_fixed_top_left = false;
    }

    fn capture(
        arena: &GraphArena,
        view: ViewId,
        nodes: Vec<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, SnapshotError> {
        let mut values = Self::default();
        values.refresh(arena, view, nodes, work)?;
        Ok(values)
    }

    pub(super) fn refresh(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        nodes: Vec<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), SnapshotError> {
        self.clear();
        self.has_fixed_top_left = nodes
            .iter()
            .any(|&slot| arena.ordered_graph.nodes[slot].fixed_top_left.is_some());
        if let Some(index) = arena.node_to_tree(view) {
            self.trees.reserve(index.len());
            for &id in index.values() {
                work.step()?;
                let tree = arena
                    .tree_records
                    .get(id.0)
                    .ok_or(SnapshotError::InvalidReference("node-tree"))?;
                self.trees.push((id, tree.orientation));
            }
        }
        work.finish()?;
        work.finish()?;

        self.nodes.reserve(nodes.len());
        for node in nodes {
            if !self.nodes.recorded_during_capture(arena, node) {
                self.nodes.add(arena, node);
            }
        }
        self.clusters.extend(
            arena
                .clusters(view)
                .values()
                .map(|&id| ClusterGeometry::capture(arena, id)),
        );
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn stored_nodes(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(test)]
    pub(super) fn stored_node_geometry(&self) -> &[(usize, BodyGeometry)] {
        self.nodes.entries()
    }

    pub(super) fn body(&self, arena: &GraphArena, slot: usize) -> Option<BodyGeometry> {
        self.nodes.lookup(arena, Some(slot))
    }

    pub(super) fn owns_top_left(&self, arena: &GraphArena, node: usize) -> bool {
        arena.node_state[node].position_alias().is_none_or(|alias| {
            !self.nodes.entries().iter().any(|&(slot, _)| {
                slot != node && arena.node_state[slot].position_alias() == Some(alias)
            })
        })
    }

    pub(super) fn restore(&self, arena: &mut GraphArena) {
        let mut restored_aliases = HashMap::new();
        for &(slot, node) in self.nodes.entries() {
            let state = &mut arena.node_state[slot];
            state.top_left = node.origin;
            state.position_identity = node.position_identity;
            state.shared_top_left = node.shared_top_left;
            if let Some(alias) = state.position_alias() {
                restored_aliases.insert(alias, state.top_left);
            }
            let body = &mut arena.ordered_graph.nodes[slot];
            body.width = node.width;
            body.height = node.height;
        }
        if !restored_aliases.is_empty() {
            for state in &mut arena.node_state {
                if let Some(restored) = state
                    .position_alias()
                    .and_then(|alias| restored_aliases.get(&alias))
                {
                    state.top_left = *restored;
                }
            }
        }
        for cluster in &self.clusters {
            let record = &mut arena.cluster_records[cluster.id.0];
            record.arrangement = cluster.arrangement;
            record.desired_arrangement = cluster.desired_arrangement;
            record.padding = cluster.padding;
        }
        for &(id, orientation) in &self.trees {
            arena.tree_records[id.0].orientation = orientation;
        }
    }
}

impl BodyGeometry {
    pub(super) fn capture(arena: &GraphArena, slot: usize) -> Self {
        let node = &arena.ordered_graph.nodes[slot];
        let state = &arena.node_state[slot];
        Self {
            origin: state.top_left,
            position_identity: state.position_identity,
            shared_top_left: state.shared_top_left,
            width: node.width,
            height: node.height,
        }
    }
}

impl PartialEq for BodyGeometry {
    fn eq(&self, other: &Self) -> bool {
        let origin = |point: Point| [point.x.to_bits(), point.y.to_bits()];
        self.origin.map(origin) == other.origin.map(origin)
            && (self.origin.is_none()
                || self.position_identity == other.position_identity
                    && self.shared_top_left == other.shared_top_left)
            && self.width.to_bits() == other.width.to_bits()
            && self.height.to_bits() == other.height.to_bits()
    }
}

impl ClusterGeometry {
    fn capture(arena: &GraphArena, id: ClusterId) -> Self {
        let cluster = &arena.cluster_records[id.0];
        Self {
            id,
            arrangement: cluster.arrangement,
            desired_arrangement: cluster.desired_arrangement,
            padding: cluster.padding,
        }
    }
}

impl PartialEq for ClusterGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.arrangement == other.arrangement
            && self.desired_arrangement == other.desired_arrangement
            && self.padding.to_bits() == other.padding.to_bits()
    }
}

/// Source GeometryImage includes top-left identity, unlike the optimizer memo.
#[derive(Default, PartialEq)]
pub(in crate::layout_graph::source_views) struct GapGeometryImage {
    order: Vec<usize>,
    nodes: HashMap<usize, BodyGeometry>,
    clusters: HashMap<ClusterId, ClusterGeometry>,
    trees: HashMap<TreeId, Option<Direction>>,
}

impl GapGeometryImage {
    pub(in crate::layout_graph::source_views) fn capture(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
    ) -> Result<(), Error> {
        let nodes = arena
            .geometry_nodes(view, |_| Ok(()))
            .map_err(SnapshotError::into_layout_error)?;
        self.order.clone_from(&arena.view(view).nodes);
        self.nodes.clear();
        self.nodes.extend(
            nodes
                .into_iter()
                .map(|slot| (slot, BodyGeometry::capture(arena, slot))),
        );
        self.clusters.clear();
        self.clusters.extend(
            arena
                .clusters(view)
                .values()
                .map(|&id| (id, ClusterGeometry::capture(arena, id))),
        );
        self.trees.clear();
        if let Some(index) = arena.node_to_tree(view) {
            self.trees.extend(
                index
                    .values()
                    .map(|&id| (id, arena.tree_records[id.0].orientation)),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod image_tests;
