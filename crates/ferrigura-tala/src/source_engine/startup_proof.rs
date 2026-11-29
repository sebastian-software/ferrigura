// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{SourceStartup, pipeline::Stage};
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::{Error, Point};

mod container_padding;
mod placement_scope;
pub use container_padding::{
    ContainerPaddingScenario, FitGraphScenario, container_padding_checkpoints,
    fit_graph_checkpoints,
};
pub use placement_scope::{
    InitialScopeScenario, common_uncle_scope_checkpoints, initial_scope_checkpoints,
    orthogonal_checkpoints_from_measurements,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupScenario {
    graph: TreePreprocessInput,
    seed: i64,
    stages: StartupStage,
}

#[derive(Deserialize)]
enum StartupStage {
    Trees,
    Hierarchies,
    Clusters,
    Hubs,
    Placed,
    Swapped,
    Transposed,
    Aligned,
    GapNormalized,
    ClustersOptimized,
    Balanced,
    Equidistant,
    Packed,
    GroupsRestored,
    Rescaled,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    id: String,
    width: f64,
    height: f64,
    position: Option<Point>,
    level: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Checkpoint {
    nodes: Vec<Node>,
    edges: Vec<[String; 3]>,
    clusters: Vec<(String, Vec<String>)>,
    hubs: Vec<(String, Vec<String>)>,
    next_random: String,
    next_hierarchy_random: String,
}

/// Observes the source-ordered pipeline through a placement stage.
/// # Errors
/// Returns invalid input, cancellation, or a stage failure.
pub fn startup_checkpoint(input: StartupScenario) -> Result<impl Serialize, Error> {
    let final_stage = match input.stages {
        StartupStage::Trees => Stage::PreprocessTrees,
        StartupStage::Hierarchies => Stage::PreprocessHierarchies,
        StartupStage::Clusters => Stage::PreprocessClusters,
        StartupStage::Hubs => Stage::PreprocessHubs,
        StartupStage::Placed => Stage::NodePlacement,
        StartupStage::Swapped => Stage::SwapStuff,
        StartupStage::Transposed => Stage::Transpose,
        StartupStage::Aligned => Stage::AlignAxes,
        StartupStage::GapNormalized => Stage::GapNormalization,
        StartupStage::ClustersOptimized => Stage::OptimizeClusters,
        StartupStage::Balanced => Stage::BalanceSymmetry,
        StartupStage::Equidistant => Stage::Equidistance,
        StartupStage::Packed => Stage::BinPack,
        StartupStage::GroupsRestored => Stage::CleanupStuff,
        StartupStage::Rescaled => Stage::Rescale,
    };
    let arena = source_fixture(&input.graph)?;
    let mut startup = SourceStartup::new(arena, input.seed);
    startup.run_through(final_stage)?;
    let arena = &startup.arena;
    let view = arena.root();
    let id = |slot: usize| arena.ordered_graph.nodes[slot].id.to_string();
    let nodes = arena
        .view(view)
        .nodes
        .iter()
        .map(|&slot| {
            let node = &arena.ordered_graph.nodes[slot];
            let state = &arena.node_state[slot];
            Node {
                id: node.id.to_string(),
                width: node.width,
                height: node.height,
                position: state.top_left,
                level: state
                    .hierarchy
                    .and_then(|id| arena.hierarchy_records[id.0].levels.get(&slot).copied()),
            }
        })
        .collect();
    let edges = arena
        .view(view)
        .edges
        .iter()
        .map(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            [edge.id.to_string(), id(edge.from), id(edge.to)]
        })
        .collect();
    let mut clusters: Vec<_> = arena
        .clusters(view)
        .iter()
        .map(|(&vessel, &cluster)| {
            (
                id(vessel),
                arena.cluster_records[cluster.0]
                    .nodes
                    .iter()
                    .copied()
                    .map(id)
                    .collect(),
            )
        })
        .collect();
    clusters.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut hubs: Vec<_> = arena
        .hubs(view)
        .iter()
        .map(|(&node, spokes)| (id(node), spokes.iter().copied().map(id).collect()))
        .collect();
    hubs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(Checkpoint {
        nodes,
        edges,
        clusters,
        hubs,
        next_random: startup.random.peek_int63().to_string(),
        next_hierarchy_random: startup.hierarchy_random.peek_int63().to_string(),
    })
}
