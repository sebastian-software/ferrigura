// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/loop_clearance.go and internal/loops/loops.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::SourceStartup;
use crate::Error;
use crate::layout_graph::source_views::GraphArena;
use crate::limits::Cancellation;
use crate::quality::LayoutScore;
use crate::quality::loop_inspection::inspect_source_loop_clearance;

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{LoopClearanceScenario, loop_clearance_checkpoint};

pub(super) struct LoopCandidate {
    pub(super) workspace: SourceStartup,
    pub(super) score: LayoutScore,
    pub(super) consumed_sequence_edges: HashSet<i64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Boundary {
    Incumbent {
        #[cfg(any(test, feature = "oracle-probes"))]
        conflicts: i64,
    },
    Attempt {
        #[cfg(any(test, feature = "oracle-probes"))]
        conflicts: i64,
        #[cfg(any(test, feature = "oracle-probes"))]
        improves: bool,
    },
}

pub(super) fn consider_loop_clearance(
    original: &GraphArena,
    incumbent: &GraphArena,
    cancellation: Cancellation<'_>,
    rerun: impl FnOnce() -> Result<SourceStartup, Error>,
    mut observe: impl FnMut(Boundary),
) -> Result<Option<LoopCandidate>, Error> {
    let root = incumbent.root();
    for &edge in &incumbent.view(root).edges {
        check(cancellation)?;
        let metadata = incumbent.sequence_edge_facts.get(&edge);
        let edge = &incumbent.ordered_graph.edges[edge];
        if edge.from != edge.to || metadata.is_some_and(|facts| facts.invisible) {
            continue;
        }
        let attempt = catch_unwind(AssertUnwindSafe(|| {
            let before = inspect_source_loop_clearance(incumbent, root, cancellation)?;
            observe(Boundary::Incumbent {
                #[cfg(any(test, feature = "oracle-probes"))]
                conflicts: before.conflicts(),
            });
            if before.conflicts() == 0 {
                return Ok(None);
            }
            let workspace = rerun()?;
            let arena = &workspace.arena;
            let after = inspect_source_loop_clearance(arena, arena.root(), cancellation)?;
            let improves = after.improves(&before);
            observe(Boundary::Attempt {
                #[cfg(any(test, feature = "oracle-probes"))]
                conflicts: after.conflicts(),
                #[cfg(any(test, feature = "oracle-probes"))]
                improves,
            });
            if !improves {
                return Ok(None);
            }
            let result = arena.evaluate_source_seed_result(original, cancellation)?;
            Ok(Some(LoopCandidate {
                workspace,
                score: result.score,
                consumed_sequence_edges: result.consumed_sequence_edges,
            }))
        }));
        check(cancellation)?;
        return match attempt {
            Ok(Ok(proposal)) => Ok(proposal),
            Ok(Err(Error::Cancelled)) => Err(Error::Cancelled),
            Ok(Err(_)) | Err(_) => Ok(None),
        };
    }
    check(cancellation)?;
    Ok(None)
}

impl SourceStartup {
    /// Runs on each private seed clone before Prescale. Retry resets will start
    /// from the unmodified input and reapply both trial settings.
    pub(super) fn enable_loop_clearance(
        &mut self,
        compact_spacing: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let root = self.arena.root();
        for index in 0..self.arena.view(root).edges.len() {
            check(cancellation)?;
            let slot = self.arena.view(root).edges[index];
            let edge = &self.arena.ordered_graph.edges[slot];
            if edge.from == edge.to {
                self.arena.node_state[edge.from].separate_loop_corners = true;
            }
        }
        self.orientation = None;
        self.hierarchy.placement.compact_spacing = compact_spacing;
        self.hierarchy.placement.clear_loop_ranks = true;
        Ok(())
    }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}
