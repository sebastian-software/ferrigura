// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{Boundary, SourceStartup, consider_loop_clearance};
use crate::layout_graph::{LayoutGraph, source_views::GraphArena};
use crate::limits::Cancellation;
use crate::source_engine::projection::{SourceLayout, SourceLayoutBindings};
use crate::{Error, Graph};

/// The measured graph and selected seed preceding the optional loop-clearance trial.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopClearanceScenario {
    graph: Graph,
    seed: i64,
    #[serde(default)]
    compact_spacing: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    seed: i64,
    before: Option<i64>,
    after: Option<i64>,
    accepted: bool,
    score: [String; 2],
    layout: SourceLayout,
}

/// Runs a real seed and the source optional loop trial, then projects the
/// selected result as the public adapter would.
/// # Errors
/// Rejects malformed input or an ordinary seed failure.
pub fn loop_clearance_checkpoint(input: LoopClearanceScenario) -> Result<impl Serialize, Error> {
    let translated = LayoutGraph::translate(&input.graph)?;
    let bindings = SourceLayoutBindings::new(&input.graph, &translated)?;
    let original = GraphArena::from_layout_graph(translated);
    let cancellation = Cancellation::None;
    let incumbent = SourceStartup::run_seed_with_setup(
        &original,
        input.seed,
        None,
        cancellation,
        false,
        |workspace| {
            workspace.hierarchy.placement.compact_spacing = input.compact_spacing;
            Ok(())
        },
    )?
    .arena;
    let ordinary = incumbent.evaluate_source_seed_result(&original, cancellation)?;
    let mut before = None;
    let mut after = None;
    let trial = consider_loop_clearance(
        &original,
        &incumbent,
        cancellation,
        || {
            SourceStartup::run_seed_with_setup(
                &original,
                input.seed,
                None,
                cancellation,
                false,
                |workspace| workspace.enable_loop_clearance(input.compact_spacing, cancellation),
            )
        },
        |phase| match phase {
            Boundary::Incumbent { conflicts } => before = Some(conflicts),
            Boundary::Attempt {
                conflicts,
                improves,
            } => after = Some((conflicts, improves)),
        },
    )?;
    let accepted = trial.is_some();
    let (arena, score, omissions) = if let Some(trial) = trial {
        (
            trial.workspace.arena,
            trial.score,
            trial.consumed_sequence_edges,
        )
    } else {
        (incumbent, ordinary.score, ordinary.consumed_sequence_edges)
    };
    let layout = bindings.project(&arena, arena.root(), &omissions, cancellation)?;
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    Ok(Observation {
        seed: input.seed,
        before,
        after: after.map(|(count, _)| count),
        accepted,
        score: [bits(score.penalty), bits(score.area)],
        layout,
    })
}
