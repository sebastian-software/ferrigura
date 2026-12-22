// SPDX-License-Identifier: MPL-2.0

//! The source-ordered TALA engine and its parity checkpoints.

use serde::Serialize;

use crate::go_rand::GoRand;

use crate::layout_graph::bounds::bounding_box_values;
use crate::layout_graph::source_views::route_stage::{
    graph::{RouteStageState, RoutingSnapshot},
    route_component::RoutedComponent,
};
use crate::layout_graph::{
    Arrangement, LayoutGraph,
    source_clusters::stage::add_clusters,
    source_hierarchy::{Discovery, preprocess_hierarchies},
    source_sequences::add_sequences,
    source_trees::preprocess_trees,
    source_views::{
        CloneError, GraphArena, ViewId, compaction::CompactionAxis,
        gap_normalization::GapDirection, gap_normalization::GapReduction, hubs::AddHubsError,
    },
};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::node_shape::D2ShapeKind;
use crate::{Error, Graph, Point};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    CleanupGroupsScenario, SequenceDefiningEdgesScenario, cleanup_groups_checkpoints,
    sequence_defining_edges_checkpoints, source_reset_clusters_relayout_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceCompletedResultScenario, source_completed_result_checkpoints,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceAlignScenario, SourceEquidistanceScenario, source_align_checkpoints,
    source_equidistance_checkpoints,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceCoordinateStageScenario, source_coordinate_stage_checkpoints,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    BalanceSymmetryScenario, balance_symmetry_checkpoints,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    CombineSubgraphScenario, OptimizerGeometryScenario, PlacementTransactionScenario,
    StableTransactionScenario, TransitionCompactionScenario, combine_subgraph_checkpoints,
    optimizer_geometry_checkpoint, placement_transaction_checkpoint, source_unoccupied_checkpoints,
    stable_transaction_checkpoints, transition_compaction_checkpoint,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    ClusterFlipScenario, ClusterFlipStageScenario, TransposeScenario, cluster_flip_checkpoints,
    cluster_flip_stage_checkpoints, transpose_checkpoints, transpose_execution_checkpoints,
};

#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceDejitterScenario, source_dejitter_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceGapScenario, source_gap_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::route_stage::route_flavors::proof::{
    SourceRouteFlavorScenario, source_route_flavor_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::route_stage::{
    SourceGraphRoutingScenario, SourceOvgPortsScenario, SourceRouteCaptionScenario,
    SourceRouteStageScenario, SourceRoutingHierarchyScenario, SourceSlingshotScenario,
    SourceTunnelScenario, source_balance_checkpoints, source_cluster_branching_checkpoints,
    source_crosshatch_checkpoints, source_graph_routing_checkpoints, source_ovg_ports_checkpoints,
    source_reorder_duplicates_checkpoints, source_route_caption_checkpoints,
    source_routing_hierarchy_checkpoints, source_simplify_checkpoints,
    source_slingshot_checkpoints, source_straight_fallback_checkpoints, source_swap_checkpoints,
    source_trace_border_checkpoints, source_tunnel_checkpoints,
};

pub use crate::layout_graph::{AuthoredObjectState, AuthoredRouteDestination, AuthoredRouteState};
mod authored_edges;
pub use authored_edges::positioned::AuthoredPositionedGraph;
#[cfg(any(test, feature = "oracle-probes"))]
pub use authored_edges::positioned::{
    AuthoredLayoutScenario, SourceBoardScenario, source_authored_layout_checkpoints,
    source_board_checkpoints,
};
pub use authored_edges::positioned::{
    AuthoredPositionedScenario, SourceAuthoredFontScenario, SourceAuthoredPaintScenario,
    source_authored_font_checkpoints, source_authored_paint_checkpoints,
    source_authored_positioned_checkpoints,
};
pub use authored_edges::{SourceAuthoredEdgeScenario, source_authored_edge_checkpoints};
mod authored_objects;
pub use authored_objects::{SourceObjectAdapterScenario, source_object_adapter_checkpoints};
pub mod child_order;
pub(crate) mod container_direct;
#[cfg(any(test, feature = "oracle-probes"))]
pub use container_direct::quarter_turn::{QuarterTurnScenario, quarter_turn_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
pub use container_direct::{ContainerDirectScenario, container_direct_checkpoint};
mod compact_hierarchy;
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    SourceInspectScenario, SourceLabelHostScenario, SourcePlaceLabelScenario,
    SourcePositionedPreflightScenario, source_inspect_checkpoints, source_label_host_checkpoints,
    source_place_label_checkpoints, source_positioned_preflight_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use compact_hierarchy::{CompactRankScenario, source_compact_rank_checkpoints};
mod handoffs;
#[cfg(any(test, feature = "oracle-probes"))]
pub use handoffs::{SourceHandoffScenario, source_handoff_checkpoint};
mod loop_clearance;
#[cfg(any(test, feature = "oracle-probes"))]
pub use loop_clearance::{LoopClearanceScenario, loop_clearance_checkpoint};
mod ordinary_seed;
#[cfg(any(test, feature = "oracle-probes"))]
pub use crate::layout_graph::source_views::proof_exports::{
    CompoundRoutesScenario, source_compound_routes_checkpoints,
};
pub(crate) use ordinary_seed::{layout_measured, layout_measured_pinned};
mod compound_candidate;
mod compound_selection;
#[cfg(any(test, feature = "oracle-probes"))]
pub use compound_candidate::{
    CompoundAdmissionScenario, RoutedCompoundScenario, SourceCompoundCandidateScenario,
    source_compound_admission_checkpoints, source_compound_candidate_checkpoint,
    source_routed_compound_checkpoints,
};
mod pipeline;
pub(super) mod placement_axes;
#[cfg(any(test, feature = "oracle-probes"))]
pub use placement_axes::proof::{SourcePlacementAxesScenario, source_placement_axes_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
mod pipeline_graph_proof;
mod placement_controller;
mod placement_validation;
#[cfg(any(test, feature = "oracle-probes"))]
pub use ordinary_seed::source_fixed_layout_checkpoint;
pub use ordinary_seed::{
    OrdinarySeedScenario, compact_seed_checkpoint, ordinary_seed_checkpoint,
    source_seed_trials_checkpoint,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub use pipeline_graph_proof::{SourcePipelineGraph, run_source_pipeline_graph};
#[cfg(test)]
pub(crate) use placement_controller::quiet_proof::score_table_cache_placement_receipt;
#[doc(hidden)]
#[cfg(any(test, feature = "oracle-probes"))]
pub use placement_controller::quiet_proof::{QuietPlacementInput, source_quiet_placement};
pub(crate) mod placement_hierarchy;
mod swap;
pub use placement_hierarchy::{
    placement_child_views_checkpoints, placement_child_views_with_fixed_checkpoints,
};
pub(crate) mod placement_scope;
mod preprocess;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use preprocess::apply_to_view as source_preprocess_view;
pub use preprocess::{DecorationScenario, LoopScenario};
mod prescale;
pub(crate) mod projection;
pub use crate::layout_graph::{
    SourceEdgeCaption, SourceEdgeGeometry, SourceNodeCaption, SourceNodeGeometry,
};
pub use projection::SourceLayout;
#[cfg(any(test, feature = "oracle-probes"))]
pub use projection::{SourceProjectionScenario, source_projection_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
mod first_routing_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use first_routing_proof::{FirstRoutingScenario, first_routing_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
mod startup_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use startup_proof::{
    ContainerPaddingScenario, FitGraphScenario, InitialScopeScenario, StartupScenario,
    common_uncle_scope_checkpoints, container_padding_checkpoints, fit_graph_checkpoints,
    initial_scope_checkpoints, orthogonal_checkpoints_from_measurements, startup_checkpoint,
};
#[cfg(test)]
mod incoming_graph_tests;
mod route_reset;
#[cfg(test)]
mod routing_snapshot_tests;
mod tree_captions;
#[cfg(any(test, feature = "oracle-probes"))]
pub use tree_captions::{SourceTreeCaptionScenario, source_tree_caption_checkpoint};
mod step_grouping;
pub use step_grouping::{SourceStepGroupingScenario, source_step_grouping_checkpoint};

/// Observes the measured graph immediately after the first Go pipeline stage.
///
/// # Errors
/// Returns the same errors as measured graph translation.
pub fn prescale_checkpoint(input: &Graph) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(input)?;
    let mut measured = SourceStartup::new(GraphArena::from_layout_graph(translated), 0);
    measured.run_through(pipeline::Stage::Prescale)?;
    Ok(measured.arena.ordered_graph)
}

/// Names the pinned pipeline stages in execution order, including repeated stages.
pub fn stage_order() -> impl Serialize {
    pipeline::stage_plan(None)
}

/// Freshly translated Mermaid measurements contain no clusters, positions, or routes.
struct SourceStartup {
    arena: GraphArena,
    seed: i64,
    random: GoRand,
    hierarchy_random: GoRand,
    hierarchy: Discovery,
    orientation: Option<container_direct::OrientationTrial>,
    align_axes_needed: bool,
    routing_stage: RouteStageState<RoutingSnapshot>,
    store_routing_snapshots: bool,
    force_reroute: bool,
    #[cfg(any(test, feature = "oracle-probes"))]
    routing_selections: Option<Vec<first_routing_proof::RoutingSelection>>,
}

impl SourceStartup {
    fn new(arena: GraphArena, seed: i64) -> Self {
        Self {
            arena,
            seed,
            random: GoRand::new(seed),
            hierarchy_random: GoRand::new(seed),
            hierarchy: Discovery::default(),
            orientation: None,
            align_axes_needed: true,
            routing_stage: RouteStageState::default(),
            store_routing_snapshots: false,
            force_reroute: false,
            #[cfg(any(test, feature = "oracle-probes"))]
            routing_selections: None,
        }
    }

    fn run_through(&mut self, final_stage: pipeline::Stage) -> Result<(), Error> {
        let stages = stages_through(final_stage)?;
        let mut transactions = transaction_work(Cancellation::None)?;
        pipeline::run_stages(self, Some(stages), &mut transactions, None).map_err(stage_error)
    }

    fn run_seed(
        input: &GraphArena,
        seed: i64,
        stages: Option<&[pipeline::Stage]>,
        cancellation: Cancellation<'_>,
        observe_routing: bool,
    ) -> Result<Self, Error> {
        Self::run_seed_with_setup(input, seed, stages, cancellation, observe_routing, |_| {
            Ok(())
        })
    }

    fn run_seed_with_axes(
        input: &GraphArena,
        seed: i64,
        stages: Option<&[pipeline::Stage]>,
        cancellation: Cancellation<'_>,
        observe_routing: bool,
        axes: Option<&placement_axes::PlacementAxesTrial>,
    ) -> Result<Self, Error> {
        let mut initial_orientation = axes.map(|axes| axes.orientation);
        Self::run_seed_with_setup(
            input,
            seed,
            stages,
            cancellation,
            observe_routing,
            |workspace| {
                if let Some(axes) = axes {
                    placement_axes::reserve_port_lengths(&mut workspace.arena, &axes.port_lengths);
                }
                if let Some(orientation) = initial_orientation.take() {
                    workspace.orientation = Some(orientation);
                }
                Ok(())
            },
        )
    }

    fn run_seed_with_setup(
        input: &GraphArena,
        seed: i64,
        stages: Option<&[pipeline::Stage]>,
        cancellation: Cancellation<'_>,
        observe_routing: bool,
        mut setup: impl FnMut(&mut Self) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let mut transactions = transaction_work(cancellation)?;
        #[cfg(not(any(test, feature = "oracle-probes")))]
        let _ = observe_routing;
        let mut skip_directed_split_joins = false;
        let mut orientation = Some(container_direct::OrientationTrial::default());
        let workspace = loop {
            let arena = input
                .clone_source_view(input.root(), Some(cancellation))
                .map_err(CloneError::into_layout_error)?;
            let mut workspace = Self::new(arena, seed);
            if workspace
                .arena
                .view(workspace.arena.root())
                .nodes
                .is_empty()
            {
                break workspace;
            }
            workspace.hierarchy.skip_directed_split_joins = skip_directed_split_joins;
            workspace.orientation = orientation;
            #[cfg(any(test, feature = "oracle-probes"))]
            {
                workspace.routing_selections = observe_routing.then(Vec::new);
            }
            setup(&mut workspace)?;
            match pipeline::run_stages(&mut workspace, stages, &mut transactions, None) {
                Ok(()) => break workspace,
                Err(pipeline::Failure::Dimensions {
                    retry_split_join: true,
                    ..
                }) if !skip_directed_split_joins
                    && !workspace.hierarchy.placement.compact_spacing =>
                {
                    skip_directed_split_joins = true;
                    orientation = workspace.orientation;
                }
                Err(failure) => return Err(stage_error(failure)),
            }
        };
        transactions
            .finish()
            .map_err(WorkError::into_layout_error)?;
        Ok(workspace)
    }
}

fn stages_through(last: pipeline::Stage) -> Result<&'static [pipeline::Stage], Error> {
    let stages = pipeline::stage_plan(None);
    let last = stages
        .iter()
        .position(|&stage| stage == last)
        .ok_or(Error::InvalidGraph)?;
    Ok(&stages[..=last])
}

fn transaction_work(cancellation: Cancellation<'_>) -> Result<WorkGuard<'_>, Error> {
    WorkGuard::new(
        cancellation,
        "AutolayoutTransactions",
        pipeline::MAX_TRANSACTION_WORK,
    )
    .map_err(WorkError::into_layout_error)
}

fn stage_error(failure: pipeline::Failure<Error>) -> Error {
    match failure {
        pipeline::Failure::Transaction(error) | pipeline::Failure::Cancelled { error, .. } => {
            error.into_layout_error()
        }
        pipeline::Failure::Stage(error) => error,
        pipeline::Failure::Dimensions { .. } => Error::WorkLimit,
    }
}

impl pipeline::Workspace for SourceStartup {
    type Error = Error;

    fn reset_clusters(&mut self) {
        let root = self.arena.root();
        self.arena.reset_clusters(root);
    }

    fn reset_full_layout_route_state(&mut self) {
        let root = self.arena.root();
        route_reset::reset(&mut self.arena, root);
        self.routing_stage.reset();
        self.force_reroute = false;
        #[cfg(any(test, feature = "oracle-probes"))]
        if let Some(rows) = &mut self.routing_selections {
            rows.clear();
        }
    }

    fn run_stage(
        &mut self,
        stage: pipeline::Stage,
        transactions: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let root = self.arena.root();
        let cancellation = transactions.cancellation();
        match stage {
            pipeline::Stage::Prescale => apply_prescale(&mut self.arena, root),
            pipeline::Stage::PreprocessSequences => {
                add_sequences(&mut self.arena, root, &mut self.random, cancellation)?;
            }
            pipeline::Stage::Preprocess => preprocess::apply_to_view(&mut self.arena, root)?,
            pipeline::Stage::PreprocessTrees => {
                preprocess_trees(&mut self.arena, root, cancellation)?;
            }
            pipeline::Stage::PreprocessHierarchies => preprocess_hierarchies(
                &mut self.arena,
                root,
                &mut self.hierarchy,
                &mut self.hierarchy_random,
                cancellation,
                transactions,
            )?,
            pipeline::Stage::PreprocessClusters => add_clusters(
                &mut self.arena,
                root,
                self.seed,
                &mut self.random,
                cancellation,
                transactions,
            )?,
            pipeline::Stage::PreprocessHubs => self
                .arena
                .add_hubs(root, cancellation)
                .map_err(AddHubsError::into_layout_error)?,
            pipeline::Stage::NodePlacement => placement_controller::place(
                &mut self.arena,
                root,
                self.seed,
                self.orientation.as_mut(),
                cancellation,
                transactions,
            )?,
            pipeline::Stage::SwapStuff => {
                self.arena.source_swap_stuff(
                    root,
                    self.orientation.as_mut(),
                    cancellation,
                    transactions,
                )?;
            }
            pipeline::Stage::Transpose => {
                self.arena.transpose_all(root, cancellation, transactions)?;
            }
            pipeline::Stage::AlignAxes => {
                if std::mem::take(&mut self.align_axes_needed) {
                    self.arena.source_align(root, cancellation, transactions)?;
                }
            }
            pipeline::Stage::GapNormalization => {
                self.align_axes_needed = self.arena.normalize_source_gaps_in_request(
                    root,
                    cancellation,
                    transactions,
                )?;
            }
            pipeline::Stage::OptimizeClusters => {
                self.arena.compute_cell_size(root);
                self.align_axes_needed = self.arena.source_optimize_clusters(
                    root,
                    cancellation,
                    transactions,
                    |arena, node, arrangement, cancellation, work| {
                        let axis = if arrangement == Some(Arrangement::Column) {
                            CompactionAxis::Horizontal
                        } else {
                            CompactionAxis::Vertical
                        };
                        arena
                            .reduce_source_gap(
                                node,
                                GapReduction {
                                    axis,
                                    direction: GapDirection::Forward,
                                    recover_symmetry: true,
                                },
                                cancellation,
                                work,
                            )
                            .map(|_| ())
                    },
                )?;
            }
            pipeline::Stage::BalanceSymmetry => {
                self.arena
                    .balance_source_symmetry(root, cancellation, transactions)?
            }
            pipeline::Stage::Equidistance => {
                self.arena.compute_cell_size(root);
                self.align_axes_needed =
                    self.arena
                        .source_equidistance(root, cancellation, transactions)?;
            }
            pipeline::Stage::BinPack => {
                self.arena.source_bin_pack(root, cancellation)?;
            }
            pipeline::Stage::CleanupStuff => self.arena.cleanup_source_groups(root)?,
            pipeline::Stage::Rescale => self.arena.source_rescale(root),
            pipeline::Stage::EdgeRouting => {
                use crate::layout_graph::source_views::route_stage::graph::SourceGraphRoute;

                let store_snapshots = self.store_routing_snapshots;
                #[cfg(any(test, feature = "oracle-probes"))]
                let observe_selection = self.routing_selections.is_some();
                #[cfg(not(any(test, feature = "oracle-probes")))]
                let observe_selection = false;
                #[cfg(any(test, feature = "oracle-probes"))]
                let mut selected_components = Vec::new();
                let capture = (store_snapshots || observe_selection).then_some(
                    |arena: &GraphArena, component, result: RoutedComponent| {
                        #[cfg(not(any(test, feature = "oracle-probes")))]
                        let _ = component;
                        #[cfg(any(test, feature = "oracle-probes"))]
                        if observe_selection {
                            selected_components.push(
                                first_routing_proof::RoutingSelection::capture(
                                    arena,
                                    component,
                                    result.selection,
                                ),
                            );
                        }
                        store_snapshots
                            .then(|| {
                                RoutingSnapshot::capture(
                                    arena,
                                    root,
                                    &result.visibility,
                                    cancellation,
                                )
                            })
                            .transpose()
                    },
                );
                let options = SourceGraphRoute {
                    previously_completed: self.routing_stage.completed(),
                    force_reroute: self.force_reroute,
                };
                self.routing_stage.run(capture, |observers| {
                    self.arena
                        .route_source_graph_components(root, options, cancellation, observers)
                })?;
                #[cfg(any(test, feature = "oracle-probes"))]
                if let Some(history) = &mut self.routing_selections {
                    history.extend(selected_components);
                }
            }
            pipeline::Stage::Crosshatch => {
                self.arena.crosshatch_source_routes(root, cancellation)?;
            }
            pipeline::Stage::Dejitter => {
                self.force_reroute = self.arena.dejitter_source_routes_with_guard(
                    root,
                    cancellation,
                    transactions,
                )?;
            }
            pipeline::Stage::SimplifyEdgeRoutes => {
                self.arena.simplify_source_routes(root, cancellation)?;
            }
            pipeline::Stage::SwapEdgePorts => {
                self.arena.swap_source_edge_ports(root, cancellation)?;
            }
            pipeline::Stage::StraightEdgesFallback => {
                self.arena
                    .straight_source_edges_fallback(root, cancellation)?;
            }
            pipeline::Stage::BalanceEdgeSegments => {
                self.arena
                    .balance_source_edge_segments(root, cancellation)?;
            }
            pipeline::Stage::FixClusterEdgeBranching => {
                self.arena
                    .fix_source_cluster_edge_branching(root, cancellation)?;
            }
            pipeline::Stage::TraceEdgesToShapeBorder => {
                self.arena
                    .trace_source_edges_to_shape_border(root, cancellation)?;
            }
            pipeline::Stage::ReorderDuplicates => {
                self.arena.reorder_source_duplicates(root, cancellation)?;
            }
            pipeline::Stage::PlaceLabels => {
                self.arena.source_place_labels(root, cancellation)?;
            }
            pipeline::Stage::NudgeEdgeChannels => {
                self.arena.source_nudge_edge_channels(root, cancellation)?;
            }
            pipeline::Stage::ShortcutEdgeRoutes => {
                self.arena.shortcut_source_edge_routes(root, cancellation)?;
            }
            pipeline::Stage::Normalize => self.arena.source_normalize(root)?,
        }
        Ok(())
    }

    fn bounding_box(&self) -> Option<[Point; 2]> {
        let view = self.arena.root();
        let nodes = &self.arena.view(view).nodes;
        if nodes.is_empty()
            || nodes
                .iter()
                .any(|&node| self.arena.node_state[node].top_left.is_none())
        {
            return None;
        }
        bounding_box_values(nodes, |slot| self.arena.bounds_node(slot))
            .ok()
            .map(|(top_left, bottom_right)| [top_left, bottom_right])
    }

    fn used_directed_split_join(&self) -> bool {
        self.hierarchy.used_directed_split_join
    }
}

fn apply_prescale(arena: &mut GraphArena, view: ViewId) {
    for index in 0..arena.view(view).nodes.len() {
        let slot = arena.view(view).nodes[index];
        let shape = arena.source_shape_kind(slot);
        let node = &mut arena.ordered_graph.nodes[slot];
        let body = prescale::Node {
            width: &mut node.width,
            height: &mut node.height,
            aspect_ratio_one: shape.aspect_ratio_one(),
            table_or_class: matches!(shape, D2ShapeKind::Table | D2ShapeKind::Class),
            has_fixed_geometry: node.fixed_top_left.is_some()
                || node.desired_width.is_some()
                || node.desired_height.is_some(),
            font_size: &mut arena.node_state[slot].font_size,
            label: node.label.as_mut(),
        };
        let adjacent = node.incident_edges.iter().map(|&edge_slot| {
            let edge = &arena.ordered_graph.edges[edge_slot];
            if edge.from == slot {
                edge.to
            } else {
                edge.from
            }
        });
        body.apply(slot, adjacent);
    }
}

/// Runs caption initialization and node-spacing updates from the Go Prepare stage.
/// # Errors
/// Rejects unrecognized source shape kinds.
pub fn prepare_decorations_checkpoints(
    inputs: Vec<DecorationScenario>,
) -> Result<Vec<impl Serialize>, Error> {
    inputs.into_iter().map(DecorationScenario::run).collect()
}

/// Observes the loop geometry reserved by the Go Prepare stage.
/// # Errors
/// Rejects input that cannot be translated or has an incomplete position table.
pub fn prepare_loop_checkpoints(inputs: Vec<LoopScenario>) -> Result<Vec<impl Serialize>, Error> {
    inputs.into_iter().map(LoopScenario::run).collect()
}
