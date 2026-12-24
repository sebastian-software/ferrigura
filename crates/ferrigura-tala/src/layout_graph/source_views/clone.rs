// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/clone.go.

use super::preflight::PreflightError;
use super::{
    ClusterId, ClusterView, GraphArena, GraphEntities, HierarchyId, HierarchyView, LayoutGraph,
    SequenceId, SequenceView, SourceEdgeAbduction, TreeId, TreeView, ViewId,
};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

const STAGE: &str = "CloneGraph";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloneError {
    Preflight(PreflightError),
    Work(WorkError),
    ReservedNode,
    DuplicateNode(i64),
    AuxiliaryNodeId(&'static str, i64),
    MissingNode(i64),
    DuplicateEdgeRecord(i64),
    DuplicateEdgeId(i64),
    VesselKey(&'static str),
    SelfContainingGroup(&'static str, i64),
    SequenceSteps,
    GroupAbduction(i64),
    ContainerRows,
    ContainerChild,
    HubSpoke,
    TreeSentinel,
    TreeSentinelId(i64),
    TreeNodeRepeatsAuxiliary(i64),
    DuplicateTreeOwner(i64),
}

impl From<WorkError> for CloneError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl std::fmt::Display for CloneError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => error.fmt(out),
            Self::AuxiliaryNodeId(relation, id) => {
                write!(
                    out,
                    "cannot clone {relation}: distinct node record reuses ID {id}"
                )
            }
            Self::SelfContainingGroup(kind, id) => {
                write!(
                    out,
                    "cannot clone {kind} {id} because it cannot contain itself"
                )
            }
            Self::TreeSentinelId(id) => {
                write!(
                    out,
                    "cannot clone tree sentinel edge: distinct edge record reuses ID {id}"
                )
            }
            Self::TreeNodeRepeatsAuxiliary(id) => {
                write!(
                    out,
                    "cannot clone tree node {id} because it repeats a non-top-level node record"
                )
            }
            Self::DuplicateTreeOwner(id) => {
                write!(
                    out,
                    "cannot clone tree node {id} with more than one tree owner"
                )
            }
            Self::ContainerChild => {
                out.write_str("cannot clone container child: exact node record is not available")
            }
            Self::HubSpoke => out.write_str(
                "cannot clone hub spoke: exact node record is not included in the graph",
            ),
            error => write!(out, "{error:?}"),
        }
    }
}

impl CloneError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::Preflight(error) => error.into_layout_error(),
            _ => crate::Error::InvalidGraph,
        }
    }
}

impl GraphArena {
    /// Copies the source view's engine records into an independent seed arena.
    pub(crate) fn clone_source_view(
        &self,
        source: ViewId,
        cancellation: Option<Cancellation<'_>>,
    ) -> Result<Self, CloneError> {
        let Some(cancellation) = cancellation else {
            return Err(WorkError {
                location: STAGE,
                kind: crate::limits::WorkErrorKind::MissingContext,
            }
            .into());
        };
        self.validate_shared_source_view(source, cancellation, STAGE)
            .map_err(CloneError::Preflight)?;
        let mut work = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
        self.clone_validated_source_view(source, &mut work)
    }

    fn clone_validated_source_view(
        &self,
        source: ViewId,
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, CloneError> {
        CloneProjection {
            source: self,
            view: source,
            target: GraphArena::from_layout_graph(LayoutGraph {
                direction: None,
                roots: Vec::new(),
                nodes: Vec::new(),
                edges: Vec::new(),
            }),
            nodes: FastHashMap::default(),
            top_level: Vec::new(),
            top_level_ids: FastHashSet::default(),
            detached_trees: Vec::new(),
            edges: FastHashMap::default(),
            edge_slots_by_id: FastHashMap::default(),
        }
        .copy(work)
    }
}

struct CloneProjection<'a> {
    source: &'a GraphArena,
    view: ViewId,
    target: GraphArena,
    /// Entity ID resolution records the exact owning source slot as well.
    nodes: FastHashMap<i64, (usize, usize)>,
    top_level: Vec<usize>,
    top_level_ids: FastHashSet<i64>,
    detached_trees: Vec<usize>,
    edges: FastHashMap<usize, usize>,
    edge_slots_by_id: FastHashMap<i64, usize>,
}

impl CloneProjection<'_> {
    fn copy(mut self, work: &mut WorkGuard<'_>) -> Result<GraphArena, CloneError> {
        let source = self.source.view(self.view);
        let source_entities = source.entities;
        let target = self.target.view(self.target.root()).entities;
        let mut serialized = FastHashSet::default();
        for &node in &source.nodes {
            self.add_node(node, work)?;
            serialized.insert(node);
        }
        let clusters = self.source.tables.clusters.get(source_entities.clusters);
        let sequences = self.source.tables.sequences.get(source_entities.sequences);
        let cluster_order = self.order(clusters.keys().copied().map(Some));
        let sequence_order = self.order(sequences.keys().copied().map(Some));
        let groups = cluster_order
            .iter()
            .map(|&vessel| {
                let vessel = vessel.expect("cluster vessel key");
                (
                    vessel,
                    &self.source.cluster_records[clusters[&vessel].0].nodes,
                )
            })
            .chain(sequence_order.iter().map(|&vessel| {
                let vessel = vessel.expect("sequence vessel key");
                (
                    vessel,
                    &self.source.sequence_records[sequences[&vessel].0].nodes,
                )
            }));
        for (vessel, members) in groups {
            serialized.insert(vessel);
            for &node in members {
                if serialized.insert(node) {
                    self.add_node(node, work)?;
                }
            }
        }
        for &edge in &source.edges {
            work.step()?;
            if self.edges.contains_key(&edge) {
                return Err(CloneError::DuplicateEdgeRecord(
                    self.source.ordered_graph.edges[edge].id,
                ));
            }
            let edge = self.copy_edge(edge, work)?;
            let record = &self.target.ordered_graph.edges[edge];
            self.target.ordered_graph.nodes[record.from]
                .incident_edges
                .push(edge);
            if record.to != record.from {
                self.target.ordered_graph.nodes[record.to]
                    .incident_edges
                    .push(edge);
            }
            self.target.views[0].edges.push(edge);
        }
        self.copy_containers(source_entities, target, work)?;
        for &vessel in cluster_order.iter().flatten() {
            work.step()?;
            let source_group = clusters[&vessel].0;
            let record = &self.source.cluster_records[source_group];
            if record.vessel != Some(vessel) {
                return Err(CloneError::VesselKey("cluster"));
            }
            let id = self.source.ordered_graph.nodes[vessel].id;
            if record
                .container
                .is_some_and(|parent| self.source.ordered_graph.nodes[parent].id == id)
            {
                return Err(CloneError::SelfContainingGroup("cluster", id));
            }
            let vessel = self.auxiliary_node(vessel, true, "cluster vessel")?;
            self.target.node_state[vessel].is_cluster_vessel = true;
            let nodes = self.resolve_members(&record.nodes, work)?;
            let cluster = ClusterId(self.target.cluster_records.len());
            self.target.graph_json_metadata.copy_cluster(
                cluster.0,
                &self.source.graph_json_metadata,
                source_group,
            );
            for &node in &nodes {
                work.step()?;
                self.target.node_state[node].cluster = Some(cluster);
            }
            self.target.cluster_records.push(ClusterView {
                owner: Some(self.target.root()),
                vessel: Some(vessel),
                nodes: nodes.into(),
                abductions: Default::default(),
                arrangement: record.arrangement,
                desired_arrangement: record.desired_arrangement,
                container: record
                    .container
                    .map(|node| self.resolve(node, work))
                    .transpose()?,
                padding: record.padding,
                fixed_size: record.fixed_size,
            });
            self.target
                .tables
                .clusters
                .get_mut(target.clusters)
                .insert(vessel, cluster);
        }
        for &vessel in sequence_order.iter().flatten() {
            work.step()?;
            let record = &self.source.sequence_records[sequences[&vessel].0];
            if record.vessel != Some(vessel) {
                return Err(CloneError::VesselKey("sequence"));
            }
            let id = self.source.ordered_graph.nodes[vessel].id;
            if record
                .container
                .is_some_and(|parent| self.source.ordered_graph.nodes[parent].id == id)
            {
                return Err(CloneError::SelfContainingGroup("sequence", id));
            }
            if record.nodes.len() < 2 {
                return Err(CloneError::SequenceSteps);
            }
            let vessel = self.auxiliary_node(vessel, true, "sequence vessel")?;
            let container = record
                .container
                .map(|node| self.resolve(node, work))
                .transpose()?;
            let nodes = self.resolve_members(&record.nodes, work)?;
            let sequence = SequenceId(self.target.sequence_records.len());
            for &node in &nodes {
                work.step()?;
                self.target.node_state[node].sequence = Some(sequence);
            }
            self.target.sequence_records.push(SequenceView {
                vessel: Some(vessel),
                nodes: nodes.into(),
                container,
                owner: Some(self.target.root()),
                abductions: Default::default(),
            });
            self.target
                .tables
                .sequences
                .get_mut(target.sequences)
                .insert(vessel, sequence);
        }

        let hubs = self.source.tables.hubs.get(source_entities.hubs);
        for hub in self
            .order(hubs.keys().copied().map(Some))
            .into_iter()
            .flatten()
        {
            let owner = self.resolve(hub, work)?;
            let mut spokes = Vec::new();
            for &spoke in &hubs[&hub] {
                if !self.is_exact(spoke) {
                    return Err(CloneError::HubSpoke);
                }
                spokes.push(self.resolve(spoke, work)?);
            }
            self.target
                .tables
                .hubs
                .get_mut(target.hubs)
                .insert(owner, spokes.into());
        }
        for vessel in cluster_order.into_iter().flatten() {
            let record = &self.source.cluster_records[clusters[&vessel].0];
            let target_vessel = self.nodes[&self.source.ordered_graph.nodes[vessel].id].1;
            let target_cluster = self.target.tables.clusters.get(target.clusters)[&target_vessel];
            self.target.cluster_records[target_cluster.0].abductions =
                self.copy_abductions(&record.abductions, work)?.into();
        }
        for vessel in sequence_order.into_iter().flatten() {
            let record = &self.source.sequence_records[sequences[&vessel].0];
            let target_vessel = self.nodes[&self.source.ordered_graph.nodes[vessel].id].1;
            let target_sequence =
                self.target.tables.sequences.get(target.sequences)[&target_vessel];
            self.target.sequence_records[target_sequence.0].abductions =
                self.copy_abductions(&record.abductions, work)?.into();
        }
        self.copy_trees(source_entities, target, work)?;

        for &node in self.top_level.iter().chain(&self.detached_trees) {
            let (_, target) = self.nodes[&self.source.ordered_graph.nodes[node].id];
            let near_order =
                self.order(self.source.node_state[node].nears.iter().copied().map(Some));
            for near in near_order.into_iter().flatten() {
                work.step()?;
                let near = self.resolve(near, work)?;
                if target != near {
                    self.target.node_state[target].nears.insert(near);
                    self.target.node_state[near].nears.insert(target);
                }
            }
        }
        self.copy_hierarchies(work)?;
        for (&container, &direction) in self
            .source
            .tables
            .directions
            .get(source_entities.directions)
        {
            let container = container.map(|node| self.resolve(node, work)).transpose()?;
            if let Some(node) = container {
                self.target.ordered_graph.nodes[node].direction = Some(direction);
            } else {
                self.target.ordered_graph.direction = Some(direction);
            }
            self.target
                .tables
                .directions
                .get_mut(target.directions)
                .insert(container, direction);
        }
        for container in self.source.unset_source_directions(self.view) {
            let container = container.map(|node| self.resolve(node, work)).transpose()?;
            self.target
                .record_unset_source_direction(self.target.root(), container);
        }
        for &node in &self.top_level {
            work.step()?;
            let (_, node) = self.nodes[&self.source.ordered_graph.nodes[node].id];
            let state = &self.target.node_state[node];
            let active = |vessel: Option<usize>| {
                vessel.is_some_and(|vessel| self.target.node_state[vessel].graph.is_some())
            };
            if state
                .cluster
                .is_some_and(|id| active(self.target.cluster_records[id.0].vessel))
                || state
                    .sequence
                    .is_some_and(|id| active(self.target.sequence_records[id.0].vessel))
            {
                continue;
            }
            self.target.views[0].nodes.push(node);
        }
        self.target.views[0].cell_size = source.cell_size;
        self.target.views[0].is_root_hierarchy = source.is_root_hierarchy;
        *self.target.views[0].routing_costs_mut() = source.routing_costs();
        work.finish()?;
        Ok(self.target)
    }

    fn copy_hierarchies(&mut self, work: &mut WorkGuard<'_>) -> Result<(), CloneError> {
        let mut seen = FastHashSet::default();
        for &node in &self.source.view(self.view).nodes {
            work.step()?;
            let Some(id) = self.source.node_state[node].hierarchy else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            let hierarchy = HierarchyId(self.target.hierarchy_records.len());
            let source = &self.source.hierarchy_records[id.0];
            let mut levels =
                FastHashMap::with_capacity_and_hasher(source.levels.len(), FastBuildHasher);
            for (&member, &level) in &source.levels {
                let copied = self.resolve(member, work)?;
                levels.insert(copied, level);
                self.target.graph_json_metadata.copy_rank(
                    (hierarchy.0, copied),
                    &self.source.graph_json_metadata,
                    (id.0, member),
                );
                self.target.node_state[copied].hierarchy = Some(hierarchy);
            }
            // The pinned clone deliberately preserves the map but creates a
            // fresh record with Go's zero-value LevelCount.
            self.target.hierarchy_records.push(HierarchyView {
                levels,
                level_count: 0,
            });
        }
        Ok(())
    }

    fn add_node(&mut self, node: usize, work: &mut WorkGuard<'_>) -> Result<(), CloneError> {
        work.step()?;
        let id = self.source.ordered_graph.nodes[node].id;
        if self.nodes.contains_key(&id) {
            return Err(CloneError::DuplicateNode(id));
        }
        self.auxiliary_node(node, false, "node")?;
        self.top_level.push(node);
        self.top_level_ids.insert(id);
        Ok(())
    }

    fn auxiliary_node(
        &mut self,
        source: usize,
        detached: bool,
        relation: &'static str,
    ) -> Result<usize, CloneError> {
        let mut record = self.source.ordered_graph.nodes[source].clone();
        if record.id == 0 {
            return Err(CloneError::ReservedNode);
        }
        if let Some(&(original, cloned)) = self.nodes.get(&record.id) {
            return if original == source {
                Ok(cloned)
            } else {
                Err(CloneError::AuxiliaryNodeId(relation, record.id))
            };
        }
        let cloned = self.target.ordered_graph.nodes.len();
        self.nodes.insert(record.id, (source, cloned));
        record.parent = None;
        record.direction = None;
        record.children.clear();
        record.incident_edges.clear();
        record.packing_decoration.label_position_fixed = false;
        record.packing_decoration.icon_position_fixed = false;
        self.target.ordered_graph.nodes.push(record);
        let mut state = self.source.node_state[source].clone();
        state.shared_top_left = None;
        state.graph = (!detached).then_some(self.target.root());
        state.nears.clear();
        state.long_distance_neighbors.clear();
        state.cluster = None;
        state.sequence = None;
        state.hierarchy = None;
        state.herd = None;
        state.is_container = false;
        state.is_cluster_vessel = false;
        state.margin = [0.0; 4];
        state.loop_offsets = None;
        state.raw_loop_offsets = None;
        state.separate_loop_corners = false;
        state.padding = [0.0; 4];
        self.target.node_state.push(state);
        self.target
            .graph_json_metadata
            .copy_node(cloned, &self.source.graph_json_metadata, source);
        Ok(cloned)
    }

    fn order(&self, nodes: impl Iterator<Item = Option<usize>>) -> Vec<Option<usize>> {
        let mut nodes: Vec<_> = nodes.collect();
        self.source.sort_source_nodes_by_id(&mut nodes);
        nodes
    }

    fn is_exact(&self, node: usize) -> bool {
        self.nodes
            .get(&self.source.ordered_graph.nodes[node].id)
            .is_some_and(|&(source, _)| source == node)
    }

    fn resolve(&self, node: usize, work: &mut WorkGuard<'_>) -> Result<usize, CloneError> {
        work.step()?;
        let id = self.source.ordered_graph.nodes[node].id;
        self.nodes
            .get(&id)
            .map(|&(_, cloned)| cloned)
            .ok_or(CloneError::MissingNode(id))
    }

    fn resolve_members(
        &self,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, CloneError> {
        nodes.iter().map(|&node| self.resolve(node, work)).collect()
    }

    fn copy_edge(&mut self, edge: usize, work: &mut WorkGuard<'_>) -> Result<usize, CloneError> {
        let mut record = self.source.ordered_graph.edges[edge].clone();
        let cloned = self.target.ordered_graph.edges.len();
        if record.id != 0 && self.edge_slots_by_id.insert(record.id, cloned).is_some() {
            return Err(CloneError::DuplicateEdgeId(record.id));
        }
        record.from = self.resolve(record.from, work)?;
        record.to = self.resolve(record.to, work)?;
        record.is_curve = false;
        if let Some(&facts) = self.source.sequence_edge_facts.get(&edge) {
            self.target.sequence_edge_facts.insert(cloned, facts);
        }
        if let Some(mut label) = self.source.edge_labels.get(&edge).copied() {
            label.fixed = false;
            self.target.edge_labels.insert(cloned, label);
        }
        if let Some(&labels) = self.source.edge_endpoint_labels.get(&edge) {
            self.target.edge_endpoint_labels.insert(cloned, labels);
        }
        if let Some(&columns) = self.source.edge_columns.get(&edge) {
            self.target.edge_columns.insert(cloned, columns);
        }
        if let Some(arrowheads) = self.source.edge_arrowheads.get(&edge) {
            self.target
                .edge_arrowheads
                .insert(cloned, arrowheads.clone());
        }
        if let Some(metadata) = self.source.edge_route_metadata.get(&edge) {
            self.target
                .edge_route_metadata
                .insert(cloned, metadata.clone());
        }
        if let Some(points) = self.source.edge_routes.get(&edge) {
            let mut route = Vec::new();
            for &point in points {
                work.step()?;
                route.push(point);
            }
            self.target.edge_routes.insert(cloned, route);
        }
        self.target
            .graph_json_metadata
            .copy_edge(cloned, &self.source.graph_json_metadata, edge);
        self.edges.insert(edge, cloned);
        self.target.push_source_edge(record);
        self.target.edge_preflight_slots[cloned].set(self.source.edge_preflight_slots[edge].get());
        Ok(cloned)
    }

    fn copy_abductions(
        &self,
        records: &[SourceEdgeAbduction],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<SourceEdgeAbduction>, CloneError> {
        let mut abductions = Vec::with_capacity(records.len());
        for &record in records {
            work.step()?;
            let source_edge_id = self.source.ordered_graph.edges[record.edge].id;
            let edge = self
                .edges
                .get(&record.edge)
                .or_else(|| self.edge_slots_by_id.get(&source_edge_id))
                .copied()
                .ok_or(CloneError::GroupAbduction(source_edge_id))?;
            let mut resolve =
                |node: Option<usize>| node.map(|node| self.resolve(node, work)).transpose();
            abductions.push(SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge,
                original_from: resolve(record.original_from)?,
                original_to: resolve(record.original_to)?,
                current_from: resolve(record.current_from)?,
                current_to: resolve(record.current_to)?,
            });
        }
        Ok(abductions)
    }

    fn copy_containers(
        &mut self,
        source: GraphEntities,
        target: GraphEntities,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), CloneError> {
        let containers = self.source.tables.containers.get(source.containers);
        if containers.is_empty() {
            return Ok(());
        }
        let order = self
            .source
            .container_rdfs_order(self.view, None, || work.step())?;
        if order.len() + 1 != containers.len() {
            return Err(CloneError::ContainerRows);
        }
        for container in order.into_iter().map(Some).chain(std::iter::once(None)) {
            let cloned = container.map(|node| self.resolve(node, work)).transpose()?;
            let mut children = Vec::new();
            for &child in containers.get(&container).into_iter().flatten() {
                if !self.is_exact(child) {
                    return Err(CloneError::ContainerChild);
                }
                let child = self.resolve(child, work)?;
                self.target.ordered_graph.nodes[child].parent = cloned;
                children.push(child);
            }
            if let Some(node) = cloned {
                self.target.node_state[node].is_container = true;
                self.target.ordered_graph.nodes[node]
                    .children
                    .clone_from(&children);
            } else {
                self.target.ordered_graph.roots.clone_from(&children);
            }
            self.target
                .tables
                .containers
                .get_mut(target.containers)
                .insert(cloned, children);
        }
        Ok(())
    }

    fn copy_trees(
        &mut self,
        source: GraphEntities,
        target: GraphEntities,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), CloneError> {
        let roots = self.source.tables.trees.get(source.trees);
        let mut owned = FastHashSet::default();
        let mut index = FastHashMap::default();
        for sentinel in self.order(roots.keys().copied()) {
            let cloned = sentinel.map(|node| self.resolve(node, work)).transpose()?;
            let mut copied = Vec::new();
            for &tree in &roots[&sentinel] {
                copied.push(self.copy_tree(tree, None, &mut owned, &mut index, work)?);
            }
            if !copied.is_empty() {
                self.target
                    .tables
                    .trees
                    .get_mut(target.trees)
                    .insert(cloned, copied.into());
            }
        }
        self.target.views[0].entities.node_to_tree =
            Some(self.target.tables.node_to_tree.insert(index));
        Ok(())
    }

    fn copy_tree(
        &mut self,
        source: TreeId,
        parent: Option<TreeId>,
        owned: &mut FastHashSet<i64>,
        index: &mut FastHashMap<usize, TreeId>,
        work: &mut WorkGuard<'_>,
    ) -> Result<TreeId, CloneError> {
        work.step()?;
        let record = &self.source.tree_records[source.0];
        let sentinel = record.sentinel_edge.ok_or(CloneError::TreeSentinel)?;
        let id = self.source.ordered_graph.nodes[record.node].id;
        if !owned.insert(id) {
            return Err(CloneError::DuplicateTreeOwner(id));
        }
        let previously_present = self.is_exact(record.node);
        if previously_present && !self.top_level_ids.contains(&id) {
            return Err(CloneError::TreeNodeRepeatsAuxiliary(id));
        }
        let node = self.auxiliary_node(record.node, false, "tree node")?;
        if !previously_present {
            self.detached_trees.push(record.node);
        }
        let sentinel = match self.edges.get(&sentinel) {
            Some(&edge) => edge,
            None => {
                let id = self.source.ordered_graph.edges[sentinel].id;
                if id != 0 && self.edge_slots_by_id.contains_key(&id) {
                    return Err(CloneError::TreeSentinelId(id));
                }
                self.copy_edge(sentinel, work)?
            }
        };
        let tree = TreeId(self.target.tree_records.len());
        self.target.tree_records.push(TreeView {
            node,
            parent,
            children: Default::default(),
            sentinel_edge: Some(sentinel),
            orientation: record.orientation,
        });
        self.target.graph_json_metadata.copy_tree(
            tree.0,
            &self.source.graph_json_metadata,
            source.0,
        );
        index.insert(node, tree);
        let children = record
            .children
            .iter()
            .map(|&child| self.copy_tree(child, Some(tree), owned, index, work))
            .collect::<Result<_, _>>()?;
        self.target.tree_records[tree.0].children = children;
        Ok(tree)
    }
}

#[cfg(test)]
mod tests;
