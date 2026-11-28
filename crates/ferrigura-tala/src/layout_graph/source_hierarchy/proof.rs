// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::super::source_trees::{TreePreprocessInput, preprocess_trees, source_fixture};
use super::super::source_views::{ClusterId, ClusterView, HierarchyId, HierarchyView};
use super::{candidates, remove_isolated_memberships};
use crate::Error;
use crate::limits::Cancellation;
use crate::ovg_seed::D2ShapeKind;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyCandidatesInput {
    graph: TreePreprocessInput,
    #[serde(default)]
    shapes: Vec<(i64, String)>,
    #[serde(default)]
    preprocess_trees: bool,
    #[serde(default)]
    clusters: Vec<(i64, Vec<i64>)>,
    #[serde(default)]
    memberships: Vec<Vec<(i64, usize)>>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyCandidatesCapture {
    candidates: Vec<i64>,
    remaining_memberships: Vec<Vec<(i64, usize)>>,
    member_references: Vec<(i64, usize)>,
}

/// Captures source hierarchy eligibility and isolated-membership cleanup.
/// # Errors
/// Returns an error if the graph or fixture metadata is invalid.
pub fn hierarchy_candidates_checkpoint(
    input: HierarchyCandidatesInput,
) -> Result<HierarchyCandidatesCapture, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    let slots: HashMap<_, _> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    for (id, name) in input.shapes {
        let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
        arena.node_state[slot].source_shape =
            Some(D2ShapeKind::from_type_name(&name).ok_or(Error::InvalidGraph)?);
    }
    for (vessel, members) in input.clusters {
        let vessel = *slots.get(&vessel).ok_or(Error::InvalidGraph)?;
        let id = ClusterId(arena.cluster_records.len());
        let nodes = members
            .into_iter()
            .map(|member| slots.get(&member).copied().ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()?;
        for &node in &nodes {
            arena.node_state[node].cluster = Some(id);
        }
        arena.node_state[vessel].is_cluster_vessel = true;
        arena.cluster_records.push(ClusterView {
            vessel: Some(vessel),
            nodes,
        });
        arena.clusters_mut(view).insert(vessel, id);
    }
    if input.preprocess_trees {
        preprocess_trees(&mut arena, view, Cancellation::None)?;
    }
    for members in input.memberships {
        let hierarchy = HierarchyId(arena.hierarchy_records.len());
        let mut record = HierarchyView::default();
        for (id, level) in members {
            let slot = *slots.get(&id).ok_or(Error::InvalidGraph)?;
            arena.node_state[slot].hierarchy = Some(hierarchy);
            record.levels.insert(slot, level);
            record.level_count = record.level_count.max(level + 1);
        }
        arena.hierarchy_records.push(record);
    }
    let mut candidates: Vec<_> = candidates(&arena, view)
        .into_iter()
        .map(|slot| arena.ordered_graph.nodes[slot].id)
        .collect();
    candidates.sort_unstable();

    remove_isolated_memberships(&mut arena, view);
    let remaining_memberships = arena
        .hierarchy_records
        .iter()
        .map(|hierarchy| {
            let mut members: Vec<_> = hierarchy
                .levels
                .iter()
                .map(|(&slot, &level)| (arena.ordered_graph.nodes[slot].id, level))
                .collect();
            members.sort_unstable();
            members
        })
        .collect();
    let mut member_references: Vec<_> = arena
        .node_state
        .iter()
        .enumerate()
        .filter_map(|(slot, state)| {
            state
                .hierarchy
                .map(|id| (arena.ordered_graph.nodes[slot].id, id.0))
        })
        .collect();
    member_references.sort_unstable();
    Ok(HierarchyCandidatesCapture {
        candidates,
        remaining_memberships,
        member_references,
    })
}
