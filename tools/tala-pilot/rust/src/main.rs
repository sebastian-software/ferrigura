use std::collections::HashMap;
use std::error::Error;
use std::io;

use ferrigura_tala::normalize::Geometry;
use ferrigura_tala::quality::{Evaluation, PositionedGraph, evaluate};
use ferrigura_tala::seed_selection::{Scored, SeedPlan};
use ferrigura_tala::sizeless::PlacementOrder;
use ferrigura_tala::{Graph, Layout};
use serde::{Deserialize, Serialize};

mod raw_routes;
mod source_sequences;

#[derive(Deserialize)]
struct PositionedEdges {
    nodes: Vec<ferrigura_tala::NodeGeometry>,
    edges: Vec<[usize; 2]>,
    #[serde(default)]
    nearby: usize,
}

#[derive(Deserialize)]
struct RoutedCapture {
    graph: Graph,
    layout: Layout,
}

#[derive(Deserialize)]
struct FinishedRoutes {
    nodes: Vec<ferrigura_tala::NodeGeometry>,
    edges: Vec<ferrigura_tala::route_output::RoutedEdge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlacementCapture {
    graph: Graph,
    seed: i64,
    #[serde(default)]
    obstacle_order: Vec<usize>,
    #[serde(default)]
    entity_order: Vec<usize>,
    #[serde(default)]
    bodies: Option<Vec<ferrigura_tala::NodeGeometry>>,
}

impl PlacementCapture {
    fn order(&self) -> PlacementOrder<'_> {
        PlacementOrder {
            obstacles: &self.obstacle_order,
            entities: &self.entity_order,
        }
    }
}

#[derive(Deserialize)]
struct Candidate {
    seed: i64,
    graph: PositionedGraph,
}

#[derive(Serialize)]
struct CandidateScores {
    evaluations: Vec<Evaluation>,
    selected_seed: i64,
}

fn score_candidates(candidates: &[Candidate]) -> Result<CandidateScores, Box<dyn Error>> {
    let evaluations = candidates
        .iter()
        .map(|candidate| evaluate(&candidate.graph, Some(&|| false)))
        .collect::<Result<Vec<_>, _>>()?;
    let seeds: Vec<_> = candidates.iter().map(|candidate| candidate.seed).collect();
    let plan = SeedPlan::new(None, Some(&seeds), 0)?;
    if plan.seeds().len() != candidates.len() {
        return Err("candidate scores require one completed graph per distinct seed".into());
    }
    let winner = plan.coordinate(
        || false,
        |index, _| {
            Ok::<_, std::convert::Infallible>(Scored {
                score: evaluations[index].score,
                candidate: &candidates[index],
            })
        },
    )?;
    Ok(CandidateScores {
        evaluations,
        selected_seed: winner.result.candidate.seed,
    })
}

#[derive(Deserialize)]
struct PackingCapture {
    graph: Graph,
    components: Vec<Vec<ferrigura_tala::NodeGeometry>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoutedPlacementCapture {
    graph: Graph,
    layout: Layout,
    obstacle_order: Vec<usize>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let input = io::stdin().lock();
    let output = io::stdout().lock();
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("--translate" | "--prescale") => {
            let input_graph = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::layout_graph::pilot::checkpoint(
                &input_graph,
                command.as_deref() == Some("--prescale"),
            )?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--source-prepare-loops") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::prepare_loop_checkpoints(inputs)?,
            )?;
        }
        Some("--source-common-uncle-scopes") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::common_uncle_scope_checkpoints(&graph)?,
            )?;
        }
        Some("--source-placement-child-views") => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Input {
                graph: ferrigura_tala::Graph,
                cancel_on_scope: Option<String>,
                #[serde(default)]
                fixed: std::collections::HashMap<String, ferrigura_tala::Point>,
            }
            let input: Input = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::placement_child_views_with_fixed_checkpoints(
                    &input.graph,
                    input.cancel_on_scope.as_deref(),
                    &input.fixed,
                )?,
            )?;
        }
        Some("--source-stable-transactions") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::stable_transaction_checkpoints(inputs)?,
            )?;
        }
        Some("--source-ovg-ports") => {
            let cases: Vec<ferrigura_tala::source_engine::SourceOvgPortsScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_ovg_ports_checkpoints(cases)?,
            )?;
        }
        Some("--source-routing-hierarchies") => {
            let cases: Vec<ferrigura_tala::source_engine::SourceRoutingHierarchyScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_routing_hierarchy_checkpoints(cases)?,
            )?;
        }
        Some("--source-route-flavors") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_route_flavor_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-graph-routing") => {
            let scenarios: Vec<ferrigura_tala::source_engine::SourceGraphRoutingScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_graph_routing_checkpoints(scenarios)?,
            )?;
        }
        Some("--source-inspect") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_inspect_checkpoints(inputs)?,
            )?;
        }
        Some("--source-place-labels") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_place_label_checkpoints(inputs)?,
            )?;
        }
        Some("--source-label-host") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_label_host_checkpoints(inputs)?,
            )?;
        }
        Some("--source-positioned-preflight") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_positioned_preflight_checkpoints(inputs)?,
            )?;
        }
        Some("--source-projection") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_projection_checkpoints(inputs)?,
            )?;
        }
        Some("--source-coordinate-stage") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_coordinate_stage_checkpoints(inputs)?,
            )?;
        }
        Some("--source-equidistance") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_equidistance_checkpoints(inputs)?,
            )?;
        }
        Some("--source-placement-axes") => {
            let inputs = serde_json::from_reader(input)?;
            let observed =
                ferrigura_tala::source_engine::source_placement_axes_checkpoints(inputs)?;
            serde_json::to_writer(output, &observed)?;
        }
        Some("--source-branch-slots") => {
            let requests = serde_json::from_reader(input)?;
            let observed = ferrigura_tala::source_branch_slots_checkpoints(requests)?;
            serde_json::to_writer(output, &observed)?;
        }
        Some("--source-centered-branches") => {
            let requests = serde_json::from_reader(input)?;
            let observed = ferrigura_tala::centered_branch_checkpoints(requests)?;
            serde_json::to_writer(output, &observed)?;
        }
        Some("--source-graph-json") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_graph_json_checkpoints(inputs),
            )?;
        }
        Some("--source-align-axes") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_align_checkpoints(inputs)?,
            )?;
        }
        Some("--source-transpose-execution") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::transpose_execution_checkpoints(inputs)?,
            )?;
        }
        Some("--source-transpose-plan") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::transpose_checkpoints(inputs)?,
            )?;
        }
        Some("--source-cluster-flip-stage") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::cluster_flip_stage_checkpoints(inputs)?,
            )?;
        }
        Some("--source-cluster-flip") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::cluster_flip_checkpoints(inputs)?,
            )?;
        }
        Some("--source-balance-symmetry") => {
            let scenarios: Vec<ferrigura_tala::source_engine::BalanceSymmetryScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::balance_symmetry_checkpoints(scenarios)?,
            )?;
        }
        Some("--source-reset-clusters-relayout") => {
            use ferrigura_tala::source_engine::source_reset_clusters_relayout_checkpoints;
            serde_json::to_writer(output, &source_reset_clusters_relayout_checkpoints()?)?;
        }
        Some("--source-cleanup-groups") => {
            let scenarios: Vec<ferrigura_tala::source_engine::CleanupGroupsScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::cleanup_groups_checkpoints(scenarios)?,
            )?;
        }
        Some("--source-sequence-defining-edges") => {
            let scenarios: Vec<ferrigura_tala::source_engine::SequenceDefiningEdgesScenario> =
                serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::sequence_defining_edges_checkpoints(scenarios)?,
            )?;
        }
        Some("--source-node-symmetry") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_symmetry_checkpoints(inputs)?,
            )?;
        }
        Some("--source-flow-continuity") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_flow_checkpoints(inputs)?,
            )?;
        }
        Some("--source-combine-subgraphs") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::combine_subgraph_checkpoints(inputs)?,
            )?;
        }
        Some("--source-placement-initial") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::initial_scope_checkpoints(inputs)?,
            )?;
        }
        Some("--source-fit-to-graph") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::fit_graph_checkpoints(inputs)?,
            )?;
        }
        Some("--source-placement-transaction") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::placement_transaction_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-optimizer-mutation") => {
            use ferrigura_tala::optimizer_mutation_checkpoints;
            serde_json::to_writer(output, &optimizer_mutation_checkpoints()?)?;
        }
        Some("--source-score-sweep") => {
            let input = serde_json::from_reader(input)?;
            let result = ferrigura_tala::source_score_sweep_checkpoint(input)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--source-sized-memo-matrix") => {
            let request = serde_json::from_reader(input)?;
            let state = ferrigura_tala::source_sized_memo_matrix(request)?;
            serde_json::to_writer(output, &state)?;
        }
        Some("--source-quiet-placement") => {
            let request = serde_json::from_reader(input)?;
            let state = ferrigura_tala::source_engine::source_quiet_placement(request)?;
            serde_json::to_writer(output, &state)?;
        }
        Some("--source-sized-optimizer") => {
            let request = serde_json::from_reader(input)?;
            let state = ferrigura_tala::source_sized_pass_checkpoint(request)?;
            serde_json::to_writer(output, &state)?;
        }
        Some("--source-sizeless-optimizer") => {
            let request = serde_json::from_reader(input)?;
            let state = ferrigura_tala::source_sizeless_pass_checkpoint(request)?;
            serde_json::to_writer(output, &state)?;
        }
        Some("--source-optimizer-unoccupied") => {
            let request = serde_json::from_reader(input)?;
            let checkpoints = ferrigura_tala::source_engine::source_unoccupied_checkpoints(request)?;
            serde_json::to_writer(output, &checkpoints)?;
        }
        Some("--source-optimizer-geometry") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::optimizer_geometry_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-dejitter") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_dejitter_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-tunnel") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_tunnel_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-straight-fallback") => {
            let requests = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_straight_fallback_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-completed-result") => {
            let requests = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_completed_result_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-trace-border") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_trace_border_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-swap") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_swap_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-cluster-branching") => {
            let graphs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_cluster_branching_checkpoints(graphs)?,
            )?;
        }
        Some("--source-balance") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_balance_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-reorder-duplicates") => {
            let requests = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_reorder_duplicates_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-shortcut") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_shortcut_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-simplify") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_simplify_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-crosshatch") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_crosshatch_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-gap") => {
            let requests = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_gap_checkpoints(requests)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-transition-compaction") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::transition_compaction_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-container-orientation") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::quarter_turn_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-container-direct") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::container_direct_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-container-padding") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::container_padding_checkpoints(inputs)?,
            )?;
        }
        Some("--source-prepare-decorations") => {
            let inputs = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::prepare_decorations_checkpoints(inputs)?,
            )?;
        }
        Some("--source-slingshot") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_slingshot_checkpoints(graph)?,
            )?;
        }
        Some("--source-route-caption") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_route_caption_checkpoints(graph)?,
            )?;
        }
        Some("--source-first-edge-routing") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::first_routing_checkpoint(graph)?,
            )?;
        }
        Some("--source-compound-routes") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_compound_routes_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-compact-ranks") => {
            let input = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::source_compact_rank_checkpoints(input)?,
            )?;
        }
        Some("--source-compact-trial") => {
            let input = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::compact_seed_checkpoint(input)?,
            )?;
        }
        Some("--source-handoffs") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_handoff_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-tree-captions") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_tree_caption_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-fonts") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_authored_font_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-paint") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_authored_paint_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-board-alignment") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_board_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-layout") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_authored_layout_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-positioned") => {
            let input = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_authored_positioned_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-edges") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_authored_edge_checkpoints(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-authored-objects") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_object_adapter_checkpoints(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-step-grouping") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_step_grouping_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-loop-clearance") => {
            let request = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::loop_clearance_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-seed-trials") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_seed_trials_checkpoint(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-compound-candidate") => {
            let input = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::source_engine::source_compound_candidate_checkpoint(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-compound-admission") => {
            let cases = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_compound_admission_checkpoints(cases)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-routed-compound-candidate") => {
            let input = serde_json::from_reader(input)?;
            let capture = ferrigura_tala::source_engine::source_routed_compound_checkpoints(input)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-pipeline-graph") => {
            let request = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::source_engine::run_source_pipeline_graph(request)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--source-ordinary-seeds") => {
            let input = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::ordinary_seed_checkpoint(input)?,
            )?;
        }
        Some("--source-startup") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::startup_checkpoint(graph)?,
            )?;
        }
        Some("--source-stage-order") => {
            serde_json::to_writer(output, &ferrigura_tala::source_engine::stage_order())?;
        }
        Some("--source-prescale") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::source_engine::prescale_checkpoint(&graph)?,
            )?;
        }
        Some(mode @ ("--raw-routes" | "--raw-route-flavors")) => {
            let capture = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &raw_routes::trace_raw_routes(capture, mode == "--raw-routes")?,
            )?;
        }
        Some("--layout") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::layout(&graph)?)?;
        }
        Some("--layout-configured") => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Request {
                graph: Graph,
                graph_seeds: Option<serde_json::Value>,
                seeds: Option<Vec<i64>>,
                #[serde(default)]
                max_concurrency: i32,
            }
            let request: Request = serde_json::from_reader(input)?;
            let options = ferrigura_tala::Options {
                seeds: request.seeds,
                max_concurrency: request.max_concurrency,
            };
            let layout = ferrigura_tala::layout_with_options(
                &request.graph,
                request.graph_seeds.as_ref(),
                &options,
                || false,
            )?;
            serde_json::to_writer(output, &layout)?;
        }
        Some("--source-hierarchy-stage-topology") => {
            let request = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::layout_graph::source_hierarchy::hierarchy_stage_checkpoint(
                    request,
                )?,
            )?;
        }
        Some("--source-hierarchy-placement-inner") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::placement_inner_checkpoint(
                    request,
                )?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-placement-graph") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::placement_graph_checkpoint(
                    request,
                )?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-assign") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::hierarchy_assign_checkpoint(
                    request,
                )?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-dag") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::hierarchy_dag_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-rank") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::hierarchy_rank_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-recompute") => {
            use ferrigura_tala::layout_graph::source_hierarchy::source_hierarchy_recompute_checkpoints;
            serde_json::to_writer(output, &source_hierarchy_recompute_checkpoints()?)?;
        }
        Some("--source-hierarchy-owners") => {
            use ferrigura_tala::layout_graph::source_hierarchy::source_hierarchy_owner_checkpoints;
            serde_json::to_writer(output, &source_hierarchy_owner_checkpoints()?)?;
        }
        Some("--source-fixed-layout") => {
            use ferrigura_tala::source_engine::source_fixed_layout_checkpoint;
            serde_json::to_writer(output, &source_fixed_layout_checkpoint()?)?;
        }
        Some("--source-fixed-hierarchy") => {
            use ferrigura_tala::layout_graph::source_hierarchy::source_fixed_hierarchy_checkpoints;
            serde_json::to_writer(output, &source_fixed_hierarchy_checkpoints()?)?;
        }
        Some("--source-hierarchy-build") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::hierarchy_build_checkpoint(
                    request,
                )?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--source-hierarchy-candidates") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_hierarchy::hierarchy_candidates_checkpoint(
                    request,
                )?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--hierarchy-preprocess") => {
            let graph = serde_json::from_reader(input)?;
            let stages = ferrigura_tala::layout_graph::pilot::hierarchy_preprocess_checkpoint(&graph)?;
            serde_json::to_writer(output, &stages)?;
        }
        Some("--source-sequence-kernels") => source_sequences::run(input, output)?,
        Some("--source-add-sequences") => {
            let request = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::layout_graph::source_sequences::add_sequences_checkpoint(request)?,
            )?;
        }
        Some("--source-cluster-discovery") => {
            let inputs: Vec<_> = serde_json::from_reader(input)?;
            let captures = inputs
                .into_iter()
                .map(ferrigura_tala::layout_graph::source_clusters::cluster_discovery_checkpoint)
                .collect::<Result<Vec<_>, _>>()?;
            serde_json::to_writer(output, &captures)?;
        }
        Some("--source-preprocess-trees") => {
            let request = serde_json::from_reader(input)?;
            let stage =
                ferrigura_tala::layout_graph::source_trees::tree_preprocess_checkpoint(request)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--source-preprocess-tree-transaction") => {
            let request = serde_json::from_reader(input)?;
            let capture =
                ferrigura_tala::layout_graph::source_trees::tree_transaction_checkpoint(request)?;
            serde_json::to_writer(output, &capture)?;
        }
        Some("--tree-preprocess") => {
            let graph = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::tree_preprocess_checkpoint(&graph)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--compound-placement") => {
            let graph = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::compound_placement_checkpoint(&graph)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some(
            mode @ ("--compound-node-placement"
            | "--grouped-compound-placement"
            | "--grouped-compound-refinement"
            | "--grouped-compound-routing-order"
            | "--compound-refinement"
            | "--compound-routing-bodies"),
        ) => {
            #[derive(Deserialize)]
            struct ScopeInput {
                graph: Graph,
                seed: i64,
            }
            let request: ScopeInput = serde_json::from_reader(input)?;
            match mode {
                "--grouped-compound-refinement" => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::grouped_compound_refinement_checkpoint(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
                "--grouped-compound-routing-order" => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::grouped_compound_routing_order_checkpoint(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
                "--grouped-compound-placement" => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::grouped_compound_placement_checkpoint(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
                "--compound-refinement" => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::compound_refinement_checkpoint(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
                "--compound-routing-bodies" => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::compound_routing_bodies(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
                _ => serde_json::to_writer(
                    output,
                    &ferrigura_tala::layout_graph::pilot::compound_node_placement_checkpoint(
                        &request.graph,
                        request.seed,
                    )?,
                )?,
            };
        }
        Some("--compound-source-trial") => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct SourceTrial {
                graph: Graph,
                seed: i64,
                turn_horizontal_sources: bool,
            }
            let request: SourceTrial = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::layout_graph::pilot::compound_source_trial_checkpoint(
                    &request.graph,
                    request.seed,
                    request.turn_horizontal_sources,
                )?,
            )?;
        }
        Some("--compound-routing-order") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::layout_graph::pilot::compound_routing_order_checkpoint(&graph)?,
            )?;
        }
        Some(mode @ ("--compound-dejitter" | "--compound-crosshatch")) => {
            #[derive(Deserialize)]
            struct CompoundRoutes {
                graph: Graph,
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                paths: Vec<Vec<ferrigura_tala::Point>>,
                #[serde(default, rename = "clusterNodes")]
                cluster_nodes: Vec<bool>,
                #[serde(default)]
                clusters: Vec<ferrigura_tala::layout_graph::RoutingCluster>,
            }
            let mut request: CompoundRoutes = serde_json::from_reader(input)?;
            if mode == "--compound-crosshatch" {
                ferrigura_tala::compound::crosshatch_positioned(
                    &request.graph,
                    &request.nodes,
                    &mut request.paths,
                    &request.clusters,
                )?;
                serde_json::to_writer(output, &request.paths)?;
                return Ok(());
            }
            let changed = ferrigura_tala::sizeless::dejitter_compound_routes_with_clusters(
                &request.graph,
                &mut request.nodes,
                &mut request.paths,
                &request.cluster_nodes,
            )?;
            serde_json::to_writer(
                output,
                &serde_json::json!({
                    "changed": changed,
                    "nodes": request.nodes,
                    "paths": request.paths,
                }),
            )?;
        }
        Some("--compound-leaf-layout") => {
            #[derive(Deserialize)]
            struct ScopeInput {
                graph: Graph,
                seed: i64,
                #[serde(default)]
                frames: Vec<ferrigura_tala::layout_graph::pilot::PlacedBody>,
            }
            let request: ScopeInput = serde_json::from_reader(input)?;
            let stages = ferrigura_tala::layout_graph::pilot::compound_leaf_layout_checkpoint(
                &request.graph,
                request.seed,
                &request.frames,
            )?;
            serde_json::to_writer(output, &stages)?;
        }
        Some("--compound-fitted-bounds") => {
            #[derive(Deserialize)]
            struct ScopeInput {
                graph: Graph,
                placed: Vec<ferrigura_tala::layout_graph::pilot::PlacedContainer>,
            }
            let request: ScopeInput = serde_json::from_reader(input)?;
            let stages = ferrigura_tala::layout_graph::pilot::compound_fitting_checkpoint(
                &request.graph,
                &request.placed,
            )?;
            serde_json::to_writer(output, &stages)?;
        }
        Some("--compound-herds") => {
            #[derive(Deserialize)]
            struct ScopeInput {
                graph: Graph,
                fitted: Vec<ferrigura_tala::layout_graph::pilot::FittedContainer>,
            }
            let request: ScopeInput = serde_json::from_reader(input)?;
            let stages = ferrigura_tala::layout_graph::pilot::compound_herd_checkpoint(
                &request.graph,
                &request.fitted,
            )?;
            serde_json::to_writer(output, &stages)?;
        }
        Some("--leaf-clusters") => {
            let graph = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::leaf_cluster_checkpoint(&graph)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--cluster-workspace") => {
            #[derive(Deserialize)]
            struct ClusterInput {
                graph: Graph,
                seed: i64,
            }
            let ClusterInput { graph, seed } = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::cluster_workspace_checkpoint(&graph, seed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--cluster-cleanup") => {
            #[derive(Deserialize)]
            struct CleanupInput {
                graph: Graph,
                seed: i64,
                placed: ferrigura_tala::layout_graph::pilot::ClusterPlacementCapture,
            }
            let CleanupInput {
                graph,
                seed,
                placed,
            } = serde_json::from_reader(input)?;
            let stage =
                ferrigura_tala::layout_graph::pilot::cluster_cleanup_checkpoint(&graph, seed, placed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--ordinary-placement") => {
            #[derive(Deserialize)]
            struct PlacementInput {
                graph: Graph,
                seed: i64,
            }
            let PlacementInput { graph, seed } = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::ordinary_placement_checkpoint(&graph, seed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--ordinary-tree-routing") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let stage =
                ferrigura_tala::layout_graph::pilot::ordinary_tree_routing_checkpoint(&graph, seed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--cluster-sized-candidates") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let stage =
                ferrigura_tala::layout_graph::pilot::cluster_sized_candidates_checkpoint(&graph, seed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--cluster-sized-phase") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::pilot::cluster_sized_phase_checkpoint(&graph, seed)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--tree-placement") => {
            #[derive(Deserialize)]
            struct TreeInput {
                graph: Graph,
                seed: i64,
                core: ferrigura_tala::layout_graph::pilot::TreeCoreCapture,
            }
            let TreeInput { graph, seed, core } = serde_json::from_reader(input)?;
            let stage =
                ferrigura_tala::layout_graph::pilot::tree_placement_checkpoint(&graph, seed, core)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--initialize") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::initialize::initialize(&graph)?)?;
        }
        Some("--initialize-by-distance") => {
            let graph = serde_json::from_reader(input)?;
            let positions =
                ferrigura_tala::stress_initialize::initialize_by_graph_distance(&graph)?;
            serde_json::to_writer(output, &positions)?;
        }
        Some("--source-orthogonal-checkpoints") => {
            #[derive(Deserialize)]
            struct Measurement {
                graph: Graph,
                seed: i64,
            }
            let Measurement { graph, seed } = serde_json::from_reader(input)?;
            let checkpoints =
                ferrigura_tala::source_engine::orthogonal_checkpoints_from_measurements(
                    &graph, seed,
                )?;
            serde_json::to_writer(output, &checkpoints)?;
        }
        Some(
            mode @ ("--compound-sizeless-first-pass"
            | "--compound-sizeless-phase"
            | "--compound-sized-transition"
            | "--compound-sized-first-pass"
            | "--compound-sized-phase"
            | "--compound-frame-candidates"
            | "--compound-frame-costs"
            | "--compound-frame-first-pass"
            | "--compound-frame-sized-phase"),
        ) => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct PhaseInput {
                #[serde(flatten)]
                placement: PlacementCapture,
                nears: Vec<Vec<usize>>,
                #[serde(default)]
                herds: Vec<Option<ferrigura_tala::layout_graph::HerdSide>>,
                #[serde(default)]
                abductions: Vec<ferrigura_tala::layout_graph::placement_frames::FrameAbduction>,
                #[serde(default)]
                frame_ids: Vec<i64>,
                #[serde(default)]
                descendants: Vec<ferrigura_tala::layout_graph::placement_frames::FrameDescendant>,
            }
            let request: PhaseInput = serde_json::from_reader(input)?;
            let stage = &request.placement;
            match mode {
                "--compound-frame-first-pass" | "--compound-frame-sized-phase" => {
                    let result = ferrigura_tala::sizeless::optimize_sized_frames(
                        &stage.graph,
                        stage.seed,
                        stage.order(),
                        &request.nears,
                        &request.herds,
                        ferrigura_tala::sizeless::FrameScoring {
                            ids: &request.frame_ids,
                            abductions: &request.abductions,
                            descendants: &request.descendants,
                        },
                        mode == "--compound-frame-first-pass",
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                "--compound-frame-costs" => {
                    let result = ferrigura_tala::sizeless::first_sized_frame_edge_costs(
                        &stage.graph,
                        stage.seed,
                        stage.order(),
                        &request.nears,
                        &request.herds,
                        ferrigura_tala::sizeless::FrameScoring {
                            ids: &request.frame_ids,
                            abductions: &request.abductions,
                            descendants: &request.descendants,
                        },
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                "--compound-frame-candidates" => {
                    let result = ferrigura_tala::sizeless::first_sized_candidates_with_frames(
                        &stage.graph,
                        stage.seed,
                        stage.order(),
                        &request.nears,
                        &request.herds,
                        &request.frame_ids,
                        &request.abductions,
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                "--compound-sized-transition" => {
                    let result = ferrigura_tala::sizeless::transition_with_nears(
                        &stage.graph,
                        stage.seed,
                        &stage.entity_order,
                        &request.nears,
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                "--compound-sized-phase" => {
                    let result = ferrigura_tala::sizeless::optimize_sized_with_proximity(
                        &stage.graph,
                        stage.seed,
                        stage.order(),
                        &request.nears,
                        &request.herds,
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                "--compound-sized-first-pass" => {
                    let result = ferrigura_tala::sizeless::first_sized_pass_with_proximity(
                        &stage.graph,
                        stage.seed,
                        stage.order(),
                        &request.nears,
                        &request.herds,
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
                _ => {
                    let result = ferrigura_tala::sizeless::phase_with_nears(
                        &stage.graph,
                        stage.seed,
                        mode == "--compound-sizeless-first-pass",
                        &stage.entity_order,
                        &request.nears,
                    )?;
                    serde_json::to_writer(output, &result)?;
                }
            }
        }
        Some("--sizeless-first-pass") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_pass(&graph, seed)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sizeless-phase") => {
            let PlacementCapture {
                graph,
                seed,
                entity_order,
                ..
            } = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::optimize_phase(&graph, seed, &entity_order)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-transition") => {
            let PlacementCapture {
                graph,
                seed,
                entity_order,
                ..
            } = serde_json::from_reader(input)?;
            let result =
                ferrigura_tala::sizeless::transition_to_sized(&graph, seed, &entity_order)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-candidates") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_candidates(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-edge-costs") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_edge_costs(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-move") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_move(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-pass") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_pass(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-compaction") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_compaction(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-phase") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::optimize_sized_phase(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-phase-snapshots") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::sized_phase_snapshots(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--place-flat-component") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::place_flat_component(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--flat-layout") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::flat::layout_for_seed(&graph, seed)?,
            )?;
        }
        Some("--flat-layout-default") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::flat::default_layout(&graph)?)?;
        }
        Some("--flat-routes") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::flat::route_for_seed(&graph, seed)?)?;
        }
        Some("--direct-flat-component") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let bodies = ferrigura_tala::sizeless::place_flat_subgraph(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &bodies)?;
        }
        Some("--combine-flat-components") => {
            let PackingCapture {
                graph,
                mut components,
            } = serde_json::from_reader(input)?;
            ferrigura_tala::sizeless::combine_flat_components(&graph, &mut components)?;
            serde_json::to_writer(output, &components)?;
        }
        Some(
            "--measured-first-sized-pass"
            | "--measured-sized-transition"
            | "--measured-sized-phase"
            | "--measured-flat-placement"
            | "--measured-flat-refinement"
            | "--measured-split-flat-refinement",
        ) => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let stage = match command.as_deref() {
                Some("--measured-first-sized-pass") => {
                    ferrigura_tala::sizeless::first_sized_pass_from_measurements
                }
                Some("--measured-sized-transition") => {
                    ferrigura_tala::sizeless::sized_transition_from_measurements
                }
                Some("--measured-sized-phase") => {
                    ferrigura_tala::sizeless::sized_phase_from_measurements
                }
                Some("--measured-flat-placement") => {
                    ferrigura_tala::sizeless::flat_placement_from_measurements
                }
                Some("--measured-split-flat-refinement") => {
                    ferrigura_tala::sizeless::refined_split_flat_from_measurements
                }
                _ => ferrigura_tala::sizeless::refined_flat_from_measurements,
            };
            serde_json::to_writer(output, &stage(&graph, seed)?)?;
        }
        Some("--pack-flat-bodies") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let mut bodies = request.bodies.ok_or(ferrigura_tala::Error::InvalidGraph)?;
            ferrigura_tala::sizeless::repack_flat_components(
                &request.graph,
                &mut bodies,
                &request.obstacle_order,
            )?;
            serde_json::to_writer(output, &bodies)?;
        }
        Some("--dejitter-flat-routes") => {
            let RoutedPlacementCapture {
                graph,
                mut layout,
                obstacle_order,
            } = serde_json::from_reader(input)?;
            let index: HashMap<_, _> = graph
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id.as_str(), index))
                .collect();
            let owners = graph
                .edges
                .iter()
                .map(|edge| {
                    let source = index
                        .get(edge.source.as_str())
                        .ok_or(ferrigura_tala::Error::InvalidGraph)?;
                    let target = index
                        .get(edge.target.as_str())
                        .ok_or(ferrigura_tala::Error::InvalidGraph)?;
                    Ok([*source, *target])
                })
                .collect::<Result<Vec<_>, ferrigura_tala::Error>>()?;
            if layout.edges.len() != graph.edges.len()
                || layout
                    .edges
                    .iter()
                    .zip(&graph.edges)
                    .any(|(route, edge)| route.id != edge.id)
            {
                return Err(ferrigura_tala::Error::InvalidGraph.into());
            }
            let mut paths = layout
                .edges
                .iter_mut()
                .map(|edge| std::mem::take(&mut edge.points))
                .collect::<Vec<_>>();
            let changed = ferrigura_tala::sizeless::dejitter_flat_routes(
                &graph,
                &owners,
                &obstacle_order,
                &mut layout.nodes,
                &mut paths,
            )?;
            for (edge, path) in layout.edges.iter_mut().zip(paths) {
                edge.points = path;
            }
            serde_json::to_writer(output, &(changed, layout))?;
        }
        Some("--pack-flat-routes") => {
            let RoutedPlacementCapture {
                graph,
                mut layout,
                obstacle_order,
            } = serde_json::from_reader(input)?;
            ferrigura_tala::sizeless::repack_flat_routes(&graph, &mut layout, &obstacle_order)?;
            serde_json::to_writer(output, &layout)?;
        }
        Some("--flat-refinement-snapshots") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let placed;
            let bodies = if let Some(bodies) = &request.bodies {
                bodies
            } else {
                placed = ferrigura_tala::sizeless::place_flat_component(
                    &request.graph,
                    request.seed,
                    request.order(),
                )?;
                &placed
            };
            let result = ferrigura_tala::sizeless::refinement_snapshots(
                &request.graph,
                bodies,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some(
            mode @ ("--compound-ovg-seed" | "--compound-ovg-tunnels" | "--compound-ovg-links"),
        ) => {
            #[derive(Deserialize)]
            struct Component {
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                parents: Vec<Option<usize>>,
                containers: Vec<bool>,
                edges: Vec<[usize; 2]>,
                stage: Option<ferrigura_tala::ovg_seed::CompoundVisibilityStage>,
                #[serde(default)]
                incident: Vec<Vec<usize>>,
            }
            let Component {
                nodes,
                parents,
                containers,
                edges,
                stage,
                incident,
            } = serde_json::from_reader(input)?;
            if mode == "--compound-ovg-links" {
                let linked = ferrigura_tala::ovg_seed::rectangular_compound_linked_visibility(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    &incident,
                )?;
                serde_json::to_writer(output, &linked)?;
            } else if mode == "--compound-ovg-tunnels" {
                let tunnels = ferrigura_tala::ovg_seed::rectangular_compound_tunnel_visibility(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    &incident,
                )?;
                serde_json::to_writer(output, &tunnels)?;
            } else {
                let seed = ferrigura_tala::ovg_seed::rectangular_compound_visibility_seed(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    stage.ok_or("missing OVG stage")?,
                )?;
                serde_json::to_writer(output, &seed)?;
            }
        }
        Some("--ovg-seed") => {
            let nodes: Vec<_> = serde_json::from_reader(input)?;
            let seed = ferrigura_tala::ovg_seed::rectangular_visibility_seed(&nodes)?;
            serde_json::to_writer(output, &seed)?;
        }
        Some("--ovg-edge-points") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_edge_visibility_seed(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-boundary-points") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph =
                ferrigura_tala::ovg_seed::rectangular_boundary_visibility_seed(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-tunnels") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_tunnel_visibility(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-links") => {
            let PositionedEdges {
                nodes,
                edges,
                nearby,
            } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_linked_visibility_with_nearby(
                &nodes, &edges, nearby,
            )?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--candidate-score") => {
            let candidates: Vec<_> = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &score_candidates(&candidates)?)?;
        }
        Some("--route-output") => {
            let edges = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::route_output::project(edges)?)?;
        }
        Some("--edge-label-placement") => {
            let scenarios: Vec<_> = serde_json::from_reader(input)?;
            let selections = scenarios
                .iter()
                .map(ferrigura_tala::labeling::select)
                .collect::<Result<Vec<_>, _>>()?;
            serde_json::to_writer(output, &selections)?;
        }
        Some("--shared-label-obstacles") => {
            let paths: Vec<Vec<_>> = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::labeling::shared_obstacles(&paths)?)?;
        }
        Some("--finalize-routes") => {
            let FinishedRoutes { nodes, edges } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::route_output::finalize(nodes, edges)?,
            )?;
        }
        Some("--simplify") => {
            let RoutedCapture { graph, mut layout } = serde_json::from_reader(input)?;
            ferrigura_tala::simplify::simplify_routes(&graph, &mut layout)?;
            serde_json::to_writer(output, &layout)?;
        }
        Some(command @ ("--ranked-visibility" | "--ranked-linked-visibility")) => {
            #[derive(Deserialize)]
            struct Input {
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                ids: Vec<i64>,
                levels: Vec<Option<usize>>,
                direction: Option<String>,
                containers: Vec<bool>,
                edges: Vec<[usize; 2]>,
                #[serde(default)]
                parents: Vec<Option<usize>>,
                #[serde(default)]
                incident: Vec<Vec<usize>>,
            }
            let capture: Input = serde_json::from_reader(input)?;
            let topology = ferrigura_tala::ovg_seed::RankedVisibility {
                ids: &capture.ids,
                levels: &capture.levels,
                direction: capture.direction.as_deref(),
                containers: &capture.containers,
                edges: &capture.edges,
            };
            if command == "--ranked-linked-visibility" {
                serde_json::to_writer(
                    output,
                    &ferrigura_tala::ovg_seed::rectangular_ranked_compound_linked_visibility(
                        &capture.nodes,
                        &capture.parents,
                        &capture.incident,
                        topology,
                    )?,
                )?;
            } else {
                serde_json::to_writer(
                    output,
                    &ferrigura_tala::ovg_seed::rectangular_ranked_visibility_seed(
                        &capture.nodes,
                        topology,
                    )?,
                )?;
            }
        }
        Some("--compound-rigid") => {
            #[derive(Deserialize)]
            struct Input {
                graph: Graph,
                placed: ferrigura_tala::Layout,
                ranks: Option<Vec<ferrigura_tala::compound::RigidRank>>,
            }
            let Input {
                graph,
                placed,
                ranks,
            } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::compound::rigid_compound_checkpoint(
                    &graph,
                    &placed,
                    ranks.as_deref(),
                )?,
            )?;
        }
        Some("--compound-layout") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::compound::layout_for_seed(&graph, seed)?,
            )?;
        }
        Some("--compound-layout-selected") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::compound::selected_layout_for_seed(&graph, seed)?,
            )?;
        }
        Some("--compound-layout-default") => {
            let graph: Graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::compound::default_layout(&graph)?)?;
        }
        Some("--compound-route-positioned") => {
            #[derive(Deserialize)]
            struct Input {
                graph: Graph,
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                clusters: Vec<ferrigura_tala::layout_graph::RoutingCluster>,
                seed: Option<i64>,
            }
            let Input {
                graph,
                nodes,
                clusters,
                seed,
            } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::compound::route_positioned_with_seed(
                    &graph, nodes, &clusters, seed,
                )?,
            )?;
        }
        Some("--compound-finish-positioned" | "--compound-place-labels") => {
            #[derive(Deserialize)]
            struct Input {
                graph: Graph,
                layout: Layout,
                #[serde(default)]
                clusters: Vec<ferrigura_tala::layout_graph::RoutingCluster>,
            }
            let Input {
                graph,
                layout,
                clusters,
            } = serde_json::from_reader(input)?;
            if command.as_deref() == Some("--compound-place-labels") {
                serde_json::to_writer(
                    output,
                    &ferrigura_tala::compound::place_positioned_captions(
                        &graph, layout, &clusters,
                    )?,
                )?;
            } else {
                serde_json::to_writer(
                    output,
                    &ferrigura_tala::compound::complete_positioned_with_clusters(
                        &graph, layout, &clusters,
                    )?,
                )?;
            }
        }
        Some(mode @ ("--shortcut-routes" | "--nudge-routes")) => {
            use std::cell::Cell;

            use ferrigura_tala::layout_graph::Appearance;
            use ferrigura_tala::limits::{CancelReason, Cancellation};
            use ferrigura_tala::ovg_seed::flat_search::{
                NudgeRoutes, OrdinaryEdge, PositionedText, Rectangle, RouteInventory,
                ShortcutRoutes, TextOwner, nudge_edge_channels_with_cancellation,
                shortcut_edge_routes_with_cancellation,
            };

            #[derive(Deserialize)]
            struct Caption {
                node: Option<usize>,
                edge: Option<usize>,
                x: f64,
                y: f64,
                width: f64,
                height: f64,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Input {
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                paths: Vec<Vec<ferrigura_tala::Point>>,
                owners: Vec<[usize; 2]>,
                #[serde(default)]
                labeled_edges: Vec<bool>,
                texts: Vec<Caption>,
                node_edges: Option<Vec<Vec<usize>>>,
                #[serde(default)]
                curved_edges: Vec<bool>,
                #[serde(default)]
                tree_nodes: Vec<bool>,
                limit: usize,
                #[serde(default)]
                cancel_before: bool,
                cancel_on_check: Option<usize>,
            }
            #[derive(Serialize)]
            struct Capture {
                paths: Vec<Vec<ferrigura_tala::Point>>,
                status: &'static str,
                work: usize,
            }
            let Input {
                nodes,
                mut paths,
                owners,
                labeled_edges,
                texts,
                node_edges,
                curved_edges,
                tree_nodes,
                limit,
                cancel_before,
                cancel_on_check,
            } = serde_json::from_reader(input)?;
            let edges: Vec<_> = owners
                .into_iter()
                .map(|owners| OrdinaryEdge {
                    owners,
                    appearance: Appearance::default(),
                    arrowheads: Default::default(),
                    invisible: false,
                })
                .collect();
            let texts: Vec<_> = texts
                .into_iter()
                .map(|text| {
                    let owner = match (text.node, text.edge) {
                        (Some(node), None) => TextOwner::Node(node),
                        (None, Some(edge)) => TextOwner::Edge(edge),
                        _ => return Err(ferrigura_tala::Error::InvalidGraph),
                    };
                    Ok(PositionedText {
                        owner,
                        area: Rectangle {
                            x: text.x,
                            y: text.y,
                            width: text.width,
                            height: text.height,
                        },
                    })
                })
                .collect::<Result<_, _>>()?;
            let checks = Cell::new(0);
            let cancel = || {
                checks.set(checks.get() + 1);
                (cancel_before || cancel_on_check.is_some_and(|at| checks.get() >= at))
                    .then_some(CancelReason::Cancelled)
            };
            let mut remaining = limit;
            let inventory = RouteInventory {
                node_edges: node_edges.as_deref(),
                curved_edges: &curved_edges,
                tree_nodes: &tree_nodes,
            };
            let result = if mode == "--nudge-routes" {
                nudge_edge_channels_with_cancellation(
                    NudgeRoutes {
                        nodes: &nodes,
                        edges: &edges,
                        texts: &texts,
                        inventory,
                    },
                    &mut paths,
                    &mut remaining,
                    Cancellation::Poll(&cancel),
                )
            } else {
                shortcut_edge_routes_with_cancellation(
                    ShortcutRoutes {
                        nodes: &nodes,
                        edges: &edges,
                        labeled_edges: &labeled_edges,
                        texts: &texts,
                        inventory,
                    },
                    &mut paths,
                    &mut remaining,
                    Cancellation::Poll(&cancel),
                )
            };
            let status = match result {
                Ok(()) => "ok",
                Err(ferrigura_tala::Error::Cancelled) => "cancelled",
                Err(ferrigura_tala::Error::InvalidGraph) => "invalid-graph",
                Err(error) => return Err(error.into()),
            };
            serde_json::to_writer(
                output,
                &Capture {
                    paths,
                    status,
                    work: limit - remaining,
                },
            )?;
        }
        Some("--reorder-duplicate-routes") => {
            #[derive(Deserialize)]
            struct Input {
                graph: Graph,
                layout: Layout,
                #[serde(default)]
                clusters: Vec<ferrigura_tala::layout_graph::RoutingCluster>,
            }
            let Input {
                graph,
                layout,
                clusters,
            } = serde_json::from_reader(input)?;
            #[derive(Serialize)]
            struct Capture {
                #[serde(flatten)]
                result: ferrigura_tala::compound::PositionedRouteOrdering,
                polls: usize,
            }
            let polls = std::cell::Cell::new(0);
            let poll = || {
                polls.set(polls.get() + 1);
                None
            };
            let result = ferrigura_tala::compound::reorder_positioned_duplicate_routes(
                &graph,
                layout,
                &clusters,
                ferrigura_tala::limits::Cancellation::Poll(&poll),
            )?;
            serde_json::to_writer(
                output,
                &Capture {
                    result,
                    polls: polls.get(),
                },
            )?;
        }
        Some("--place-new-edge-labels") => {
            #[derive(Deserialize)]
            struct Input {
                graph: Graph,
                layout: Layout,
                #[serde(default)]
                clusters: Vec<ferrigura_tala::layout_graph::RoutingCluster>,
                captions: ferrigura_tala::compound::EdgeCaptionSelection,
            }
            let Input {
                graph,
                layout,
                clusters,
                captions,
            } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::compound::place_positioned_edge_captions(
                    &graph,
                    layout,
                    &clusters,
                    &captions,
                    ferrigura_tala::limits::Cancellation::None,
                )?,
            )?;
        }
        Some("--balance") => {
            let RoutedCapture { graph, mut layout } = serde_json::from_reader(input)?;
            ferrigura_tala::balance::balance_routes(&graph, &mut layout)?;
            serde_json::to_writer(output, &layout)?;
        }
        None => {
            let mut geometry: Geometry = serde_json::from_reader(input)?;
            geometry.normalize()?;
            serde_json::to_writer(output, &geometry)?;
        }
        _ => {
            return Err(concat!(
                "expected --layout, --layout-configured, --translate, --prescale, --source-prescale, --source-prepare-decorations, --source-container-padding, --source-container-direct, --source-container-orientation, --source-fit-to-graph, --source-placement-initial, --source-placement-transaction, --source-stable-transactions, --source-combine-subgraphs, --source-flow-continuity, --source-node-symmetry, --source-balance-symmetry, --source-cleanup-groups, --source-sequence-defining-edges, --source-coordinate-stage, --source-graph-routing, --source-ovg-ports, --source-routing-hierarchies, --source-positioned-preflight, --source-label-host, --source-inspect, --source-place-labels, --source-projection, --source-align-axes, --source-equidistance, --source-cluster-flip, --source-cluster-flip-stage, --source-transpose-plan, --source-transpose-execution, --source-prepare-loops, --source-placement-child-views, --source-common-uncle-scopes, --source-startup, --source-balance, --source-first-edge-routing, --source-slingshot, --source-route-caption, --source-stage-order, --source-orthogonal-checkpoints, --source-sequence-kernels, --source-add-sequences, --source-cluster-discovery, --source-preprocess-trees, --source-preprocess-tree-transaction, --source-hierarchy-candidates, --source-hierarchy-dag, --source-hierarchy-rank, --source-hierarchy-build, --source-hierarchy-assign, --source-hierarchy-placement-graph, --source-hierarchy-placement-inner, --source-hierarchy-stage-topology, --hierarchy-preprocess, --tree-preprocess, --compound-placement, --compound-node-placement, --grouped-compound-placement, --grouped-compound-refinement, --grouped-compound-routing-order, --compound-leaf-layout, --compound-fitted-bounds, --compound-herds, --leaf-clusters, --cluster-workspace, --cluster-cleanup, --ordinary-placement, --tree-placement, --initialize, --initialize-by-distance, ",
                "--compound-sizeless-first-pass, --compound-sizeless-phase, --compound-sized-transition, --compound-sized-first-pass, --compound-sized-phase, --compound-frame-candidates, --compound-frame-costs, --compound-frame-first-pass, --compound-frame-sized-phase, --sizeless-first-pass, --sizeless-phase, --sized-transition, --measured-sized-transition, ",
                "--first-sized-candidates, --first-sized-edge-costs, --first-sized-move, --first-sized-pass, ",
                "--measured-first-sized-pass, --measured-sized-phase, ",
                "--first-sized-compaction, --sized-phase, --sized-phase-snapshots, ",
                "--direct-flat-component, --place-flat-component, --measured-flat-placement, ",
                "--flat-refinement-snapshots, --measured-flat-refinement, --measured-split-flat-refinement, --ovg-seed, ",
                "--ovg-edge-points, --ovg-boundary-points, --ovg-tunnels, --ovg-links, ",
                "--candidate-score, --route-output, --raw-routes, --raw-route-flavors, --flat-routes, --flat-layout, --flat-layout-default, --edge-label-placement, ",
                "--shared-label-obstacles, --finalize-routes, --simplify, --balance, --compound-layout, --compound-layout-selected, --compound-layout-default, --compound-rigid, --ranked-visibility, --ranked-linked-visibility, --compound-route-positioned, --compound-finish-positioned, --compound-place-labels, --place-new-edge-labels, --reorder-duplicate-routes, --shortcut-routes, --nudge-routes, or no argument"
            )
            .into());
        }
    }
    Ok(())
}
