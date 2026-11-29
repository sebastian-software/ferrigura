// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/compound_candidate.go.

use super::SourceStartup;
use super::pipeline::{MAX_TRANSACTION_WORK, Stage, Workspace};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::source_hierarchy::{
    MAX_COMPOUND_BLOCKS, MAX_COMPOUND_INTERFACES, compound_cross_axis_detours,
};
use crate::layout_graph::source_views::{CloneError, GraphArena, ViewId};
use crate::limits::{Cancellation, WorkError, WorkGuard};

#[cfg(any(test, feature = "oracle-probes"))]
mod admission_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use admission_proof::{CompoundAdmissionScenario, source_compound_admission_checkpoints};
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceCompoundCandidateScenario, source_compound_candidate_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
mod routed_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use routed_proof::{RoutedCompoundScenario, source_routed_compound_checkpoints};

const MAX_COMPOUND_NODES: usize = 128;
const MAX_GRAPH_SIZE: f64 = 30_000.0;

pub(super) fn propose_compound_candidate(
    incumbent: &GraphArena,
    cancellation: Cancellation<'_>,
    observe_placed: impl FnOnce(&GraphArena, [usize; 2]),
) -> Result<Option<GraphArena>, Error> {
    check(cancellation)?;
    let root = incumbent.root();
    let graph = incumbent.view(root);
    let roots = incumbent
        .containers(root)
        .get(&None)
        .map_or(&[][..], Vec::as_slice);
    if graph.nodes.len() > MAX_COMPOUND_NODES
        || graph.edges.len() > MAX_COMPOUND_INTERFACES
        || !(3..=MAX_COMPOUND_BLOCKS).contains(&roots.len())
        || !roots
            .iter()
            .any(|&node| incumbent.node_state[node].is_container)
        || fixed(incumbent, root)
    {
        return Ok(None);
    }
    let mut candidate = incumbent
        .clone_source_view(root, Some(cancellation))
        .map_err(CloneError::into_layout_error)?;
    let root = candidate.root();
    let mut random = GoRand::new(0);
    let mut transactions = WorkGuard::new(
        cancellation,
        "PlaceCompoundTransactions",
        MAX_TRANSACTION_WORK,
    )
    .map_err(WorkError::into_layout_error)?;
    if !candidate.place_source_compound(root, &mut random, cancellation, &mut transactions)? {
        return Ok(None);
    }
    let old_detours = compound_cross_axis_detours(incumbent, incumbent.root())?;
    let new_detours = compound_cross_axis_detours(&candidate, root)?;
    check(cancellation)?;
    observe_placed(&candidate, [old_detours, new_detours]);
    if new_detours > old_detours {
        return Ok(None);
    }
    let candidate = reroute_placed(candidate, cancellation, &mut transactions)?;
    let [min, max] = candidate.source_graph_bounds(root, true)?;
    if max.x - min.x > MAX_GRAPH_SIZE || max.y - min.y > MAX_GRAPH_SIZE {
        return Ok(None);
    }
    Ok(Some(candidate))
}

fn reroute_placed(
    candidate: GraphArena,
    cancellation: Cancellation<'_>,
    transactions: &mut WorkGuard<'_>,
) -> Result<GraphArena, Error> {
    let root = candidate.root();
    let mut workspace = SourceStartup::new(candidate, 0);
    workspace.reset_full_layout_route_state();
    for stage in [
        Stage::EdgeRouting,
        Stage::SimplifyEdgeRoutes,
        Stage::SwapEdgePorts,
        Stage::StraightEdgesFallback,
        Stage::BalanceEdgeSegments,
        Stage::FixClusterEdgeBranching,
        Stage::TraceEdgesToShapeBorder,
        Stage::ReorderDuplicates,
        Stage::PlaceLabels,
    ] {
        check(cancellation)?;
        workspace.run_stage(stage, transactions)?;
    }
    if !fixed(&workspace.arena, root) {
        workspace.run_stage(Stage::Normalize, transactions)?;
    }
    check(cancellation)?;
    Ok(workspace.arena)
}

fn fixed(arena: &GraphArena, view: ViewId) -> bool {
    arena
        .view(view)
        .nodes
        .iter()
        .any(|&node| arena.ordered_graph.nodes[node].fixed_top_left.is_some())
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}
