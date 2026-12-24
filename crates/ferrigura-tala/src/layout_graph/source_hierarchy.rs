// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{discovery,eligibility,placement}.go.

use super::source_views::{GraphArena, ViewId};
use super::{LayoutEdge, Shape};
use crate::fast_hash::FastHashSet;
use crate::node_shape::D2ShapeKind;

#[cfg(test)]
mod atomicity_tests;
mod compound;
pub(crate) use compound::{
    MAX_COMPOUND_BLOCKS, MAX_COMPOUND_INTERFACES, compound_cross_axis_detours,
};
#[cfg(any(test, feature = "oracle-probes"))]
mod dag_proof;
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct WeightedEdge {
    pub(crate) owners: [usize; 2],
    pub(crate) weight: usize,
}

mod discovery;
#[cfg(any(test, feature = "oracle-probes"))]
mod fixed_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use fixed_proof::source_fixed_hierarchy_checkpoints;
pub(crate) mod handoffs;
#[cfg(any(test, feature = "oracle-probes"))]
pub use dag_proof::{HierarchyDagCapture, HierarchyDagInput, hierarchy_dag_checkpoint};
pub(crate) use discovery::Discovery;
mod placement;
pub(crate) use placement::inner::{PlacementOptions, place_nodes_in_hierarchy};
#[cfg(any(test, feature = "oracle-probes"))]
pub use placement::proof::{
    PlacementGraphCapture, PlacementGraphInput, PlacementInnerCapture, PlacementInnerInput,
    placement_graph_checkpoint, placement_inner_checkpoint,
};
#[cfg(any(test, feature = "oracle-probes"))]
mod owners_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use owners_proof::source_hierarchy_owner_checkpoints;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
mod rank_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use rank_proof::{HierarchyRankCapture, HierarchyRankInput, hierarchy_rank_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
mod recompute_proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use recompute_proof::source_hierarchy_recompute_checkpoints;
mod scope;
mod stage;

pub(crate) fn preprocess_hierarchies<'a>(
    arena: &mut GraphArena,
    view: ViewId,
    discovery: &mut Discovery,
    random: &mut crate::go_rand::GoRand,
    cancellation: crate::limits::Cancellation<'a>,
    work: &mut crate::limits::WorkGuard<'a>,
) -> Result<(), crate::Error> {
    let placement = discovery.placement;
    stage::preprocess(
        arena,
        view,
        discovery,
        random,
        cancellation,
        work,
        |arena, view, random, cancellation, work| {
            place_nodes_in_hierarchy(arena, view, random, cancellation, work, placement)
        },
    )
}
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{
    HierarchyAssignCapture, HierarchyAssignInput, HierarchyBuildCapture, HierarchyBuildInput,
    HierarchyCandidatesCapture, HierarchyCandidatesInput, HierarchyStageCapture,
    hierarchy_assign_checkpoint, hierarchy_build_checkpoint, hierarchy_candidates_checkpoint,
    hierarchy_stage_checkpoint,
};

/// Generates the candidate set from the current source graph. Prior
/// hierarchy membership is derived and may be reconsidered.
pub(crate) fn candidates(arena: &GraphArena, view: ViewId) -> FastHashSet<usize> {
    let mut candidates = FastHashSet::default();
    for &node in &arena.view(view).nodes {
        let record = &arena.ordered_graph.nodes[node];
        let state = &arena.node_state[node];
        if is_in_tree(arena, view, node)
            || is_tree_sentinel(arena, view, node)
            || state.sequence.is_some()
            || record.fixed_top_left.is_some()
        {
            continue;
        }
        if is_simple_candidate(arena, view, node)
            || (state.is_container
                && can_grow_horizontally(arena, node)
                && is_eligible_container(arena, view, node))
        {
            candidates.insert(node);
        }
    }
    candidates
}

fn is_in_tree(arena: &GraphArena, view: ViewId, node: usize) -> bool {
    arena
        .node_to_tree(view)
        .is_some_and(|index| index.contains_key(&node))
}

fn is_tree_sentinel(arena: &GraphArena, view: ViewId, node: usize) -> bool {
    arena.trees(view).contains_key(&Some(node))
}

fn is_simple_candidate(arena: &GraphArena, view: ViewId, node: usize) -> bool {
    let state = &arena.node_state[node];
    !(state.is_container
        || state.is_cluster_vessel
        || state.cluster.is_some()
        || is_tree_sentinel(arena, view, node)
        || arena.sequences(view).contains_key(&node))
}

fn can_grow_horizontally(arena: &GraphArena, node: usize) -> bool {
    match arena.node_state[node].source_shape {
        None => arena.ordered_graph.nodes[node].shape == Shape::Square,
        Some(kind) => matches!(
            kind,
            D2ShapeKind::Square
                | D2ShapeKind::Package
                | D2ShapeKind::StoredData
                | D2ShapeKind::Queue
                | D2ShapeKind::Step
        ),
    }
}

fn is_eligible_container(arena: &GraphArena, view: ViewId, root: usize) -> bool {
    for child in arena.all_descendants(view, Some(root), false) {
        let record = &arena.ordered_graph.nodes[child];
        let state = &arena.node_state[child];
        if record.fixed_top_left.is_some()
            || is_in_tree(arena, view, child)
            || is_tree_sentinel(arena, view, child)
            || state.sequence.is_some()
            || (!state.is_container && !is_simple_candidate(arena, view, child))
        {
            return false;
        }
        let has_internal_link = record.incident_edges.iter().any(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            let adjacent = if edge.from == child {
                edge.to
            } else {
                edge.from
            };
            is_structural_edge(edge) && arena.is_descendant_of(adjacent, root)
        });
        if has_internal_link {
            return false;
        }
    }
    true
}

fn is_structural_edge(edge: &LayoutEdge) -> bool {
    edge.from != edge.to
}

/// Isolated leaves can inherit their container's assigned level, but must
/// become ordinary obstacles for subsequent routing.
pub(crate) fn remove_isolated_memberships(arena: &mut GraphArena, view: ViewId) {
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        let state = &mut arena.node_state[node];
        if !state.is_container
            && arena.ordered_graph.nodes[node].incident_edges.is_empty()
            && let Some(id) = state.hierarchy.take()
        {
            arena.hierarchy_records[id.0].levels.remove(&node);
        }
    }
}

#[cfg(test)]
mod tests;
