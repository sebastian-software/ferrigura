// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceStartup, propose_compound_candidate};
use crate::layout_graph::LayoutGraph;
use crate::limits::Cancellation;
use crate::source_engine::projection::{SourceLayout, SourceLayoutBindings};
use crate::{Error, Graph, Point};

/// A measured Ferrigura diagram and the selected explicit seed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCompoundCandidateScenario {
    graph: Graph,
    seed: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlacedNode {
    id: i64,
    position: Point,
    dimensions: [f64; 2],
    rank: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    placed: Option<Vec<PlacedNode>>,
    detours: Option<[usize; 2]>,
    candidate: Option<SourceLayout>,
    score: Option<[String; 2]>,
    incumbent_score: [String; 2],
}

/// Observes the real rigid rearrangement and reroutes on one completed seed.
/// # Errors
/// Rejects invalid measured graphs and native geometry or resource failures.
pub fn source_compound_candidate_checkpoint(
    input: SourceCompoundCandidateScenario,
) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(&input.graph)?;
    let bindings = SourceLayoutBindings::new(&input.graph, &translated)?;
    let original = GraphArena::from_layout_graph(translated);
    let cancellation = Cancellation::None;
    let incumbent =
        SourceStartup::run_seed(&original, input.seed, None, cancellation, false)?.arena;
    let baseline = incumbent.evaluate_source_seed_result(&original, cancellation)?;
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let mut result = Outcome {
        placed: None,
        detours: None,
        candidate: None,
        score: None,
        incumbent_score: [bits(baseline.score.penalty), bits(baseline.score.area)],
    };
    let candidate = propose_compound_candidate(&incumbent, cancellation, |arena, detours| {
        let root = arena.root();
        result.detours = Some(detours);
        result.placed = Some(
            arena
                .view(root)
                .nodes
                .iter()
                .map(|&slot| {
                    let node = &arena.ordered_graph.nodes[slot];
                    let state = &arena.node_state[slot];
                    let rank = state
                        .hierarchy
                        .and_then(|id| arena.hierarchy_records[id.0].levels.get(&slot).copied());
                    PlacedNode {
                        id: node.id,
                        position: state.top_left.expect("positioned compound node"),
                        dimensions: [node.width, node.height],
                        rank,
                    }
                })
                .collect(),
        );
    })?;
    if let Some(candidate) = candidate {
        let evaluation = candidate.evaluate_source_seed_result(&original, cancellation)?;
        result.score = Some([bits(evaluation.score.penalty), bits(evaluation.score.area)]);
        result.candidate = Some(bindings.project(
            &candidate,
            candidate.root(),
            &evaluation.consumed_sequence_edges,
            cancellation,
        )?);
    }
    Ok(result)
}
