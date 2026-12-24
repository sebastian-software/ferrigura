// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/topology_preflight.go.

use std::cell::Cell;
use std::fmt;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::LocalKey;

use super::{GraphArena, SlotHint, SourceAbductionId, SourceEdgeAbduction, ViewId};
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::{
    MAX_EDGES, MAX_NODES,
    scratch::{MAX_RETAINED_ENTRIES, Pool, Scratch, ScratchLease},
};
use crate::limits::{
    Cancellation, MAX_ENGINE_WORK_UNITS, MAX_POSITIONED_ROUTE_POINTS, MAX_TOPOLOGY_DEPTH,
    WorkError, WorkGuard,
};

#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod hint_tests;

pub(super) const REFERENCE_LIMIT: usize = 1_000_000;
const PREFLIGHT_WORK_LIMIT: i64 = 8_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreflightError {
    Work(WorkError),
    NodeLimit,
    EdgeLimit,
    RoutePointLimit,
    ReferenceLimit,
    CombineReferenceLimit,
    MissingRecord(&'static str),
    Depth(&'static str),
    Cycle(&'static str),
    TreeOwnership(&'static str),
    TreeNode(i64),
    TreeIndex(&'static str),
}

impl From<WorkError> for PreflightError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl PreflightError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::NodeLimit
            | Self::EdgeLimit
            | Self::RoutePointLimit
            | Self::ReferenceLimit
            | Self::CombineReferenceLimit
            | Self::Depth(_) => crate::Error::WorkLimit,
            Self::MissingRecord(_)
            | Self::Cycle(_)
            | Self::TreeOwnership(_)
            | Self::TreeNode(_)
            | Self::TreeIndex(_) => crate::Error::InvalidGraph,
        }
    }
}

impl fmt::Display for PreflightError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Work(error) => error.fmt(out),
            Self::ReferenceLimit => {
                write!(
                    out,
                    "TALA engine topology references exceed limit {REFERENCE_LIMIT}"
                )
            }
            Self::CombineReferenceLimit => {
                write!(
                    out,
                    "TALA CombineSubgraphs topology references exceed limit {REFERENCE_LIMIT}"
                )
            }
            _ => self.into_layout_error().fmt(out),
        }
    }
}

#[derive(Clone, Copy)]
enum Record {
    Node(usize),
    Edge(usize),
    Cluster(usize),
    Sequence(usize),
    Tree(usize),
    Herd(usize),
    Hierarchy(usize),
}

struct Inventory<'a, 'c> {
    arena: &'a GraphArena,
    guard: WorkGuard<'c>,
    references: usize,
    route_points: usize,
    scratch: ScratchLease<PreflightScratch>,
    hint_access: Option<HintAccess<'a>>,
}

#[derive(Default)]
struct PreflightScratch {
    lists: [Vec<usize>; 7],
    slots: [FastHashMap<usize, usize>; 7],
    child_walk: ChildWalkScratch,
}

#[derive(Default)]
struct ChildWalkScratch {
    known: Vec<Option<Option<usize>>>,
    extra: FastHashMap<Option<usize>, Option<usize>>,
    children: Vec<Option<usize>>,
    stack: Vec<ChildFrame>,
}

struct ChildFrame {
    node: Option<usize>,
    begin: usize,
    cursor: usize,
    end: usize,
    maximum: usize,
}

#[derive(Default)]
struct ParentRelationScratch {
    known: Vec<Option<usize>>,
    extra: FastHashMap<usize, usize>,
    path: Vec<usize>,
}

thread_local! {
    static PREFLIGHT_SCRATCH: Pool<PreflightScratch> = const { Cell::new(None) };
    static PARENT_SCRATCH: Pool<ParentRelationScratch> = const { Cell::new(None) };
}

impl Scratch for PreflightScratch {
    fn pool() -> &'static LocalKey<Pool<Self>> {
        &PREFLIGHT_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        let child = &mut self.child_walk;
        if self
            .lists
            .iter()
            .map(Vec::capacity)
            .chain(self.slots.iter().map(FastHashMap::capacity))
            .chain([
                child.known.capacity(),
                child.extra.capacity(),
                child.children.capacity(),
                child.stack.capacity(),
            ])
            .any(|capacity| capacity > MAX_RETAINED_ENTRIES)
        {
            return false;
        }
        for list in &mut self.lists {
            list.clear();
        }
        for slots in &mut self.slots {
            slots.clear();
        }
        child.known.clear();
        child.extra.clear();
        child.children.clear();
        child.stack.clear();
        true
    }
}

impl Scratch for ParentRelationScratch {
    fn pool() -> &'static LocalKey<Pool<Self>> {
        &PARENT_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        if [
            self.known.capacity(),
            self.extra.capacity(),
            self.path.capacity(),
        ]
        .into_iter()
        .any(|capacity| capacity > MAX_RETAINED_ENTRIES)
        {
            return false;
        }
        self.known.clear();
        self.extra.clear();
        self.path.clear();
        true
    }
}

/// Concurrent or reentrant readers use the map inventory while this capture
/// owns the record hints. The lease has no allocation or callback under a lock.
struct HintAccess<'a>(&'a AtomicBool);

impl<'a> HintAccess<'a> {
    fn acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for HintAccess<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

const NODES: usize = 0;
const TREES: usize = 4;
const HERDS: usize = 5;
const HIERARCHIES: usize = 6;

impl Inventory<'_, '_> {
    fn charge_references(&mut self, count: usize) -> Result<(), PreflightError> {
        self.references = self
            .references
            .checked_add(count)
            .filter(|&n| n <= REFERENCE_LIMIT)
            .ok_or(PreflightError::ReferenceLimit)?;
        Ok(())
    }

    fn spare(&mut self, len: usize, capacity: usize) -> Result<(), PreflightError> {
        self.charge_references(capacity - len)?;
        self.guard.check()?;
        Ok(())
    }

    fn record(&mut self, record: Record) -> Result<(), PreflightError> {
        let (list, item, len, name) = match record {
            Record::Node(n) => (NODES, n, self.arena.node_state.len(), "node"),
            Record::Edge(e) => (1, e, self.arena.ordered_graph.edges.len(), "edge"),
            Record::Cluster(c) => (2, c, self.arena.cluster_records.len(), "cluster"),
            Record::Sequence(s) => (3, s, self.arena.sequence_records.len(), "sequence"),
            Record::Tree(t) => (TREES, t, self.arena.tree_records.len(), "tree"),
            Record::Herd(h) => (HERDS, h, self.arena.herd_records.len(), "herd"),
            Record::Hierarchy(h) => (
                HIERARCHIES,
                h,
                self.arena.hierarchy_records.len(),
                "hierarchy",
            ),
        };
        if item >= len {
            return Err(PreflightError::MissingRecord(name));
        }
        self.charge_references(1)?;
        self.guard.step()?;
        let scratch = &mut *self.scratch;
        let queue = &mut scratch.lists[list];
        let hint = if self.hint_access.is_some() {
            match record {
                Record::Node(node) => Some(&self.arena.node_state[node].preflight_slot),
                Record::Edge(edge) => Some(&self.arena.edge_preflight_slots[edge]),
                _ => None,
            }
        } else {
            None
        };
        if inventory_slot(queue, &scratch.slots[list], hint, item).is_some() {
            return Ok(());
        }
        if list == NODES && queue.len() == MAX_NODES {
            return Err(PreflightError::NodeLimit);
        }
        if list == 1 && queue.len() == MAX_EDGES {
            return Err(PreflightError::EdgeLimit);
        }
        if let Some(hint) = hint {
            hint.set(i32::try_from(queue.len()).expect("bounded source preflight inventory"));
        } else {
            scratch.slots[list].insert(item, queue.len());
        }
        queue.push(item);
        Ok(())
    }

    fn node(&mut self, node: Option<usize>) -> Result<(), PreflightError> {
        if let Some(node) = node {
            self.record(Record::Node(node))?;
        }
        Ok(())
    }

    fn nodes(&mut self, nodes: &[usize], capacity: usize) -> Result<(), PreflightError> {
        self.spare(nodes.len(), capacity)?;
        for &node in nodes {
            self.record(Record::Node(node))?;
        }
        Ok(())
    }

    fn queue_abductions(
        &mut self,
        records: &super::TopologySlice<SourceEdgeAbduction>,
        pending: &mut Vec<SourceEdgeAbduction>,
        seen: &mut FastHashSet<SourceAbductionId>,
    ) -> Result<(), PreflightError> {
        self.spare(records.len(), records.capacity())?;
        for record in records {
            self.charge_references(1)?;
            self.guard.step()?;
            if seen.insert(record.identity) {
                pending.push(*record);
            }
        }
        Ok(())
    }

    fn forest_records(
        &mut self,
        roots: &super::TopologySlice<super::TreeId>,
        kind: &'static str,
    ) -> Result<(), PreflightError> {
        self.spare(roots.len(), roots.capacity())?;
        for tree in roots {
            if tree.0 >= self.arena.tree_records.len() {
                return Err(PreflightError::MissingRecord(kind));
            }
            self.record(Record::Tree(tree.0))?;
        }
        Ok(())
    }

    fn collect_seeds(
        &mut self,
        source: ViewId,
        check_capacity: bool,
    ) -> Result<(), PreflightError> {
        let view = self.arena.view(source);
        if check_capacity {
            self.spare(view.nodes.len(), view.nodes.capacity())?;
        }
        for &node in &view.nodes {
            self.record(Record::Node(node))?;
        }
        if check_capacity {
            self.spare(view.edges.len(), view.edges.capacity())?;
        }
        for &edge in &view.edges {
            self.record(Record::Edge(edge))?;
        }
        Ok(())
    }

    fn collect(&mut self, source: ViewId) -> Result<(), PreflightError> {
        self.collect_seeds(source, true)?;
        let arena = self.arena;
        let entities = arena.view(source).entities;
        for (&container, children) in arena.tables.containers.get(entities.containers) {
            self.node(container)?;
            self.nodes(children, children.capacity())?;
        }
        for (&vessel, cluster) in arena.tables.clusters.get(entities.clusters) {
            self.record(Record::Node(vessel))?;
            self.record(Record::Cluster(cluster.0))?;
        }
        for (&vessel, sequence) in arena.tables.sequences.get(entities.sequences) {
            self.record(Record::Node(vessel))?;
            self.record(Record::Sequence(sequence.0))?;
        }
        for (&root, trees) in arena.tables.trees.get(entities.trees) {
            self.node(root)?;
            self.forest_records(trees, "tree root")?;
        }
        if let Some(table) = entities.node_to_tree {
            for (&node, tree) in arena.tables.node_to_tree.get(table) {
                self.record(Record::Node(node))?;
                self.record(Record::Tree(tree.0))?;
            }
        }
        for (&hub, spokes) in arena.tables.hubs.get(entities.hubs) {
            self.record(Record::Node(hub))?;
            self.nodes(spokes, spokes.capacity())?;
        }
        for &node in arena.tables.directions.get(entities.directions).keys() {
            self.node(node)?;
        }
        for node in arena.unset_source_directions(source) {
            self.node(node)?;
        }
        if let Some(table) = entities.common_uncle_siblings {
            for (&node, siblings) in arena.tables.common_uncle_siblings.get(table) {
                self.record(Record::Node(node))?;
                self.nodes(siblings, siblings.capacity())?;
            }
        }

        self.collect_references()
    }

    fn collect_references(&mut self) -> Result<(), PreflightError> {
        let arena = self.arena;
        let mut cursor = [0; 7];
        let mut abductions: Vec<SourceEdgeAbduction> = Vec::new();
        let mut seen_abductions = FastHashSet::default();
        let mut next_abduction = 0;
        loop {
            let next = cursor.iter().enumerate().find_map(|(kind, &cursor)| {
                self.scratch.lists[kind]
                    .get(cursor)
                    .copied()
                    .map(|entry| (kind, entry))
            });
            if next.is_none_or(|(kind, _)| kind >= HERDS)
                && let Some(abduction) = abductions.get(next_abduction)
            {
                next_abduction += 1;
                self.record(Record::Edge(abduction.edge))?;
                self.node(abduction.original_from)?;
                self.node(abduction.original_to)?;
                self.node(abduction.current_from)?;
                self.node(abduction.current_to)?;
                continue;
            }
            let Some((kind, index)) = next else {
                break;
            };
            cursor[kind] += 1;
            match kind {
                NODES => {
                    let state = &arena.node_state[index];
                    let node = &arena.ordered_graph.nodes[index];
                    self.node(node.parent)?;
                    self.spare(node.incident_edges.len(), node.incident_edges.capacity())?;
                    for &edge in &node.incident_edges {
                        self.record(Record::Edge(edge))?;
                    }
                    for &near in &state.nears {
                        self.record(Record::Node(near))?;
                    }
                    for &neighbor in state.long_distance_neighbors.keys() {
                        self.record(Record::Node(neighbor))?;
                    }
                    if let Some(cluster) = state.cluster {
                        self.record(Record::Cluster(cluster.0))?;
                    }
                    if let Some(sequence) = state.sequence {
                        self.record(Record::Sequence(sequence.0))?;
                    }
                    if let Some(herd) = state.herd {
                        self.record(Record::Herd(herd.0))?;
                    }
                    if let Some(hierarchy) = state.hierarchy {
                        self.record(Record::Hierarchy(hierarchy.0))?;
                    }
                }
                1 => {
                    let edge = &arena.ordered_graph.edges[index];
                    self.record(Record::Node(edge.from))?;
                    self.record(Record::Node(edge.to))?;
                    if let Some(points) = arena.edge_routes.get(&index) {
                        self.route_points = self
                            .route_points
                            .checked_add(points.capacity())
                            .filter(|&count| count <= MAX_POSITIONED_ROUTE_POINTS)
                            .ok_or(PreflightError::RoutePointLimit)?;
                        let null_points = arena.graph_json_metadata.null_route_points(index);
                        for point in 0..points.len() {
                            if null_points.is_some_and(|points| points.contains(&point)) {
                                return Err(PreflightError::MissingRecord("edge route point"));
                            }
                            self.guard.step()?;
                        }
                    }
                }
                2 => {
                    let cluster = &arena.cluster_records[index];
                    self.record(Record::Node(
                        cluster
                            .vessel
                            .ok_or(PreflightError::MissingRecord("cluster vessel"))?,
                    ))?;
                    self.node(cluster.container)?;
                    self.nodes(&cluster.nodes, cluster.nodes.capacity())?;
                    self.queue_abductions(
                        &cluster.abductions,
                        &mut abductions,
                        &mut seen_abductions,
                    )?;
                }
                3 => {
                    let sequence = &arena.sequence_records[index];
                    self.record(Record::Node(
                        sequence
                            .vessel
                            .ok_or(PreflightError::MissingRecord("sequence vessel"))?,
                    ))?;
                    self.node(sequence.container)?;
                    self.nodes(&sequence.nodes, sequence.nodes.capacity())?;
                    self.queue_abductions(
                        &sequence.abductions,
                        &mut abductions,
                        &mut seen_abductions,
                    )?;
                }
                TREES => {
                    let tree = &arena.tree_records[index];
                    self.record(Record::Node(tree.node))?;
                    if let Some(parent) = tree.parent {
                        self.record(Record::Tree(parent.0))?;
                    }
                    if let Some(edge) = tree.sentinel_edge {
                        self.record(Record::Edge(edge))?;
                    }
                    self.forest_records(&tree.children, "tree child")?;
                }
                HERDS => {
                    let herd = &arena.herd_records[index];
                    for &node in herd
                        .opposite_side_paired
                        .iter()
                        .chain(&herd.same_side_paired)
                    {
                        self.record(Record::Node(node))?;
                    }
                }
                HIERARCHIES => {
                    let hierarchy = &arena.hierarchy_records[index];
                    for &node in hierarchy.levels.keys() {
                        self.record(Record::Node(node))?;
                    }
                }
                _ => unreachable!("inventory record kind"),
            }
        }
        Ok(())
    }
}

impl GraphArena {
    pub(super) fn validate_combination_views(
        &self,
        master: ViewId,
        components: &[ViewId],
        cancellation: Cancellation<'_>,
        location: &'static str,
    ) -> Result<(), PreflightError> {
        self.validate_combination_records(master, components, cancellation, location)
            .map_err(|error| match error {
                PreflightError::ReferenceLimit => PreflightError::CombineReferenceLimit,
                other => other,
            })
    }

    fn validate_combination_records(
        &self,
        master: ViewId,
        components: &[ViewId],
        cancellation: Cancellation<'_>,
        location: &'static str,
    ) -> Result<(), PreflightError> {
        let Some(master_view) = self.views.get(master.0) else {
            return Err(PreflightError::MissingRecord("master graph"));
        };
        self.validate_source_view(master, cancellation, location)?;
        if components.len() > MAX_NODES {
            return Err(PreflightError::NodeLimit);
        }
        let mut seen = FastHashSet::from_iter([master_view.entities]);
        for &view in components {
            let source = self
                .views
                .get(view.0)
                .ok_or(PreflightError::MissingRecord("subgraph"))?;
            if seen.insert(source.entities) {
                self.validate_source_view(view, cancellation, location)?;
            }
        }
        let mut inventory = self.preflight_inventory(cancellation, location, false)?;
        for view in std::iter::once(master).chain(components.iter().copied()) {
            inventory.collect_seeds(view, false)?;
        }
        inventory.collect_references()?;
        let nodes = &inventory.scratch.lists[NODES];
        let slot = |node| inventory_slot(nodes, &inventory.scratch.slots[NODES], None, node);
        self.validate_source_parents(nodes, slot, &mut inventory.guard)?;
        inventory.guard.finish()?;
        Ok(())
    }

    fn preflight_inventory<'a, 'c>(
        &'a self,
        cancellation: Cancellation<'c>,
        location: &'static str,
        use_hints: bool,
    ) -> Result<Inventory<'a, 'c>, PreflightError> {
        let mut guard = WorkGuard::new(cancellation, location, MAX_ENGINE_WORK_UNITS)?;
        guard.set_limit(PREFLIGHT_WORK_LIMIT);
        Ok(Inventory {
            arena: self,
            guard,
            references: 0,
            route_points: 0,
            scratch: ScratchLease::new(),
            hint_access: use_hints
                .then(|| HintAccess::acquire(&self.preflight_hint_access))
                .flatten(),
        })
    }

    fn validate_source_parents(
        &self,
        nodes: &[usize],
        slot: impl Fn(usize) -> Option<usize>,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), PreflightError> {
        let raw = |node: usize| self.ordered_graph.nodes[node].parent;
        check_parents(nodes, &slot, raw, "container parent", guard)?;
        check_parents(
            nodes,
            &slot,
            |node| self.owning_container(node),
            "effective container parent",
            guard,
        )?;
        check_parents(
            nodes,
            slot,
            |node| self.ancestry_parent(node),
            "ancestry parent",
            guard,
        )
    }

    pub(crate) fn validate_source_view(
        &self,
        source: ViewId,
        cancellation: Cancellation<'_>,
        location: &'static str,
    ) -> Result<(), PreflightError> {
        self.validate_source_view_with_inventory(source, cancellation, location, true)
    }

    pub(super) fn validate_shared_source_view(
        &self,
        source: ViewId,
        cancellation: Cancellation<'_>,
        location: &'static str,
    ) -> Result<(), PreflightError> {
        self.validate_source_view_with_inventory(source, cancellation, location, false)
    }

    fn validate_source_view_with_inventory(
        &self,
        source: ViewId,
        cancellation: Cancellation<'_>,
        location: &'static str,
        use_hints: bool,
    ) -> Result<(), PreflightError> {
        let mut inventory = self.preflight_inventory(cancellation, location, use_hints)?;
        inventory.collect(source)?;
        let guard = &mut inventory.guard;
        let PreflightScratch {
            lists,
            slots,
            child_walk,
        } = &mut *inventory.scratch;
        let hint_access = &inventory.hint_access;
        let nodes = &lists[NODES];
        let slot = |node: usize| {
            let hint = hint_access
                .as_ref()
                .and_then(|_| self.node_state.get(node))
                .map(|state| &state.preflight_slot);
            inventory_slot(nodes, &slots[NODES], hint, node)
        };
        self.validate_source_parents(nodes, slot, guard)?;

        let entities = self.view(source).entities;
        let containers = self.tables.containers.get(entities.containers);
        let clusters = self.tables.clusters.get(entities.clusters);
        let sequences = self.sequences(source);
        let starts = containers
            .contains_key(&None)
            .then_some(None)
            .into_iter()
            .chain(nodes.iter().copied().map(Some));
        check_children(
            starts,
            (nodes.len() + 1, child_walk),
            |node| node.map_or(Some(nodes.len()), slot),
            |node, children| {
                children.extend(
                    containers
                        .get(&node)
                        .filter(|_| node.is_none_or(|n| self.node_state[n].is_container))
                        .into_iter()
                        .flatten()
                        .copied()
                        .map(Some),
                );
                if let Some(node) = node {
                    if self.node_state[node].is_cluster_vessel {
                        let cluster = clusters
                            .get(&node)
                            .ok_or(PreflightError::MissingRecord("cluster vessel"))?;
                        children.extend(
                            self.cluster_records[cluster.0]
                                .nodes
                                .iter()
                                .copied()
                                .map(Some),
                        );
                    }
                    if let Some(sequence) = sequences.get(&node) {
                        children.extend(
                            self.sequence_records[sequence.0]
                                .nodes
                                .iter()
                                .copied()
                                .map(Some),
                        );
                    }
                }
                Ok(())
            },
            |node| usize::from(node.is_some()),
            "descendant",
            guard,
        )?;

        let trees = &lists[TREES];
        let tree_slot = |tree| slots[TREES].get(&tree).copied();
        check_children(
            trees.iter().copied().map(Some),
            (trees.len(), child_walk),
            |tree| tree.and_then(tree_slot),
            |tree, children| {
                let tree = tree.expect("tree child check has a typed tree slot");
                children.extend(self.tree_records[tree].children.iter().map(|id| Some(id.0)));
                Ok(())
            },
            |_| 1,
            "tree child",
            guard,
        )?;
        check_parents(
            trees,
            tree_slot,
            |tree| self.tree_records[tree].parent.map(|id| id.0),
            "tree parent",
            guard,
        )?;
        self.validate_installed_trees(source, guard)?;
        guard.finish()?;
        Ok(())
    }

    fn validate_installed_trees(
        &self,
        source: ViewId,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), PreflightError> {
        let entities = self.view(source).entities;
        let roots = self.tables.trees.get(entities.trees);
        let mut installed = FastHashMap::default();
        let mut by_node = FastHashMap::default();
        for root in roots.values().flatten() {
            let mut pending = vec![(*root, None)];
            while let Some((tree, parent)) = pending.pop() {
                guard.step()?;
                let record = &self.tree_records[tree.0];
                if let Some(owner) = installed.insert(tree, parent) {
                    let message = if parent.is_none() {
                        "tree is listed as more than one root"
                    } else if parent == owner {
                        "tree is repeated under one parent"
                    } else {
                        "tree is shared by multiple parents"
                    };
                    return Err(PreflightError::TreeOwnership(message));
                }
                if by_node.insert(record.node, tree).is_some() {
                    return Err(PreflightError::TreeNode(
                        self.ordered_graph.nodes[record.node].id,
                    ));
                }
                for child in record.children.iter().rev() {
                    if self.tree_records[child.0].parent != Some(tree) {
                        return Err(PreflightError::TreeOwnership(
                            "tree child has an inconsistent parent",
                        ));
                    }
                    pending.push((*child, Some(tree)));
                }
            }
        }
        for root in roots.values().flatten() {
            if let Some(parent) = self.tree_records[root.0].parent {
                if installed.contains_key(&parent) {
                    return Err(PreflightError::TreeOwnership(
                        "tree root also has an installed parent",
                    ));
                }
                let mut occurrences = 0;
                for child in &self.tree_records[parent.0].children {
                    guard.step()?;
                    occurrences += usize::from(child == root);
                }
                if occurrences != 1 {
                    return Err(PreflightError::TreeOwnership(
                        "tree root has an inconsistent placement parent",
                    ));
                }
            }
        }
        if let Some(table) = entities.node_to_tree {
            let index = self.tables.node_to_tree.get(table);
            for (&node, tree) in index {
                if self.tree_records[tree.0].node != node {
                    return Err(PreflightError::TreeIndex(
                        "node-to-tree alias does not match the tree node",
                    ));
                }
                if !installed.is_empty() && !installed.contains_key(tree) {
                    return Err(PreflightError::TreeIndex(
                        "node-to-tree alias references a tree outside the installed forest",
                    ));
                }
            }
            if !index.is_empty() && !installed.is_empty() {
                if index.len() != by_node.len() {
                    return Err(PreflightError::TreeIndex(
                        "node-to-tree aliases do not cover the installed forest",
                    ));
                }
                if *index != by_node {
                    return Err(PreflightError::TreeIndex(
                        "node-to-tree aliases do not match the installed forest",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn inventory_slot(
    queue: &[usize],
    map: &FastHashMap<usize, usize>,
    hint: Option<&SlotHint>,
    item: usize,
) -> Option<usize> {
    let Some(hint) = hint else {
        return map.get(&item).copied();
    };
    let slot = usize::try_from(hint.get()).ok()?;
    (queue.get(slot) == Some(&item)).then_some(slot)
}

struct InventoryMarks<'a, Key, Value, Slot> {
    known: &'a mut Vec<Option<Value>>,
    extra: &'a mut FastHashMap<Key, Value>,
    slot: Slot,
}

impl<'a, Key: Copy + Eq + Hash, Value: Copy, Slot: Fn(Key) -> Option<usize>>
    InventoryMarks<'a, Key, Value, Slot>
{
    fn new(
        size: usize,
        slot: Slot,
        known: &'a mut Vec<Option<Value>>,
        extra: &'a mut FastHashMap<Key, Value>,
    ) -> Self {
        known.clear();
        known.resize(size, None);
        extra.clear();
        Self { known, extra, slot }
    }

    fn get(&self, node: Key) -> Option<Value> {
        match (self.slot)(node) {
            Some(slot) => self.known[slot],
            None => self.extra.get(&node).copied(),
        }
    }

    fn insert(&mut self, node: Key, value: Value) {
        if let Some(slot) = (self.slot)(node) {
            self.known[slot] = Some(value);
        } else {
            self.extra.insert(node, value);
        }
    }
}

fn check_parents(
    order: &[usize],
    slot: impl Fn(usize) -> Option<usize>,
    parent: impl Fn(usize) -> Option<usize>,
    name: &'static str,
    guard: &mut WorkGuard<'_>,
) -> Result<(), PreflightError> {
    let mut pooled =
        (order.len() <= MAX_RETAINED_ENTRIES).then(ScratchLease::<ParentRelationScratch>::new);
    let mut temporary = ParentRelationScratch::default();
    let ParentRelationScratch { known, extra, path } =
        pooled.as_deref_mut().unwrap_or(&mut temporary);
    let mut depths = InventoryMarks::new(order.len(), slot, known, extra);
    for &start in order {
        let mut current = Some(start);
        let mut depth = 0;
        while let Some(node) = current {
            if let Some(recorded) = depths.get(node) {
                if recorded == 0 {
                    return Err(PreflightError::Cycle(name));
                }
                depth = recorded;
                break;
            }
            guard.step()?;
            depths.insert(node, 0);
            path.push(node);
            current = parent(node);
        }
        for node in path.drain(..).rev() {
            depth += 1;
            if depth > MAX_TOPOLOGY_DEPTH {
                return Err(PreflightError::Depth(name));
            }
            depths.insert(node, depth);
        }
    }
    Ok(())
}

fn check_children(
    starts: impl IntoIterator<Item = Option<usize>>,
    (inventory_size, scratch): (usize, &mut ChildWalkScratch),
    slot: impl Fn(Option<usize>) -> Option<usize>,
    children: impl Fn(Option<usize>, &mut Vec<Option<usize>>) -> Result<(), PreflightError>,
    weight: impl Fn(Option<usize>) -> usize,
    name: &'static str,
    guard: &mut WorkGuard<'_>,
) -> Result<(), PreflightError> {
    let ChildWalkScratch {
        known,
        extra,
        children: buffer,
        stack,
    } = scratch;
    let mut heights = InventoryMarks::new(inventory_size, slot, known, extra);
    // None marks the active path, including the zero-weight synthetic root.
    let push = |node, buffer: &mut Vec<_>, stack: &mut Vec<_>| {
        let begin = buffer.len();
        children(node, buffer)?;
        stack.push(ChildFrame {
            node,
            begin,
            cursor: begin,
            end: buffer.len(),
            maximum: 0,
        });
        Ok::<_, PreflightError>(())
    };
    for start in starts {
        if heights.get(start).is_some() {
            continue;
        }
        heights.insert(start, None);
        push(start, buffer, stack)?;
        while let Some(frame) = stack.last_mut() {
            if frame.cursor < frame.end {
                let child = buffer[frame.cursor];
                frame.cursor += 1;
                guard.step()?;
                match heights.get(child) {
                    Some(None) => return Err(PreflightError::Cycle(name)),
                    Some(Some(height)) => frame.maximum = frame.maximum.max(height),
                    None => {
                        heights.insert(child, None);
                        push(child, buffer, stack)?;
                    }
                }
            } else {
                let height = frame.maximum + weight(frame.node);
                if height > MAX_TOPOLOGY_DEPTH {
                    return Err(PreflightError::Depth(name));
                }
                heights.insert(frame.node, Some(height));
                buffer.truncate(frame.begin);
                stack.pop();
                if let Some(parent) = stack.last_mut() {
                    parent.maximum = parent.maximum.max(height);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod scratch_tests;
