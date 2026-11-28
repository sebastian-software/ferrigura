// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node,subgraph_access}.go.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use super::source_sequences::StepPaint;
use super::{Direction, LayoutGraph};
use crate::{Point, route_output::Anchor};

mod clone;
pub(crate) use clone::CloneError;
mod preflight;
mod snapshot;
pub(crate) use snapshot::SnapshotError;
mod split;
pub(crate) use split::{NodeGraphOwnershipJournal, SplitError, SplitOptions};

#[cfg(test)]
mod tests;

/// Graph identity is separate from node slots and numeric entity IDs.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ViewId(usize);

pub(crate) struct GraphArena {
    pub(crate) ordered_graph: LayoutGraph,
    pub(crate) node_state: Vec<NodeState>,
    pub(crate) edge_routes: HashMap<usize, Vec<Point>>,
    pub(crate) edge_labels: HashMap<usize, EdgeLabelState>,
    pub(crate) cluster_records: Vec<ClusterView>,
    pub(crate) sequence_records: Vec<SequenceView>,
    pub(crate) tree_records: Vec<TreeView>,
    pub(crate) sequence_edge_facts: HashMap<usize, SequenceEdgeFacts>,
    views: Vec<GraphView>,
    tables: GraphTables,
}

#[derive(Clone, Default)]
pub(crate) struct NodeState {
    pub(crate) graph: Option<ViewId>,
    pub(crate) top_left: Option<Point>,
    pub(crate) loop_offsets: Option<[f64; 4]>,
    pub(crate) separate_loop_corners: bool,
    pub(crate) font_size: Option<i32>,
    pub(crate) nears: HashSet<usize>,
    pub(crate) cluster: Option<ClusterId>,
    pub(crate) sequence: Option<SequenceId>,
    pub(crate) is_cluster_vessel: bool,
    pub(crate) is_container: bool,
    pub(crate) has_hierarchy: bool,
    pub(crate) margin: [f64; 4],
    pub(crate) padding: [f64; 4],
    pub(crate) is_sequence_step: bool,
    pub(crate) invisible: bool,
    pub(crate) step_paint: Option<StepPaint>,
}

#[derive(Default)]
pub(crate) struct GraphView {
    pub(crate) nodes: Vec<usize>,
    pub(crate) edges: Vec<usize>,
    pub(crate) cell_size: f64,
    pub(crate) is_root_hierarchy: bool,
    pub(crate) routing_costs: RoutingCosts,
    pub(crate) edge_length_cache: HashMap<u64, f64>,
    entities: GraphEntities,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EdgeLabelState {
    pub(crate) anchor: Option<Anchor>,
    pub(crate) percentage: f64,
    pub(crate) fixed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RoutingCosts {
    pub(crate) crossing: f64,
    pub(crate) turn: f64,
    pub(crate) non_center_port: f64,
}

/// Go's map identities are shared independently. Replacing one map of a
/// view does not detach any of its other maps or rewrite a previously copied view.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct GraphEntities {
    containers: usize,
    clusters: usize,
    trees: usize,
    node_to_tree: Option<usize>,
    sequences: usize,
    hubs: usize,
    directions: usize,
    common_uncle_siblings: Option<usize>,
}

type ContainerMap = HashMap<Option<usize>, Vec<usize>>;
type SequenceMap = HashMap<usize, SequenceId>;

#[derive(Default)]
struct GraphTables {
    containers: Tables<ContainerMap>,
    clusters: Tables<HashMap<usize, ClusterId>>,
    trees: Tables<HashMap<Option<usize>, Vec<TreeId>>>,
    node_to_tree: Tables<HashMap<usize, TreeId>>,
    sequences: Tables<SequenceMap>,
    hubs: Tables<HashMap<usize, Vec<usize>>>,
    directions: Tables<HashMap<Option<usize>, Direction>>,
    common_uncle_siblings: Tables<HashMap<usize, Vec<usize>>>,
}

struct Tables<T>(Vec<T>);

impl<T> Default for Tables<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Tables<T> {
    fn insert(&mut self, entries: T) -> usize {
        let slot = self.0.len();
        self.0.push(entries);
        slot
    }

    fn get(&self, slot: usize) -> &T {
        &self.0[slot]
    }

    fn get_mut(&mut self, slot: usize) -> &mut T {
        &mut self.0[slot]
    }
}

impl GraphTables {
    fn empty_entities(&mut self) -> GraphEntities {
        GraphEntities {
            containers: self.containers.insert(HashMap::new()),
            clusters: self.clusters.insert(HashMap::new()),
            trees: self.trees.insert(HashMap::new()),
            sequences: self.sequences.insert(HashMap::new()),
            hubs: self.hubs.insert(HashMap::new()),
            directions: self.directions.insert(HashMap::new()),
            // NewGraph leaves these two map references nil.
            node_to_tree: None,
            common_uncle_siblings: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ClusterId(pub(crate) usize);

pub(crate) struct ClusterView {
    pub(crate) vessel: Option<usize>,
    pub(crate) nodes: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SequenceId(pub(crate) usize);

#[derive(Default)]
pub(crate) struct SequenceView {
    pub(crate) vessel: Option<usize>,
    pub(crate) nodes: Vec<usize>,
    pub(crate) container: Option<usize>,
    pub(crate) owner: Option<ViewId>,
    pub(crate) abductions: Vec<SourceEdgeAbduction>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SourceEdgeAbduction {
    pub(crate) edge: usize,
    pub(crate) original_from: Option<usize>,
    pub(crate) original_to: Option<usize>,
    pub(crate) current_from: usize,
    pub(crate) current_to: usize,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SequenceEdgeFacts {
    pub(crate) keep_explicit: bool,
    pub(crate) invisible: bool,
    pub(crate) table_column: bool,
    pub(crate) arrow_captioned: bool,
    pub(crate) styled: bool,
    pub(crate) nonstandard_arrowhead: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TreeId(pub(crate) usize);

pub(crate) struct TreeView {
    pub(crate) node: usize,
    pub(crate) parent: Option<TreeId>,
    pub(crate) children: Vec<TreeId>,
    pub(crate) sentinel_edge: Option<usize>,
    pub(crate) orientation: Option<Direction>,
}

impl GraphArena {
    /// Takes the canonical adapter records without re-indexing authored
    /// nodes or edges. Generated entities can occupy additional arena slots.
    pub(crate) fn from_layout_graph(ordered_graph: LayoutGraph) -> Self {
        let mut arena = Self {
            node_state: ordered_graph
                .nodes
                .iter()
                .map(|node| NodeState {
                    graph: Some(ViewId(0)),
                    is_container: !node.children.is_empty(),
                    ..NodeState::default()
                })
                .collect(),
            ordered_graph,
            edge_routes: HashMap::new(),
            edge_labels: HashMap::new(),
            cluster_records: Vec::new(),
            sequence_records: Vec::new(),
            tree_records: Vec::new(),
            sequence_edge_facts: HashMap::new(),
            views: Vec::new(),
            tables: GraphTables::default(),
        };
        let root = arena.new_view();
        let view = &mut arena.views[root.0];
        view.nodes = (0..arena.ordered_graph.nodes.len()).collect();
        view.edges = (0..arena.ordered_graph.edges.len()).collect();
        let containers = arena.tables.containers.get_mut(view.entities.containers);
        let directions = arena.tables.directions.get_mut(view.entities.directions);
        if !arena.ordered_graph.roots.is_empty() {
            containers.insert(None, arena.ordered_graph.roots.clone());
        }
        if let Some(direction) = arena.ordered_graph.direction {
            directions.insert(None, direction);
        }
        for (slot, node) in arena.ordered_graph.nodes.iter().enumerate() {
            if !node.children.is_empty() {
                containers.insert(Some(slot), node.children.clone());
            }
            if let Some(direction) = node.direction {
                directions.insert(Some(slot), direction);
            }
        }
        arena
    }

    pub(crate) const fn root(&self) -> ViewId {
        ViewId(0)
    }

    pub(crate) fn new_view(&mut self) -> ViewId {
        let id = ViewId(self.views.len());
        self.views.push(GraphView {
            entities: self.tables.empty_entities(),
            ..GraphView::default()
        });
        id
    }

    pub(crate) fn view(&self, id: ViewId) -> &GraphView {
        &self.views[id.0]
    }

    pub(crate) fn view_mut(&mut self, id: ViewId) -> &mut GraphView {
        &mut self.views[id.0]
    }

    pub(crate) fn containers(&self, view: ViewId) -> &ContainerMap {
        self.tables
            .containers
            .get(self.view(view).entities.containers)
    }

    pub(crate) fn containers_mut(&mut self, view: ViewId) -> &mut ContainerMap {
        self.tables
            .containers
            .get_mut(self.views[view.0].entities.containers)
    }

    pub(crate) fn copy_containers_from(&mut self, target: ViewId, source: ViewId) {
        self.views[target.0].entities.containers = self.views[source.0].entities.containers;
    }

    pub(crate) fn reset_active_node_owners(&mut self, view: ViewId) {
        for &node in &self.views[view.0].nodes {
            self.node_state[node].graph = Some(view);
        }
    }

    pub(crate) fn direction(&self, view: ViewId, container: Option<usize>) -> Option<Direction> {
        self.tables
            .directions
            .get(self.view(view).entities.directions)
            .get(&container)
            .copied()
    }

    pub(crate) fn sequences(&self, view: ViewId) -> &SequenceMap {
        self.tables
            .sequences
            .get(self.view(view).entities.sequences)
    }

    pub(crate) fn sequences_mut(&mut self, view: ViewId) -> &mut SequenceMap {
        self.tables
            .sequences
            .get_mut(self.views[view.0].entities.sequences)
    }

    pub(crate) fn replace_sequences(&mut self, view: ViewId, entries: SequenceMap) {
        self.views[view.0].entities.sequences = self.tables.sequences.insert(entries);
    }

    pub(crate) fn directions(&self, view: ViewId) -> &HashMap<Option<usize>, Direction> {
        self.tables
            .directions
            .get(self.view(view).entities.directions)
    }

    pub(crate) fn clusters(&self, view: ViewId) -> &HashMap<usize, ClusterId> {
        self.tables.clusters.get(self.view(view).entities.clusters)
    }

    pub(crate) fn trees(&self, view: ViewId) -> &HashMap<Option<usize>, Vec<TreeId>> {
        self.tables.trees.get(self.view(view).entities.trees)
    }

    pub(crate) fn checkpoint_sequence_topology(&self, view: ViewId) -> SequenceTopology {
        let active = self.view(view);
        let entities = active.entities;
        SequenceTopology {
            graph: self.ordered_graph.clone(),
            node_state: self.node_state.clone(),
            nodes: active.nodes.clone(),
            edges: active.edges.clone(),
            containers: self.containers(view).clone(),
            container_table: entities.containers,
            sequence_table: entities.sequences,
            sequence_tables_len: self.tables.sequences.0.len(),
            sequences_len: self.sequence_records.len(),
        }
    }

    pub(crate) fn restore_sequence_topology(&mut self, view: ViewId, snapshot: SequenceTopology) {
        self.ordered_graph = snapshot.graph;
        self.node_state = snapshot.node_state;
        self.sequence_records.truncate(snapshot.sequences_len);
        self.tables
            .sequences
            .0
            .truncate(snapshot.sequence_tables_len);
        *self.tables.containers.get_mut(snapshot.container_table) = snapshot.containers;
        let active = self.view_mut(view);
        active.nodes = snapshot.nodes;
        active.edges = snapshot.edges;
        active.entities.sequences = snapshot.sequence_table;
    }

    /// Copies the graph-owned table handles and root hierarchy flag. The
    /// target's active node/edge slices and cell size belong to its view.
    pub(crate) fn copy_entities_from(&mut self, target: ViewId, source: ViewId) {
        let source = self.view(source);
        let entities = source.entities;
        let is_root_hierarchy = source.is_root_hierarchy;
        let target = self.view_mut(target);
        target.entities = entities;
        target.is_root_hierarchy = is_root_hierarchy;
    }

    fn empty_view_with_entities(&self, source: ViewId) -> GraphView {
        let source = self.view(source);
        GraphView {
            entities: source.entities,
            is_root_hierarchy: source.is_root_hierarchy,
            ..GraphView::default()
        }
    }
}

/// The sequence stage writes one active view and container table. It replaces
/// the sequence table and appends records, leaving the detached table intact.
pub(crate) struct SequenceTopology {
    graph: LayoutGraph,
    node_state: Vec<NodeState>,
    nodes: Vec<usize>,
    edges: Vec<usize>,
    containers: ContainerMap,
    container_table: usize,
    sequence_table: usize,
    sequence_tables_len: usize,
    sequences_len: usize,
}
