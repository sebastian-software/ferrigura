// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::has_compactable_ranks;
use crate::layout_graph::{
    LayoutGraph,
    source_views::{GraphArena, HierarchyId, HierarchyView},
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Edge, Error, Graph, Node};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactRankScenario {
    nodes: Vec<RankNode>,
    edges: Vec<RankEdge>,
    cancel_at: usize,
}

#[derive(Deserialize)]
struct RankNode {
    hierarchy: Option<usize>,
    level: Option<usize>,
    invisible: bool,
}

#[derive(Deserialize)]
struct RankEdge {
    from: usize,
    to: usize,
    labeled: bool,
}

#[derive(Serialize)]
struct Admission {
    admitted: bool,
    polls: usize,
}

/// Observes the compact hierarchy admission pass with explicit rank membership.
///
/// # Errors
/// Returns an error when the fixture does not describe a valid source graph.
pub fn source_compact_rank_checkpoints(
    scenarios: Vec<CompactRankScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: CompactRankScenario) -> Result<Admission, Error> {
    let graph = Graph {
        direction: None,
        nodes: (0..input.nodes.len())
            .map(|index| Node {
                id: index.to_string(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".to_owned(),
                width: 40.0,
                height: 30.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: input
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| Edge {
                id: index.to_string(),
                source: edge.from.to_string(),
                target: edge.to.to_string(),
                source_arrow: false,
                target_arrow: true,
                label: if edge.labeled {
                    "caption".to_owned()
                } else {
                    String::new()
                },
                label_width: 20.0,
                label_height: 10.0,
            })
            .collect(),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph)?);
    let mut by_group = HashMap::new();
    for (slot, node) in input.nodes.into_iter().enumerate() {
        arena.node_state[slot].invisible = node.invisible;
        if let Some(group) = node.hierarchy {
            let hierarchy = *by_group.entry(group).or_insert_with(|| {
                let id = HierarchyId(arena.hierarchy_records.len());
                arena.hierarchy_records.push(HierarchyView::default());
                id
            });
            arena.node_state[slot].hierarchy = Some(hierarchy);
            if let Some(level) = node.level {
                arena.hierarchy_records[hierarchy.0]
                    .levels
                    .insert(slot, level);
            }
        }
    }
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        (input.cancel_at != 0 && current >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let admitted = has_compactable_ranks(&arena, Cancellation::Poll(&poll));
    Ok(Admission {
        admitted,
        polls: polls.get(),
    })
}
