// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_snapshot}.go.

use std::cell::Cell;
use std::hash::Hash;
use std::thread::LocalKey;

use super::{ClusterId, GraphArena, HierarchyId, SequenceId, SourceEdgeAbduction, TreeId, ViewId};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::{
    MAX_EDGES, MAX_NODES,
    scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease},
};
use crate::limits::{WorkError, WorkGuard};

mod geometry;
pub(super) use geometry::{GapGeometryImage, GeometryState};
mod ownership;
pub(crate) mod placement_transaction;
mod positions;
pub(crate) use ownership::NodeGraphOwnershipSnapshot;
pub(crate) use positions::SourcePositionSnapshot;
mod rollback;
mod slots;

#[derive(Default)]
struct GeometryRecordStack {
    nodes: Vec<usize>,
    seen_marks: Vec<u32>,
    seen_gen: u32,
    seen_overflow: FastHashSet<usize>,
}

thread_local! {
    static GEOMETRY_RECORD_STACK: Cell<Option<GeometryRecordStack>> = const { Cell::new(None) };
}

impl Scratch for GeometryRecordStack {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &GEOMETRY_RECORD_STACK
    }

    fn reset_for_pool(&mut self) -> bool {
        if self.nodes.capacity() > MAX_RETAINED_ENTRIES
            || self.seen_marks.capacity() > MAX_RETAINED_ENTRIES
            || self.seen_overflow.capacity() > MAX_RETAINED_ENTRIES
        {
            return false;
        }
        self.nodes.clear();
        self.seen_overflow.clear();
        true
    }
}

#[cfg(test)]
mod charge_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod topology_backing_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SnapshotError {
    Work(WorkError),
    CollectionLimit(&'static str),
    InvalidReference(&'static str),
}

impl From<WorkError> for SnapshotError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl SnapshotError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::CollectionLimit(_) => crate::Error::WorkLimit,
            Self::InvalidReference(_) => crate::Error::InvalidGraph,
        }
    }
}

struct Queue<T> {
    seen: FastHashSet<T>,
    order: Vec<T>,
    cursor: usize,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            seen: FastHashSet::default(),
            order: Vec::new(),
            cursor: 0,
        }
    }
}

impl<T: Copy + Eq + Hash> Queue<T> {
    fn record(
        &mut self,
        value: Option<T>,
        limit: usize,
        name: &'static str,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), SnapshotError> {
        work.step()?;
        if let Some(item) = value {
            if self.seen.contains(&item) {
                return Ok(());
            }
            if self.order.len() == limit {
                return Err(SnapshotError::CollectionLimit(name));
            }
            self.seen.insert(item);
            self.order.push(item);
        }
        Ok(())
    }

    fn next(&mut self) -> Option<T> {
        let result = self.order.get(self.cursor).copied()?;
        self.cursor += 1;
        Some(result)
    }
}

#[derive(Default)]
struct RuntimeObjects {
    nodes: Queue<usize>,
    edges: Queue<usize>,
    clusters: Queue<usize>,
    sequences: Queue<usize>,
    trees: Queue<usize>,
    abductions: Queue<SnapshotAbduction>,
    herds: Queue<usize>,
    hierarchies: Queue<usize>,
}

#[derive(Clone, Copy)]
struct SnapshotAbduction(SourceEdgeAbduction);

impl PartialEq for SnapshotAbduction {
    fn eq(&self, other: &Self) -> bool {
        self.0.identity == other.0.identity
    }
}

impl Eq for SnapshotAbduction {}

impl Hash for SnapshotAbduction {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.0.identity.hash(hasher);
    }
}

impl GraphArena {
    /// Mirrors the Go charge-only snapshot, including its single bulk charge
    /// after the graph and all retained objects have been visited.
    pub(crate) fn charge_topology_snapshot(
        &self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        probe: Option<usize>,
    ) -> Result<bool, SnapshotError> {
        self.snapshot_geometry_prefix(view, work)?;
        let objects = self.collect_snapshot_objects(view, work)?;
        let units = objects.record_count()
            + objects
                .edges
                .order
                .iter()
                .map(|edge| self.point_capacity(*edge))
                .sum::<usize>();
        work.add(i64::try_from(units).map_err(|_| SnapshotError::CollectionLimit("route point"))?)?;
        work.finish()?;
        work.finish()?;
        Ok(probe.is_some_and(|node| objects.nodes.seen.contains(&node)))
    }

    fn capture_topology(
        &self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<RuntimeObjects, SnapshotError> {
        self.snapshot_geometry_prefix(view, work)?;
        let objects = self.collect_snapshot_objects(view, work)?;
        for _ in 0..=objects.nodes.order.len() {
            work.step()?;
        }
        for edge in &objects.edges.order {
            for _ in 0..=self.point_capacity(*edge) {
                work.step()?;
            }
        }
        let groups =
            objects.record_count() - 1 - objects.nodes.order.len() - objects.edges.order.len();
        for _ in 0..groups {
            work.step()?;
        }
        work.finish()?;
        work.finish()?;
        Ok(objects)
    }

    fn point_capacity(&self, edge: usize) -> usize {
        self.edge_routes
            .get(&edge)
            .map_or(0, |points| points.capacity())
    }

    fn snapshot_geometry_prefix(
        &self,
        id: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, SnapshotError> {
        self.geometry_nodes(id, |units| work.add(units).map_err(SnapshotError::from))
    }

    fn geometry_nodes(
        &self,
        id: ViewId,
        mut charge: impl FnMut(i64) -> Result<(), SnapshotError>,
    ) -> Result<Vec<usize>, SnapshotError> {
        let view = self
            .views
            .get(id.0)
            .ok_or(SnapshotError::InvalidReference("graph"))?;
        if view.nodes.len() > MAX_NODES {
            return Err(SnapshotError::CollectionLimit("primary node"));
        }
        if view.edges.len() > MAX_EDGES {
            return Err(SnapshotError::CollectionLimit("primary edge"));
        }
        let entities = view.entities;
        let containers = self.containers(id);
        let clusters = self.clusters(id);
        let sequences = self.sequences(id);
        for (name, size) in [
            ("container", containers.len()),
            ("cluster", clusters.len()),
            ("sequence", sequences.len()),
            ("tree", self.trees(id).len()),
            (
                "node-tree",
                entities
                    .node_to_tree
                    .map_or(0, |table| self.tables.node_to_tree.get(table).len()),
            ),
            ("hub", self.tables.hubs.get(entities.hubs).len()),
            ("direction", self.directions(id).len()),
            (
                "sibling",
                entities.common_uncle_siblings.map_or(0, |table| {
                    self.tables.common_uncle_siblings.get(table).len()
                }),
            ),
        ] {
            if size > MAX_NODES + 1 {
                return Err(SnapshotError::CollectionLimit(name));
            }
        }

        let mut order = Vec::with_capacity(view.nodes.len());
        let mut scratch = ScratchLease::<GeometryRecordStack>::new();
        let node_cap = self.node_state.len();
        if scratch.seen_marks.len() < node_cap {
            scratch.seen_marks.resize(node_cap, 0);
        }
        scratch.seen_gen = scratch.seen_gen.wrapping_add(1);
        if scratch.seen_gen == 0 {
            scratch.seen_marks.fill(0);
            scratch.seen_gen = 1;
        }
        let seen_gen = scratch.seen_gen;
        let GeometryRecordStack {
            nodes: stack,
            seen_marks,
            seen_overflow,
            ..
        } = &mut *scratch;
        let mut seen_count = 0usize;
        let mut visit =
            |node: Option<usize>, charge: &mut dyn FnMut(i64) -> Result<(), SnapshotError>| {
                stack.extend(node);
                while let Some(node) = stack.pop() {
                    let already = if let Some(slot) = seen_marks.get(node) {
                        *slot == seen_gen
                    } else {
                        seen_overflow.contains(&node)
                    };
                    if already {
                        continue;
                    }
                    if seen_count == MAX_NODES {
                        return Err(SnapshotError::CollectionLimit("geometry node"));
                    }
                    charge(1)?;
                    if let Some(slot) = seen_marks.get_mut(node) {
                        *slot = seen_gen;
                    } else {
                        seen_overflow.insert(node);
                    }
                    seen_count += 1;
                    order.push(node);
                    if let Some(children) = containers
                        .get(&Some(node))
                        .filter(|children| !children.is_empty())
                    {
                        charge(
                            i64::try_from(children.len()).map_err(|_| {
                                SnapshotError::CollectionLimit("container children")
                            })?,
                        )?;
                        stack.extend(children.iter().copied());
                    }
                }
                Ok(())
            };
        for &node in &view.nodes {
            visit(Some(node), &mut charge)?;
        }
        for (&container, children) in containers {
            charge(1)?;
            visit(container, &mut charge)?;
            for &child in children {
                visit(Some(child), &mut charge)?;
            }
        }
        for id in clusters.values() {
            charge(1)?;
            let cluster = self
                .cluster_records
                .get(id.0)
                .ok_or(SnapshotError::InvalidReference("cluster"))?;
            visit(cluster.vessel, &mut charge)?;
            visit(cluster.container, &mut charge)?;
            for &node in &cluster.nodes {
                visit(Some(node), &mut charge)?;
            }
        }
        for id in sequences.values() {
            charge(1)?;
            let sequence = self
                .sequence_records
                .get(id.0)
                .ok_or(SnapshotError::InvalidReference("sequence"))?;
            visit(sequence.vessel, &mut charge)?;
            visit(sequence.container, &mut charge)?;
            for &node in &sequence.nodes {
                visit(Some(node), &mut charge)?;
            }
        }
        Ok(order)
    }

    fn collect_snapshot_objects(
        &self,
        id: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<RuntimeObjects, SnapshotError> {
        let view = self.view(id);
        let entities = view.entities;
        let mut objects = RuntimeObjects::default();
        objects.node_list(&view.nodes, work)?;
        for &edge in &view.edges {
            objects.edge(Some(edge), work)?;
        }
        for (&container, children) in self.containers(id) {
            objects.node(container, work)?;
            objects.node_list(children, work)?;
        }
        for (&vessel, &cluster) in self.clusters(id) {
            objects.node(Some(vessel), work)?;
            objects.cluster(Some(cluster), work)?;
        }
        for (&vessel, &sequence) in self.sequences(id) {
            objects.node(Some(vessel), work)?;
            objects.sequence(Some(sequence), work)?;
        }
        for (&node, roots) in self.trees(id) {
            objects.node(node, work)?;
            for &root in roots {
                objects.tree(Some(root), work)?;
            }
        }
        if let Some(table) = entities.node_to_tree {
            for (&node, &tree) in self.tables.node_to_tree.get(table) {
                objects.node(Some(node), work)?;
                objects.tree(Some(tree), work)?;
            }
        }
        for (&hub, spokes) in self.tables.hubs.get(entities.hubs) {
            objects.node(Some(hub), work)?;
            objects.node_list(spokes, work)?;
        }
        if let Some(table) = entities.common_uncle_siblings {
            for (&node, siblings) in self.tables.common_uncle_siblings.get(table) {
                objects.node(Some(node), work)?;
                objects.node_list(siblings, work)?;
            }
        }
        for &node in self.directions(id).keys() {
            objects.node(node, work)?;
        }

        // Restart at the first queue after each expansion. An edge can
        // reveal nodes, and a dormant tree or group can reveal both.
        loop {
            if let Some(slot) = objects.nodes.next() {
                let node = self
                    .ordered_graph
                    .nodes
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("node"))?;
                let state = self
                    .node_state
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("node state"))?;
                objects.node(node.parent, work)?;
                for &near in &state.nears {
                    objects.node(Some(near), work)?;
                }
                for &neighbor in state.long_distance_neighbors.keys() {
                    objects.node(Some(neighbor), work)?;
                }
                for &edge in &node.incident_edges {
                    objects.edge(Some(edge), work)?;
                }
                objects.cluster(state.cluster, work)?;
                objects.sequence(state.sequence, work)?;
                objects
                    .herds
                    .record(state.herd.map(|herd| herd.0), MAX_NODES, "herd", work)?;
                objects.hierarchy(state.hierarchy, work)?;
            } else if let Some(slot) = objects.edges.next() {
                let edge = self
                    .ordered_graph
                    .edges
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("edge"))?;
                objects.node(Some(edge.from), work)?;
                objects.node(Some(edge.to), work)?;
            } else if let Some(slot) = objects.clusters.next() {
                let cluster = self
                    .cluster_records
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("cluster"))?;
                objects.node(cluster.vessel, work)?;
                objects.node(cluster.container, work)?;
                objects.node_list(&cluster.nodes, work)?;
                for &abduction in &cluster.abductions {
                    objects.abductions.record(
                        Some(SnapshotAbduction(abduction)),
                        MAX_EDGES,
                        "edge-abduction",
                        work,
                    )?;
                }
            } else if let Some(slot) = objects.sequences.next() {
                let sequence = self
                    .sequence_records
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("sequence"))?;
                objects.node(sequence.vessel, work)?;
                objects.node(sequence.container, work)?;
                objects.node_list(&sequence.nodes, work)?;
                for &abduction in &sequence.abductions {
                    objects.abductions.record(
                        Some(SnapshotAbduction(abduction)),
                        MAX_EDGES,
                        "edge-abduction",
                        work,
                    )?;
                }
            } else if let Some(slot) = objects.trees.next() {
                let tree = self
                    .tree_records
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("tree"))?;
                objects.node(Some(tree.node), work)?;
                objects.edge(tree.sentinel_edge, work)?;
                objects.tree(tree.parent, work)?;
                for &child in &tree.children {
                    objects.tree(Some(child), work)?;
                }
            } else if let Some(SnapshotAbduction(abduction)) = objects.abductions.next() {
                objects.edge(Some(abduction.edge), work)?;
                for node in [
                    abduction.original_from,
                    abduction.original_to,
                    abduction.current_from,
                    abduction.current_to,
                ] {
                    objects.node(node, work)?;
                }
            } else if let Some(slot) = objects.herds.next() {
                let herd = self
                    .herd_records
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("herd"))?;
                for &node in herd
                    .opposite_side_paired
                    .iter()
                    .chain(&herd.same_side_paired)
                {
                    objects.node(Some(node), work)?;
                }
            } else if let Some(slot) = objects.hierarchies.next() {
                let hierarchy = self
                    .hierarchy_records
                    .get(slot)
                    .ok_or(SnapshotError::InvalidReference("hierarchy"))?;
                for &node in hierarchy.levels.keys() {
                    objects.node(Some(node), work)?;
                }
            } else {
                return Ok(objects);
            }
        }
    }
}

impl RuntimeObjects {
    fn record_count(&self) -> usize {
        1 + self.nodes.order.len()
            + self.edges.order.len()
            + self.clusters.order.len()
            + self.sequences.order.len()
            + self.trees.order.len()
            + self.abductions.order.len()
            + self.herds.order.len()
            + self.hierarchies.order.len()
    }

    fn node(&mut self, id: Option<usize>, work: &mut WorkGuard<'_>) -> Result<(), SnapshotError> {
        self.nodes.record(id, MAX_NODES, "node", work)
    }

    fn node_list(&mut self, list: &[usize], work: &mut WorkGuard<'_>) -> Result<(), SnapshotError> {
        for &node in list {
            self.node(Some(node), work)?;
        }
        Ok(())
    }

    fn edge(&mut self, id: Option<usize>, work: &mut WorkGuard<'_>) -> Result<(), SnapshotError> {
        self.edges.record(id, MAX_EDGES, "edge", work)
    }

    fn cluster(
        &mut self,
        id: Option<ClusterId>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), SnapshotError> {
        self.clusters
            .record(id.map(|id| id.0), MAX_NODES, "cluster", work)
    }

    fn sequence(
        &mut self,
        id: Option<SequenceId>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), SnapshotError> {
        self.sequences
            .record(id.map(|id| id.0), MAX_NODES, "sequence", work)
    }

    fn hierarchy(
        &mut self,
        id: Option<HierarchyId>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), SnapshotError> {
        self.hierarchies
            .record(id.map(|id| id.0), MAX_NODES, "hierarchy", work)
    }

    fn tree(&mut self, id: Option<TreeId>, work: &mut WorkGuard<'_>) -> Result<(), SnapshotError> {
        self.trees
            .record(id.map(|id| id.0), MAX_NODES, "tree", work)
    }
}
