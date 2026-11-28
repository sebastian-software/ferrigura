// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::super::proof::{HierarchyCandidatesInput, fixture};
use super::{Body, PlacementGraph, RankSlot};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::GraphArena;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementGraphInput {
    scope: HierarchyCandidatesInput,
    roots: Vec<i64>,
    seed: Option<i64>,
    #[serde(default)]
    remove_table_columns: bool,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementGraphCapture {
    levels: Vec<(usize, Vec<usize>)>,
    records: Vec<RankCapture>,
    next_random: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct RankCapture {
    body: Option<i64>,
    level: usize,
    rank: usize,
    above: Vec<usize>,
    below: Vec<usize>,
    parent: Option<usize>,
    children: Vec<usize>,
    optimize_children: bool,
    is_container: bool,
    is_dummy: bool,
    is_chain: bool,
}

/// Captures Go's hierarchy placement inventory before crossing minimization.
/// # Errors
/// Returns an error for invalid hierarchy membership or graph endpoints.
pub fn placement_graph_checkpoint(
    input: PlacementGraphInput,
) -> Result<PlacementGraphCapture, Error> {
    let mut arena = fixture(input.scope)?;
    let root = arena.root();
    let roots = input
        .roots
        .into_iter()
        .map(|id| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .position(|node| node.id == id)
                .ok_or(Error::InvalidGraph)
        })
        .collect::<Result<Vec<_>, _>>()?;
    arena.view_mut(root).nodes = roots;
    let mut random = input.seed.map(GoRand::new);
    let mut graph = PlacementGraph::from_component(&arena, root, random.as_mut())?;
    if input.remove_table_columns {
        graph.remove_table_columns()?;
        graph.initialize_ranks();
    }
    let next_random = random.as_mut().map(|random| random.int63().to_string());
    Ok(capture(&graph, &arena, next_random))
}

fn capture(
    graph: &PlacementGraph,
    arena: &GraphArena,
    next_random: Option<String>,
) -> PlacementGraphCapture {
    let mut order = Vec::new();
    let mut slots = HashMap::new();
    for row in graph.levels.values() {
        let mut stack: Vec<_> = row.iter().rev().copied().collect();
        while let Some(node) = stack.pop() {
            slots.insert(node, order.len());
            order.push(node);
            stack.extend(graph.items[node].children.iter().rev().copied());
        }
    }
    let neighbors = |peers: &std::collections::HashSet<RankSlot>| {
        let mut peers: Vec<_> = peers
            .iter()
            .filter_map(|peer| slots.get(peer).copied())
            .collect();
        peers.sort_unstable();
        peers
    };
    let records = order
        .into_iter()
        .map(|slot| {
            let item = &graph.items[slot];
            RankCapture {
                body: match item.body {
                    Body::Node(node) => Some(arena.ordered_graph.nodes[node].id),
                    Body::TableColumn => None,
                    Body::Chain(id) => Some(id),
                },
                level: item.level,
                rank: item.rank,
                above: neighbors(&item.above),
                below: neighbors(&item.below),
                parent: item.parent.and_then(|parent| slots.get(&parent).copied()),
                children: item.children.iter().map(|child| slots[child]).collect(),
                optimize_children: item.optimize_children,
                is_container: item.is_container,
                is_dummy: !matches!(item.body, Body::Node(_)),
                is_chain: matches!(item.body, Body::Chain(_)),
            }
        })
        .collect();
    let levels = graph
        .levels
        .iter()
        .map(|(&level, row)| (level, row.iter().map(|node| slots[node]).collect()))
        .collect();
    PlacementGraphCapture {
        levels,
        records,
        next_random,
    }
}
