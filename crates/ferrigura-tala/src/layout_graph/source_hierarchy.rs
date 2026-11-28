// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{discovery,eligibility,placement}.go.

use std::collections::HashSet;

use super::source_views::{GraphArena, ViewId};
use super::{LayoutEdge, Shape};
use crate::ovg_seed::D2ShapeKind;

mod proof;
pub use proof::{
    HierarchyCandidatesCapture, HierarchyCandidatesInput, hierarchy_candidates_checkpoint,
};

/// Generates the candidate set from the current source graph. Prior
/// hierarchy membership is derived and may be reconsidered.
pub(crate) fn candidates(arena: &GraphArena, view: ViewId) -> HashSet<usize> {
    let mut candidates = HashSet::new();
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
mod tests {
    use super::{HierarchyCandidatesInput, hierarchy_candidates_checkpoint};

    #[derive(serde::Deserialize)]
    struct EligibilityCase {
        name: String,
        input: HierarchyCandidatesInput,
        expected: serde_json::Value,
    }

    #[test]
    fn source_eligibility_and_isolated_membership_match_go() {
        let cases: Vec<EligibilityCase> =
            serde_json::from_str(include_str!("source_hierarchy/testdata/eligibility.json"))
                .unwrap();
        for case in cases {
            let capture = hierarchy_candidates_checkpoint(case.input).unwrap();
            assert_eq!(
                serde_json::to_value(capture).unwrap(),
                case.expected,
                "{}",
                case.name
            );
        }
    }
}
