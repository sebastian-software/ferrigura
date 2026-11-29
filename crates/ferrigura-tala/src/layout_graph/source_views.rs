// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node,subgraph_access}.go.

use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering},
};

use serde::Deserialize;

use super::Arrangement;
use super::StepPaint;
use super::{Direction, LayoutEdge, LayoutGraph};
use crate::{Point, layout_graph::Appearance, ovg_seed::D2ShapeKind, route_output::Anchor};

mod abduction;
pub(super) use abduction::Endpoint;
mod clone;
pub(super) mod cluster_discovery;
pub(super) mod cluster_formation;
mod cluster_lifecycle;
pub use cluster_lifecycle::{
    CleanupGroupsScenario, SequenceDefiningEdgesScenario, cleanup_groups_checkpoints,
    sequence_defining_edges_checkpoints, source_reset_clusters_relayout_checkpoints,
};
mod cluster_optimization;
pub use cluster_optimization::proof::{
    ClusterFlipScenario, ClusterFlipStageScenario, cluster_flip_checkpoints,
    cluster_flip_stage_checkpoints,
};
mod container_padding;
mod decorations;
mod dejitter;
mod edge_routes;
mod edge_snapshot;
pub use dejitter::proof::{SourceDejitterScenario, source_dejitter_checkpoints};
mod frame_fit;
mod gap_normalization;
mod graph_json;
pub use gap_normalization::proof::{SourceGapScenario, source_gap_checkpoints};
pub(crate) use gap_normalization::{GapDirection, GapReduction};
pub use graph_json::proof::source_graph_json_checkpoints;
mod record_metadata;
pub(crate) use record_metadata::source_edge_anchor;
pub(in crate::layout_graph) use record_metadata::{
    SourceEdgeStyle, SourceStyleScalar, source_anchor_position,
};
mod shape_fit;
pub(crate) use decorations::{INSIDE_MIDDLE_CENTER, MAX_ICON_SIZE};
mod coordinate_stages;
pub use coordinate_stages::proof::{
    SourceCoordinateStageScenario, source_coordinate_stage_checkpoints,
};
mod combine;
mod compound_routes;
pub use compound_routes::{CompoundRoutesScenario, source_compound_routes_checkpoints};
mod completed_result;
pub use combine::proof::{CombineSubgraphScenario, combine_subgraph_checkpoints};
pub(crate) use completed_result::SourceSeedResult;
pub use completed_result::proof::{
    SourceCompletedResultScenario, source_completed_result_checkpoints,
};
mod common_uncles;
mod compaction;
pub(crate) use compaction::{
    CompactionAxis, CompactionCost, CompactionPolicy, CompactionSchedule, CompactionScoreRequest,
    RegularCompaction, ScoreCompaction,
};
pub use compaction::{TransitionCompactionScenario, transition_compaction_checkpoint};
mod distance_islands;
mod equidistance;
pub(crate) use clone::CloneError;
pub use equidistance::proof::{SourceEquidistanceScenario, source_equidistance_checkpoints};
mod hubs;
pub(crate) mod join_islands;
pub(crate) use hubs::AddHubsError;
mod herds;
pub(crate) use herds::{AssignHerdsError, HerdAssignment, HerdId, HerdOrientation};
mod nears;
mod nested_geometry;
mod node_motion;
mod optimizer_geometry;
mod optimizer_image;
mod optimizer_snapshot;
mod sized_optimizer;
pub(crate) use sized_optimizer::{QuietSearchObservation, SizedPassOptions, SourceSizedOptimizer};
pub use sized_optimizer::{
    SourceSizedMatrixInput, SourceSizedPassInput, source_sized_memo_matrix,
    source_sized_pass_checkpoint,
};
mod sizeless_optimizer;
pub(crate) use optimizer_image::OptimizerGraphImage;
pub use optimizer_snapshot::optimizer_mutation_checkpoints;
pub(crate) use sizeless_optimizer::SourceSizelessOptimizer;
pub use sizeless_optimizer::{SourceSizelessPassInput, source_sizeless_pass_checkpoint};
mod overlap;
pub(crate) use overlap::SourceNodeSpacing;
mod packing;
mod swap_nodes;
pub(crate) use nears::AssignNearsError;
pub use optimizer_geometry::{OptimizerGeometryScenario, optimizer_geometry_checkpoint};
pub use optimizer_geometry::{SourceUnoccupiedCase, source_unoccupied_checkpoints};
pub(crate) use swap_nodes::{SWAP_NEIGHBORHOOD, SwapPositions};
mod placement_nears;
pub(crate) use placement_nears::{DetachNearsError, PlacementNearJournal};
mod inspection;
pub use inspection::proof::{SourceInspectScenario, source_inspect_checkpoints};
mod label_geometry;
mod label_placement;
pub use label_geometry::proof::{SourceLabelHostScenario, source_label_host_checkpoints};
pub use label_placement::proof::{SourcePlaceLabelScenario, source_place_label_checkpoints};
mod positioned_preflight;
pub use positioned_preflight::proof::{
    SourcePositionedPreflightScenario, source_positioned_preflight_checkpoints,
};
mod preflight;
pub use scoring::{SourceScoreSweepInput, source_score_sweep_checkpoint};
mod snapshot;
use snapshot::placement_transaction::TransactionStorage;
pub(crate) use snapshot::placement_transaction::{
    CandidateRejection, PlacementCandidate, PlacementCostRollback, PlacementGeometryContext,
    PlacementOperationError, PlacementTransaction, PlacementTransactionOptions,
};
pub use snapshot::placement_transaction::{
    PlacementTransactionScenario, StableTransactionScenario, placement_transaction_checkpoint,
    stable_transaction_checkpoints,
};
pub(crate) use snapshot::{NodeGraphOwnershipSnapshot, SnapshotError, SourcePositionSnapshot};
mod align;
pub use align::proof::{SourceAlignScenario, source_align_checkpoints};
mod ancestry;
mod balance_symmetry;
mod branch_slots;
mod step_adapter;
pub(crate) use step_adapter::{
    AuthoredStepEdge, AuthoredStepNode, StepOpacity, StepPaintAlpha, StepStrokeWidth, StepTheme,
};
mod centered_branches;
mod tree_caption_tile;
pub use balance_symmetry::{BalanceSymmetryScenario, balance_symmetry_checkpoints};
pub use branch_slots::proof::{SourceBranchSlotsScenario, source_branch_slots_checkpoints};
pub use centered_branches::proof::{CenteredBranchScenario, centered_branch_checkpoints};
mod reachability;
mod root_polish;
pub(crate) mod route_stage;
pub(crate) use root_polish::SourcePolishAuthored;
mod cost_cache;
mod scope_order;
use cost_cache::EdgeLengthCache;
pub(crate) use cost_cache::PlacementCostSnapshot;
mod scoring;
pub(crate) use scoring::{
    SourceEdgeLengthOptions, SourceSymmetryWorkspace, source_table_port_distance,
};
pub use scoring::{
    SourceFlowScenario, SourceSymmetryScenario, source_flow_checkpoints,
    source_symmetry_checkpoints,
};
mod split;
mod topology_slice;
pub(crate) use topology_slice::TopologySlice;
mod table_ports;
mod transpose;
pub(crate) use split::{NodeGraphOwnershipJournal, SplitError, SplitOptions};
pub use transpose::proof::{
    TransposeScenario, transpose_checkpoints, transpose_execution_checkpoints,
};

#[cfg(test)]
mod engine_graph_assertions;
#[cfg(test)]
mod tests;

/// Graph identity is separate from node slots and numeric entity IDs.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ViewId(usize);

pub(crate) struct GraphArena {
    pub(crate) ordered_graph: LayoutGraph,
    pub(crate) node_state: Vec<NodeState>,
    pub(crate) edge_routes: edge_routes::EdgeRoutes,
    pub(crate) edge_labels: HashMap<usize, EdgeLabelState>,
    pub(crate) edge_endpoint_labels: HashMap<usize, EdgeEndpointLabels>,
    pub(crate) cluster_records: Vec<ClusterView>,
    pub(crate) sequence_records: Vec<SequenceView>,
    pub(crate) tree_records: Vec<TreeView>,
    pub(crate) hierarchy_records: Vec<HierarchyView>,
    pub(crate) edge_columns: HashMap<usize, [Option<usize>; 2]>,
    pub(crate) edge_arrowheads: HashMap<usize, [String; 2]>,
    pub(crate) edge_route_metadata: HashMap<usize, EdgeRouteMetadata>,
    pub(crate) herd_records: Vec<HerdAssignment>,
    pub(crate) sequence_edge_facts: HashMap<usize, SequenceEdgeFacts>,
    graph_json_metadata: record_metadata::RecordMetadata,
    preflight_hint_access: AtomicBool,
    edge_preflight_slots: Vec<SlotHint>,
    views: Vec<GraphView>,
    tables: GraphTables,
}

#[derive(Default)]
pub(crate) struct SlotHint(AtomicI32);

impl SlotHint {
    fn get(&self) -> i32 {
        self.0.load(Ordering::Relaxed)
    }

    fn set(&self, slot: i32) {
        self.0.store(slot, Ordering::Relaxed);
    }
}

impl Clone for SlotHint {
    fn clone(&self) -> Self {
        Self(AtomicI32::new(self.get()))
    }
}

#[derive(Clone, Default)]
pub(crate) struct NodeState {
    pub(crate) snapshot_slot: SlotHint,
    pub(crate) preflight_slot: SlotHint,
    pub(crate) graph: Option<ViewId>,
    pub(crate) top_left: Option<Point>,
    pub(crate) position_identity: u64,
    // Shared source point and the local revision at which it was bound.
    pub(crate) shared_top_left: Option<(usize, u64)>,
    pub(crate) loop_offsets: Option<[f64; 4]>,
    // Explicit Go orientation rows may omit diagonals or contain NONE.
    // Prepare's generated offsets always use four sides and derived diagonals.
    pub(crate) raw_loop_offsets: Option<Box<[Option<f64>; 9]>>,
    pub(crate) separate_loop_corners: bool,
    pub(crate) font_size: Option<i32>,
    pub(crate) nears: HashSet<usize>,
    pub(crate) long_distance_neighbors: HashMap<usize, LongDistanceNeighborRequirements>,
    pub(crate) cluster: Option<ClusterId>,
    pub(crate) sequence: Option<SequenceId>,
    pub(crate) hierarchy: Option<HierarchyId>,
    pub(crate) table_columns: usize,
    pub(crate) source_shape: Option<D2ShapeKind>,
    // Go's empty shape uses square geometry with a distinct shape type.
    pub(crate) source_shape_is_unset: bool,
    pub(crate) source_label_position: Option<i8>,
    pub(crate) source_icon_position: Option<i8>,
    pub(crate) herd: Option<HerdId>,
    pub(crate) is_cluster_vessel: bool,
    pub(crate) is_container: bool,
    pub(crate) margin: [f64; 4],
    pub(crate) padding: [f64; 4],
    pub(crate) force_hierarchy: bool,
    pub(crate) is_sequence_step: bool,
    pub(crate) invisible: bool,
    pub(crate) step_paint: Option<StepPaint>,
}

impl NodeState {
    pub(super) fn position_alias(&self) -> Option<usize> {
        self.shared_top_left
            .filter(|&(_, revision)| self.top_left.is_some() && revision == self.position_identity)
            .map(|(handle, _)| handle)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LongDistanceNeighborRequirements {
    pub(crate) edge_count: usize,
    pub(crate) max_width: i64,
    pub(crate) max_height: i64,
}

#[derive(Default)]
pub(crate) struct GraphView {
    pub(crate) nodes: Vec<usize>,
    pub(crate) edges: Vec<usize>,
    pub(crate) cell_size: f64,
    pub(crate) is_root_hierarchy: bool,
    routing_costs: RwLock<RoutingCosts>,
    pub(crate) edge_length_cache: EdgeLengthCache,
    placement_storage: TransactionStorage,
    entities: GraphEntities,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EdgeLabelState {
    pub(crate) anchor: Option<Anchor>,
    pub(crate) percentage: f64,
    pub(crate) fixed: bool,
}

/// Authored endpoint decorations retained across seed clones and route resets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EdgeEndpointLabels {
    pub(crate) size: [Option<[f64; 2]>; 2],
    pub(crate) text_bytes: [usize; 2],
    pub(crate) stroke_width: Option<i32>,
}

/// Raw optional edge style values and endpoint text needed by routing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EdgeRouteMetadata {
    pub(crate) appearance: Appearance,
    pub(crate) endpoint_text: [Option<String>; 2],
    pub(crate) label_has_fill: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RoutingCosts {
    pub(crate) crossing: f64,
    pub(crate) turn: f64,
    pub(crate) non_center_port: f64,
}

impl EdgeEndpointLabels {
    pub(crate) fn from_authored(
        size: [Option<[f64; 2]>; 2],
        stroke_width: Option<i32>,
        text: [Option<&str>; 2],
    ) -> Self {
        Self {
            size,
            text_bytes: text.map(|text| text.map_or(0, str::len)),
            stroke_width,
        }
    }

    pub(crate) fn has_large_caption(self) -> bool {
        self.text_bytes.into_iter().any(|length| length > 3)
    }
}

/// Go's map identities are shared independently. Replacing one map of a
/// view does not detach any of its other maps or rewrite a previously copied view.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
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
type CommonUncleSiblings = HashMap<usize, Arc<TopologySlice<usize>>>;
type TreeMap = HashMap<Option<usize>, TopologySlice<TreeId>>;
type HubMap = HashMap<usize, TopologySlice<usize>>;

#[derive(Default)]
struct GraphTables {
    containers: Tables<ContainerMap>,
    clusters: Tables<HashMap<usize, ClusterId>>,
    trees: Tables<TreeMap>,
    node_to_tree: Tables<HashMap<usize, TreeId>>,
    sequences: Tables<SequenceMap>,
    hubs: Tables<HubMap>,
    directions: Tables<HashMap<Option<usize>, Direction>>,
    common_uncle_siblings: Tables<CommonUncleSiblings>,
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

#[derive(Default)]
pub(crate) struct ClusterView {
    pub(crate) owner: Option<ViewId>,
    pub(crate) vessel: Option<usize>,
    pub(crate) nodes: TopologySlice<usize>,
    pub(crate) abductions: TopologySlice<SourceEdgeAbduction>,
    pub(crate) arrangement: Option<Arrangement>,
    pub(crate) desired_arrangement: Option<Arrangement>,
    pub(crate) container: Option<usize>,
    pub(crate) padding: f64,
    pub(crate) fixed_size: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SequenceId(pub(crate) usize);

#[derive(Default)]
pub(crate) struct SequenceView {
    pub(crate) vessel: Option<usize>,
    pub(crate) nodes: TopologySlice<usize>,
    pub(crate) container: Option<usize>,
    pub(crate) owner: Option<ViewId>,
    pub(crate) abductions: TopologySlice<SourceEdgeAbduction>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct SourceAbductionId(u64);

#[derive(Clone, Copy, Debug)]
pub(crate) struct SourceEdgeAbduction {
    pub(crate) identity: SourceAbductionId,
    pub(crate) edge: usize,
    pub(crate) original_from: Option<usize>,
    pub(crate) original_to: Option<usize>,
    pub(crate) current_from: Option<usize>,
    pub(crate) current_to: Option<usize>,
}

impl SourceEdgeAbduction {
    pub(crate) fn new_identity() -> SourceAbductionId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        assert_ne!(id, 0, "source abduction identity overflow");
        SourceAbductionId(id)
    }
}

// Positioning compares endpoint payloads across graph clones. Snapshot
// inventories separately match records by their allocation identity.
impl PartialEq for SourceEdgeAbduction {
    fn eq(&self, other: &Self) -> bool {
        self.edge == other.edge
            && self.original_from == other.original_from
            && self.original_to == other.original_to
            && self.current_from == other.current_from
            && self.current_to == other.current_to
    }
}

impl Eq for SourceEdgeAbduction {}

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
    pub(crate) children: TopologySlice<TreeId>,
    pub(crate) sentinel_edge: Option<usize>,
    pub(crate) orientation: Option<Direction>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct HierarchyId(pub(crate) usize);

#[derive(Clone, Debug, Default)]
pub(crate) struct HierarchyView {
    pub(crate) levels: HashMap<usize, usize>,
    pub(crate) level_count: usize,
}

impl GraphArena {
    pub(crate) fn source_edge_stroke_width(&self, edge: usize) -> Option<i64> {
        if let Some(authored) = self
            .edge_route_metadata
            .get(&edge)
            .and_then(|metadata| metadata.appearance.stroke_width.as_deref())
        {
            return authored.parse().ok();
        }
        self.edge_endpoint_labels
            .get(&edge)
            .and_then(|captions| captions.stroke_width)
            .map(i64::from)
    }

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
            edge_preflight_slots: (0..ordered_graph.edges.len())
                .map(|_| SlotHint::default())
                .collect(),
            ordered_graph,
            edge_routes: edge_routes::EdgeRoutes::default(),
            edge_labels: HashMap::new(),
            edge_endpoint_labels: HashMap::new(),
            cluster_records: Vec::new(),
            sequence_records: Vec::new(),
            tree_records: Vec::new(),
            hierarchy_records: Vec::new(),
            herd_records: Vec::new(),
            sequence_edge_facts: HashMap::new(),
            edge_columns: HashMap::new(),
            edge_arrowheads: HashMap::new(),
            edge_route_metadata: HashMap::new(),
            graph_json_metadata: record_metadata::RecordMetadata::default(),
            preflight_hint_access: AtomicBool::new(false),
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

    pub(crate) fn push_source_edge(&mut self, edge: LayoutEdge) {
        self.ordered_graph.edges.push(edge);
        self.edge_preflight_slots.push(SlotHint::default());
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

    pub(crate) fn set_node_owners(&mut self, source: ViewId, owner: ViewId) {
        for index in 0..self.view(source).nodes.len() {
            let node = self.view(source).nodes[index];
            self.node_state[node].graph = Some(owner);
            for child in self.all_descendants(owner, Some(node), true) {
                self.node_state[child].graph = Some(owner);
            }
        }
    }

    pub(crate) fn compute_cell_size(&mut self, view: ViewId) {
        let size = super::geometry::cell_size(self.view(view).nodes.iter().map(|&slot| {
            let node = &self.ordered_graph.nodes[slot];
            (node.width, node.height)
        }));
        self.view_mut(view).cell_size = size;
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

    pub(crate) fn hubs(&self, view: ViewId) -> &HubMap {
        self.tables.hubs.get(self.view(view).entities.hubs)
    }

    pub(crate) fn owning_container(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        let active = |vessel: &usize| self.node_state[*vessel].graph.is_some();
        let owner = state
            .cluster
            .and_then(|id| self.cluster_records[id.0].vessel)
            .filter(active)
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| self.sequence_records[id.0].vessel)
                    .filter(active)
            })
            .unwrap_or(node);
        self.ordered_graph.nodes[owner].parent
    }

    pub(crate) fn directions(&self, view: ViewId) -> &HashMap<Option<usize>, Direction> {
        self.tables
            .directions
            .get(self.view(view).entities.directions)
    }

    pub(crate) fn directions_mut(
        &mut self,
        view: ViewId,
    ) -> &mut HashMap<Option<usize>, Direction> {
        self.tables
            .directions
            .get_mut(self.views[view.0].entities.directions)
    }

    pub(crate) fn clusters(&self, view: ViewId) -> &HashMap<usize, ClusterId> {
        self.tables.clusters.get(self.view(view).entities.clusters)
    }

    pub(crate) fn clusters_mut(&mut self, view: ViewId) -> &mut HashMap<usize, ClusterId> {
        self.tables
            .clusters
            .get_mut(self.views[view.0].entities.clusters)
    }

    pub(crate) fn trees(&self, view: ViewId) -> &TreeMap {
        self.tables.trees.get(self.view(view).entities.trees)
    }

    pub(crate) fn trees_mut(&mut self, view: ViewId) -> &mut TreeMap {
        self.tables.trees.get_mut(self.views[view.0].entities.trees)
    }

    pub(crate) fn replace_trees(&mut self, view: ViewId, entries: HashMap<usize, Vec<TreeId>>) {
        let entries = entries
            .into_iter()
            .map(|(node, roots)| (Some(node), roots.into()))
            .collect();
        self.views[view.0].entities.trees = self.tables.trees.insert(entries);
    }

    pub(crate) fn node_to_tree(&self, view: ViewId) -> Option<&HashMap<usize, TreeId>> {
        self.view(view)
            .entities
            .node_to_tree
            .map(|table| self.tables.node_to_tree.get(table))
    }

    pub(crate) fn replace_node_to_tree(&mut self, view: ViewId, entries: HashMap<usize, TreeId>) {
        self.views[view.0].entities.node_to_tree = Some(self.tables.node_to_tree.insert(entries));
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

/// The renderer collapses adjacent spaces and does not preserve these line breaks.
pub(crate) fn plain_caption_spacing(text: &str) -> bool {
    text.trim() == text && !text.contains("  ") && !text.contains(['\r', '\n', '\t'])
}
