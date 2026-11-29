// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/compact_hierarchy.go.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{SourceStartup, ordinary_seed::SourceSeed};
use crate::Error;
use crate::layout_graph::source_views::{GraphArena, HierarchyId};
use crate::limits::Cancellation;
use crate::quality::EVALUATION_LIMIT;
use crate::seed_selection::Scored;

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{CompactRankScenario, source_compact_rank_checkpoints};

pub(super) fn consider(
    input: &GraphArena,
    seed: i64,
    incumbent: &Scored<SourceSeed>,
    cancellation: Cancellation<'_>,
) -> Result<Option<Scored<SourceSeed>>, Error> {
    let before = &incumbent.candidate.workspace.arena;
    if !has_compactable_ranks(before, cancellation) {
        return check(cancellation).map(|()| None);
    }
    let trial = catch_unwind(AssertUnwindSafe(|| {
        let workspace = SourceStartup::run_seed_with_setup(
            input,
            seed,
            None,
            cancellation,
            false,
            |workspace| {
                workspace.orientation = None;
                workspace.hierarchy.placement.compact_spacing = true;
                Ok(())
            },
        )?;
        let candidate = SourceSeed::evaluate(workspace, input, cancellation)?;
        if !candidate.score.compare(incumbent.score).is_lt()
            || candidate.score.area >= incumbent.score.area
        {
            return Ok(None);
        }
        let after = &candidate.candidate.workspace.arena;
        let budget = i64::try_from(EVALUATION_LIMIT).expect("inspection budget fits i64");
        let baseline = before.source_inspect(before.root(), cancellation, budget, |_| {})?;
        let proposal = after.source_inspect(after.root(), cancellation, budget, |_| {})?;
        Ok(proposal.preserves(&baseline).then_some(candidate))
    }));
    check(cancellation)?;
    match trial {
        Ok(Ok(candidate)) => Ok(candidate),
        Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
        Ok(Err(_)) | Err(_) => Ok(None),
    }
}

#[derive(Default)]
struct Boundary {
    edges: usize,
    labeled: bool,
}

fn has_compactable_ranks(arena: &GraphArena, cancellation: Cancellation<'_>) -> bool {
    let view = arena.view(arena.root());
    let mut ranks: HashMap<(HierarchyId, usize), Boundary> = HashMap::new();
    for &slot in &view.nodes {
        if cancellation.reason().is_some() {
            return false;
        }
        let state = &arena.node_state[slot];
        if let Some(hierarchy) = state.hierarchy
            && !state.invisible
        {
            let level = level(arena, hierarchy, slot);
            if ranks
                .insert((hierarchy, level), Boundary::default())
                .is_some()
            {
                return true;
            }
        }
    }
    if ranks.is_empty() {
        return false;
    }
    for &slot in &view.edges {
        if cancellation.reason().is_some() {
            return false;
        }
        let edge = &arena.ordered_graph.edges[slot];
        let Some(hierarchy) = arena.node_state[edge.from].hierarchy else {
            continue;
        };
        if arena.node_state[edge.to].hierarchy != Some(hierarchy) {
            continue;
        }
        let from = level(arena, hierarchy, edge.from);
        let to = level(arena, hierarchy, edge.to);
        match from.abs_diff(to) {
            0 => {}
            1 => {
                let gap = ranks.entry((hierarchy, from.min(to))).or_default();
                gap.edges += 1;
                gap.labeled |= edge.label.is_some();
            }
            _ => return true,
        }
    }
    ranks.values().any(|gap| gap.edges == 1 && !gap.labeled)
}

fn level(arena: &GraphArena, hierarchy: HierarchyId, slot: usize) -> usize {
    arena.hierarchy_records[hierarchy.0]
        .levels
        .get(&slot)
        .copied()
        .unwrap_or_default()
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}
