// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_snapshot.go.

use super::super::edge_routes::EdgeRoute;
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use std::hash::Hash;

use super::{GraphArena, RuntimeObjects, SnapshotError, ViewId};
use crate::Point;
use crate::layout_graph::{LayoutEdge, LayoutNode};
use crate::limits::WorkGuard;

use super::super::{
    ClusterMap, ClusterView, CommonUncleSiblings, ContainerMap, DirectionMap, EdgeEndpointLabels,
    EdgeLabelState, EdgeRouteMetadata, GraphEntities, HerdAssignment, HierarchyView, HubMap,
    NodeState, SequenceEdgeFacts, SequenceMap, SequenceView, SlotHint, Tables, TreeId, TreeMap,
    TreeView,
};

impl GraphArena {
    /// Runs a mutation of this view and its captured objects using the caller's
    /// source work guard. Slot arenas may grow; pre-existing slots stay stable.
    /// Returning an error or unwinding restores the original graph state.
    pub(crate) fn topology_transaction<T, E>(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        operation: impl FnOnce(&mut Self, &mut WorkGuard<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<SnapshotError>,
    {
        self.mutate_topology(view, work, None, |arena, work, _, _| operation(arena, work))
    }

    /// Checks whether a required node occurs in the captured source closure.
    pub(crate) fn topology_transaction_with_probe<T, E>(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        probe: usize,
        operation: impl FnOnce(&mut Self, &mut WorkGuard<'_>, bool) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<SnapshotError>,
    {
        self.mutate_topology(view, work, Some(probe), |arena, work, _, tracked| {
            operation(arena, work, tracked)
        })
    }

    pub(crate) fn topology_transaction_with_owned_nodes<T, E>(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        operation: impl FnOnce(&mut Self, &mut WorkGuard<'_>, FastHashSet<usize>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<SnapshotError>,
    {
        self.mutate_topology(view, work, None, |arena, work, snapshot, _| {
            let mut owned =
                FastHashSet::with_capacity_and_hasher(snapshot.nodes.values.len(), FastBuildHasher);
            for &node in &arena.view(view).nodes {
                work.step().map_err(SnapshotError::from)?;
                owned.insert(node);
            }
            for &(node, _) in &snapshot.nodes.values {
                work.step().map_err(SnapshotError::from)?;
                if arena.node_state[node].graph == Some(view) {
                    owned.insert(node);
                }
            }
            operation(arena, work, owned)
        })
    }

    fn mutate_topology<T, E>(
        &mut self,
        view: ViewId,
        work: &mut WorkGuard<'_>,
        probe: Option<usize>,
        operation: impl FnOnce(&mut Self, &mut WorkGuard<'_>, &GraphState, bool) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<SnapshotError>,
    {
        let objects = self.capture_topology(view, work)?;
        let tracked = probe.is_some_and(|node| objects.nodes.seen.contains(&node));
        let state = GraphState::capture(self, view, objects);
        let mut pending = Pending {
            arena: self,
            state: Some(state),
        };
        let snapshot = pending
            .state
            .as_ref()
            .expect("transaction captures a rollback state");
        let result = operation(pending.arena, work, snapshot, tracked);
        if result.is_ok() {
            pending.state = None;
        }
        result
    }
}

struct Pending<'a> {
    arena: &'a mut GraphArena,
    state: Option<GraphState>,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            state.restore(self.arena);
        }
    }
}

/// These values are the original captured allocations. The operation sees
/// working copies at the same arena slots, so rebinding a slice or table
/// cannot discard values still named by the rollback point.
struct GraphState {
    view: ViewId,
    view_count: usize,
    active_nodes: Vec<usize>,
    active_edges: Vec<usize>,
    cell_size: f64,
    is_root_hierarchy: bool,
    entities: GraphEntities,
    containers: TableState<ContainerMap>,
    clusters: TableState<ClusterMap>,
    sequences: TableState<SequenceMap>,
    trees: TableState<TreeMap>,
    node_to_tree: TableState<FastHashMap<usize, TreeId>>,
    hubs: TableState<HubMap>,
    directions: TableState<DirectionMap>,
    common_uncle_siblings: TableState<CommonUncleSiblings>,
    nodes: Slots<LayoutNode>,
    node_state: Slots<NodeState>,
    edges: Slots<LayoutEdge>,
    edge_preflight_slots: Slots<SlotHint>,
    routes: Vec<(usize, Option<EdgeRoute>)>,
    edge_labels: Vec<(usize, Option<EdgeLabelState>)>,
    edge_endpoint_labels: Vec<(usize, Option<EdgeEndpointLabels>)>,
    edge_arrowheads: Vec<(usize, Option<[String; 2]>)>,
    edge_route_metadata: Vec<(usize, Option<EdgeRouteMetadata>)>,
    sequence_edge_facts: Vec<(usize, Option<SequenceEdgeFacts>)>,
    cluster_records: Slots<ClusterView>,
    sequence_records: Slots<SequenceView>,
    tree_records: Slots<TreeView>,
    herd_records: Slots<HerdAssignment>,
    hierarchy_records: Slots<HierarchyView>,
}

impl GraphState {
    fn capture(arena: &mut GraphArena, view: ViewId, objects: RuntimeObjects) -> Self {
        let view_count = arena.views.len();
        let active = &mut arena.views[view.0];
        let entities = active.entities;
        let tables = &mut arena.tables;
        Self {
            view,
            view_count,
            active_nodes: stage(&mut active.nodes, copy_slice),
            active_edges: stage(&mut active.edges, copy_slice),
            cell_size: active.cell_size,
            is_root_hierarchy: active.is_root_hierarchy,
            entities,
            containers: TableState::capture(
                &mut tables.containers,
                Some(entities.containers),
                copy_slice_map,
            ),
            clusters: TableState::capture(
                &mut tables.clusters,
                Some(entities.clusters),
                Clone::clone,
            ),
            sequences: TableState::capture(
                &mut tables.sequences,
                Some(entities.sequences),
                Clone::clone,
            ),
            trees: TableState::capture(&mut tables.trees, Some(entities.trees), Clone::clone),
            node_to_tree: TableState::capture(
                &mut tables.node_to_tree,
                entities.node_to_tree,
                Clone::clone,
            ),
            hubs: TableState::capture(&mut tables.hubs, Some(entities.hubs), Clone::clone),
            directions: TableState::capture(
                &mut tables.directions,
                Some(entities.directions),
                Clone::clone,
            ),
            common_uncle_siblings: TableState::capture(
                &mut tables.common_uncle_siblings,
                entities.common_uncle_siblings,
                Clone::clone,
            ),
            nodes: Slots::capture(
                &mut arena.ordered_graph.nodes,
                &objects.nodes.order,
                |node| LayoutNode {
                    children: copy_slice(&node.children),
                    incident_edges: copy_slice(&node.incident_edges),
                    ..node.clone()
                },
            ),
            node_state: Slots::capture(&mut arena.node_state, &objects.nodes.order, Clone::clone),
            edges: Slots::capture(
                &mut arena.ordered_graph.edges,
                &objects.edges.order,
                Clone::clone,
            ),
            edge_preflight_slots: Slots::capture(
                &mut arena.edge_preflight_slots,
                &objects.edges.order,
                Clone::clone,
            ),
            routes: objects
                .edges
                .order
                .iter()
                .map(|&index| {
                    (
                        index,
                        arena
                            .edge_routes
                            .get_mut(&index)
                            .map(|points| stage(points, Clone::clone)),
                    )
                })
                .collect(),
            edge_labels: objects
                .edges
                .order
                .iter()
                .map(|&index| (index, arena.edge_labels.get(&index).copied()))
                .collect(),
            edge_endpoint_labels: objects
                .edges
                .order
                .iter()
                .map(|&index| (index, arena.edge_endpoint_labels.get(&index).copied()))
                .collect(),
            edge_arrowheads: objects
                .edges
                .order
                .iter()
                .map(|&index| (index, arena.edge_arrowheads.get(&index).cloned()))
                .collect(),
            edge_route_metadata: objects
                .edges
                .order
                .iter()
                .map(|&index| (index, arena.edge_route_metadata.get(&index).cloned()))
                .collect(),
            sequence_edge_facts: objects
                .edges
                .order
                .iter()
                .map(|&index| (index, arena.sequence_edge_facts.get(&index).copied()))
                .collect(),
            cluster_records: Slots::capture(
                &mut arena.cluster_records,
                &objects.clusters.order,
                |cluster| ClusterView {
                    nodes: cluster.nodes.clone(),
                    abductions: cluster.abductions.clone(),
                    ..*cluster
                },
            ),
            sequence_records: Slots::capture(
                &mut arena.sequence_records,
                &objects.sequences.order,
                |sequence| SequenceView {
                    nodes: sequence.nodes.clone(),
                    abductions: sequence.abductions.clone(),
                    ..*sequence
                },
            ),
            herd_records: Slots::capture(
                &mut arena.herd_records,
                &objects.herds.order,
                Clone::clone,
            ),
            hierarchy_records: Slots::capture(
                &mut arena.hierarchy_records,
                &objects.hierarchies.order,
                Clone::clone,
            ),
            tree_records: Slots::capture(&mut arena.tree_records, &objects.trees.order, |tree| {
                TreeView {
                    children: tree.children.clone(),
                    ..*tree
                }
            }),
        }
    }

    fn restore(self, arena: &mut GraphArena) {
        arena.views.truncate(self.view_count);
        let active = &mut arena.views[self.view.0];
        active.nodes = self.active_nodes;
        active.edges = self.active_edges;
        active.cell_size = self.cell_size;
        active.is_root_hierarchy = self.is_root_hierarchy;
        active.entities = self.entities;
        let tables = &mut arena.tables;
        self.containers.restore(&mut tables.containers);
        self.clusters.restore(&mut tables.clusters);
        self.sequences.restore(&mut tables.sequences);
        self.trees.restore(&mut tables.trees);
        self.node_to_tree.restore(&mut tables.node_to_tree);
        self.hubs.restore(&mut tables.hubs);
        self.directions.restore(&mut tables.directions);
        self.common_uncle_siblings
            .restore(&mut tables.common_uncle_siblings);

        for route in self.routes.iter().filter_map(|(_, route)| route.as_ref()) {
            route.restore_source_points();
        }
        restore_sparse(&mut arena.edge_routes, self.edges.len, self.routes);
        restore_sparse(&mut arena.edge_labels, self.edges.len, self.edge_labels);
        restore_sparse(
            &mut arena.edge_endpoint_labels,
            self.edges.len,
            self.edge_endpoint_labels,
        );
        restore_sparse(
            &mut arena.edge_arrowheads,
            self.edges.len,
            self.edge_arrowheads,
        );
        restore_sparse(
            &mut arena.edge_route_metadata,
            self.edges.len,
            self.edge_route_metadata,
        );
        restore_sparse(
            &mut arena.sequence_edge_facts,
            self.edges.len,
            self.sequence_edge_facts,
        );
        self.nodes.restore(&mut arena.ordered_graph.nodes);
        self.node_state.restore(&mut arena.node_state);
        self.edges.restore(&mut arena.ordered_graph.edges);
        self.edge_preflight_slots
            .restore(&mut arena.edge_preflight_slots);
        self.cluster_records.restore(&mut arena.cluster_records);
        self.sequence_records.restore(&mut arena.sequence_records);
        self.tree_records.restore(&mut arena.tree_records);
        self.herd_records.restore(&mut arena.herd_records);
        self.hierarchy_records.restore(&mut arena.hierarchy_records);
    }
}

fn restore_sparse<T>(
    map: &mut FastHashMap<usize, T>,
    extent: usize,
    values: Vec<(usize, Option<T>)>,
) {
    map.retain(|&slot, _| slot < extent);
    for (slot, value) in values {
        if let Some(value) = value {
            map.insert(slot, value);
        } else {
            map.remove(&slot);
        }
    }
}

struct Slots<T> {
    len: usize,
    values: Vec<(usize, T)>,
}

impl<T> Slots<T> {
    fn capture(slots: &mut [T], order: &[usize], duplicate: impl Fn(&T) -> T) -> Self {
        Self {
            len: slots.len(),
            values: order
                .iter()
                .map(|&slot| (slot, stage(&mut slots[slot], &duplicate)))
                .collect(),
        }
    }

    fn restore(self, slots: &mut Vec<T>) {
        slots.truncate(self.len);
        for (slot, value) in self.values {
            slots[slot] = value;
        }
    }
}

struct TableState<T> {
    len: usize,
    value: Option<(usize, T)>,
}

impl<T> TableState<T> {
    fn capture(
        tables: &mut Tables<T>,
        slot: Option<usize>,
        duplicate: impl FnOnce(&T) -> T,
    ) -> Self {
        Self {
            len: tables.0.len(),
            value: slot.map(|slot| (slot, stage(tables.get_mut(slot), duplicate))),
        }
    }

    fn restore(self, tables: &mut Tables<T>) {
        tables.0.truncate(self.len);
        if let Some((slot, value)) = self.value {
            *tables.get_mut(slot) = value;
        }
    }
}

pub(super) fn stage<T>(value: &mut T, duplicate: impl FnOnce(&T) -> T) -> T {
    let working = duplicate(value);
    std::mem::replace(value, working)
}

pub(super) fn copy_slice<T: Clone>(source: &Vec<T>) -> Vec<T> {
    let mut working = Vec::with_capacity(source.capacity());
    working.extend_from_slice(source);
    working
}

fn copy_slice_map<K: Copy + Eq + Hash, V: Clone>(
    source: &FastHashMap<K, Vec<V>>,
) -> FastHashMap<K, Vec<V>> {
    source
        .iter()
        .map(|(&key, values)| (key, copy_slice(values)))
        .collect()
}
