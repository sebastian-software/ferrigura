// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, compaction::CompactionPolicy},
};
use crate::{Error, limits::Cancellation};

use super::{OptimizationCounts, OptimizationOptions, place_with_optimization};

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::score_table_cache_placement_receipt;

use super::super::{
    SourceStartup,
    pipeline::{Stage, Workspace},
    transaction_work,
};

#[derive(Deserialize)]
pub struct QuietPlacementInput {
    seed: i64,
    graph: String,
    mode: QuietPlacementMode,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum QuietPlacementMode {
    QuietAll,
    QuietSkip,
    QuietVerify,
    IdleAll,
    IdleSkip,
    CompactionAll,
    CompactionSkip,
    CompactionVerify,
}

impl From<QuietPlacementMode> for OptimizationOptions {
    fn from(mode: QuietPlacementMode) -> Self {
        use QuietPlacementMode::*;
        Self {
            skip_idle: !matches!(mode, IdleAll),
            score_memo: !matches!(mode, QuietAll),
            verify_quiet: matches!(mode, QuietVerify | CompactionVerify),
            compaction: match mode {
                CompactionAll => CompactionPolicy::Always,
                QuietVerify | CompactionVerify => CompactionPolicy::VerifyKnownNoOp,
                _ => CompactionPolicy::SkipKnownNoOp,
            },
        }
    }
}

#[derive(Serialize)]
struct QuietPlacementResult {
    status: &'static str,
    geometry: String,
    work: i64,
    isolated: usize,
    counts: OptimizationCounts,
}

/// Replays placement of the raw graphs from the source optimizer regressions.
/// # Errors
/// Returns an error if the fixture cannot be decoded as a source graph.
pub fn source_quiet_placement(input: QuietPlacementInput) -> Result<impl Serialize, Error> {
    replay(input)
}

fn replay(input: QuietPlacementInput) -> Result<QuietPlacementResult, Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        nodes: Vec::new(),
        edges: Vec::new(),
        roots: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(
        input.graph.as_bytes(),
        Some(&mut arena),
        Some(Cancellation::None),
    )
    .map_err(|_| Error::InvalidGraph)?;
    let root = arena.root();
    let isolated = arena
        .view(root)
        .nodes
        .iter()
        .filter(|&&node| {
            arena.ordered_graph.nodes[node].incident_edges.is_empty()
                && arena.node_state[node].nears.is_empty()
        })
        .count();
    let mut workspace = SourceStartup::new(arena, input.seed);
    let mut counts = OptimizationCounts::default();
    let active = || None;
    let cancellation = Cancellation::Signal(&active);
    let mut transactions = transaction_work(cancellation)?;
    for stage in [
        Stage::Prescale,
        Stage::PreprocessSequences,
        Stage::Preprocess,
        Stage::PreprocessTrees,
        Stage::PreprocessHierarchies,
        Stage::PreprocessClusters,
        Stage::PreprocessHubs,
    ] {
        if workspace.run_stage(stage, &mut transactions).is_err() {
            return Ok(QuietPlacementResult {
                status: "prepare",
                geometry: String::new(),
                work: transactions.used(),
                isolated,
                counts,
            });
        }
    }
    let status = if place_with_optimization(
        &mut workspace.arena,
        root,
        input.seed,
        None,
        cancellation,
        &mut transactions,
        Some((input.mode.into(), &mut counts)),
    )
    .is_ok()
    {
        "ok"
    } else {
        "place"
    };
    Ok(QuietPlacementResult {
        status,
        geometry: placed_geometry(&workspace.arena),
        work: transactions.used(),
        isolated,
        counts,
    })
}

fn placed_geometry(arena: &GraphArena) -> String {
    use std::fmt::Write as _;
    let view = arena.root();
    let mut result = String::new();
    for &node in &arena.view(view).nodes {
        for slot in std::iter::once(node).chain(arena.all_descendants(view, Some(node), true)) {
            let node = &arena.ordered_graph.nodes[slot];
            let _ = write!(result, "{}:", node.id);
            if let Some(point) = arena.node_state[slot].top_left {
                let _ = write!(result, "{:x},{:x}", point.x.to_bits(), point.y.to_bits());
            } else {
                result.push_str("nil");
            }
            let _ = write!(
                result,
                " {:x} {:x};",
                node.width.to_bits(),
                node.height.to_bits()
            );
        }
    }
    result
}
