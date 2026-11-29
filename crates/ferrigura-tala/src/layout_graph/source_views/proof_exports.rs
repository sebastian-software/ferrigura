// SPDX-License-Identifier: MPL-2.0

//! Public checkpoints used by the oracle harness. Stage coordinators use the
//! graph records and each algorithm's own entry points directly.

#[cfg(any(test, feature = "oracle-probes"))]
pub use super::align::proof::{SourceAlignScenario, source_align_checkpoints};
pub use super::balance_symmetry::{BalanceSymmetryScenario, balance_symmetry_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::branch_slots::proof::{SourceBranchSlotsScenario, source_branch_slots_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::centered_branches::proof::{CenteredBranchScenario, centered_branch_checkpoints};
pub use super::cluster_lifecycle::{
    CleanupGroupsScenario, SequenceDefiningEdgesScenario, cleanup_groups_checkpoints,
    sequence_defining_edges_checkpoints, source_reset_clusters_relayout_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::cluster_optimization::proof::{
    ClusterFlipScenario, ClusterFlipStageScenario, cluster_flip_checkpoints,
    cluster_flip_stage_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::combine::proof::{CombineSubgraphScenario, combine_subgraph_checkpoints};
pub use super::compaction::{TransitionCompactionScenario, transition_compaction_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::completed_result::proof::{
    SourceCompletedResultScenario, source_completed_result_checkpoints,
};
pub use super::compound_routes::{CompoundRoutesScenario, source_compound_routes_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::coordinate_stages::proof::{
    SourceCoordinateStageScenario, source_coordinate_stage_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::dejitter::proof::{SourceDejitterScenario, source_dejitter_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::equidistance::proof::{SourceEquidistanceScenario, source_equidistance_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::gap_normalization::proof::{SourceGapScenario, source_gap_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::graph_json::proof::source_graph_json_checkpoints;
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::inspection::proof::{SourceInspectScenario, source_inspect_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::label_geometry::proof::{SourceLabelHostScenario, source_label_host_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::label_placement::proof::{SourcePlaceLabelScenario, source_place_label_checkpoints};
pub use super::optimizer_geometry::{OptimizerGeometryScenario, optimizer_geometry_checkpoint};
pub use super::optimizer_geometry::{SourceUnoccupiedCase, source_unoccupied_checkpoints};
pub use super::optimizer_snapshot::optimizer_mutation_checkpoints;
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::positioned_preflight::proof::{
    SourcePositionedPreflightScenario, source_positioned_preflight_checkpoints,
};
pub use super::scoring::{
    SourceFlowScenario, SourceSymmetryScenario, source_flow_checkpoints,
    source_symmetry_checkpoints,
};
pub use super::scoring::{SourceScoreSweepInput, source_score_sweep_checkpoint};
pub use super::sized_optimizer::{
    SourceSizedMatrixInput, SourceSizedPassInput, source_sized_memo_matrix,
    source_sized_pass_checkpoint,
};
pub use super::sizeless_optimizer::{SourceSizelessPassInput, source_sizeless_pass_checkpoint};
pub use super::snapshot::placement_transaction::{
    PlacementTransactionScenario, StableTransactionScenario, placement_transaction_checkpoint,
    stable_transaction_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use super::transpose::proof::{
    TransposeScenario, transpose_checkpoints, transpose_execution_checkpoints,
};
