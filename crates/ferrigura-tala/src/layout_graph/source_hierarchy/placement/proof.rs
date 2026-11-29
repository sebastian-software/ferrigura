// SPDX-License-Identifier: MPL-2.0

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::super::proof::{HierarchyCandidatesInput, fixture};
use super::crossing::CrossingScratch;
use super::{Body, PlacementGraph, RankSlot};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::source_hierarchy::{PlacementOptions, place_nodes_in_hierarchy};
use crate::layout_graph::source_views::GraphArena;
use crate::limits::{Cancellation, WorkError, WorkGuard};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementGraphInput {
    scope: HierarchyCandidatesInput,
    roots: Vec<i64>,
    seed: Option<i64>,
    #[serde(default)]
    remove_table_columns: bool,
    optimize: Option<Optimizer>,
    rank_rows: Option<bool>,
    #[serde(default)]
    align: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Optimizer {
    ScoreOnly,
    Crossings,
    Sifted,
    SiftOnly,
}

type RankGeometry = (i64, f64, f64, f64, f64);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementInnerInput {
    scope: HierarchyCandidatesInput,
    roots: Vec<i64>,
    seed: i64,
    compact: bool,
    clear_loop_ranks: bool,
    limit: i64,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementInnerCapture {
    geometry: Vec<RankGeometry>,
    next_random: String,
    work: i64,
    failure: Option<&'static str>,
}

/// Runs the source inner hierarchy placement transaction with a shared guard.
/// # Errors
/// Returns an error for malformed input or unexpected solver failures.
pub fn placement_inner_checkpoint(
    input: PlacementInnerInput,
) -> Result<PlacementInnerCapture, Error> {
    let mut arena = fixture(input.scope)?;
    let view = arena.root();
    arena.view_mut(view).nodes = mapped_roots(&arena, input.roots)?;
    let mut random = GoRand::new(input.seed);
    let mut work = WorkGuard::new(
        Cancellation::None,
        "PlaceHierarchiesTransactions",
        input.limit,
    )
    .map_err(WorkError::into_layout_error)?;
    let result = place_nodes_in_hierarchy(
        &mut arena,
        view,
        &mut random,
        Cancellation::None,
        &mut work,
        PlacementOptions {
            compact_spacing: input.compact,
            clear_loop_ranks: input.clear_loop_ranks,
        },
    );
    let failure = match result {
        Ok(()) => None,
        Err(Error::WorkLimit) => Some("limit"),
        Err(error) => return Err(error),
    };
    Ok(PlacementInnerCapture {
        geometry: geometry(&arena),
        next_random: random.int63().to_string(),
        work: work.used(),
        failure,
    })
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementGraphCapture {
    levels: Vec<(usize, Vec<usize>)>,
    records: Vec<RankCapture>,
    next_random: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<(i64, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rank_rows: Option<Vec<RankGeometry>>,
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
    arena.view_mut(root).nodes = mapped_roots(&arena, input.roots)?;
    let mut random = input.seed.map(GoRand::new);
    let mut graph = PlacementGraph::from_component(&arena, root, random.as_mut())?;
    if matches!(
        input.optimize,
        Some(Optimizer::Crossings | Optimizer::Sifted)
    ) {
        graph.minimize_crossings()?;
    }
    if matches!(
        input.optimize,
        Some(Optimizer::Sifted | Optimizer::SiftOnly)
    ) {
        graph.sift(&arena)?;
    }
    let score = input.optimize.map(|_| score_levels(&graph)).transpose()?;
    let rank_rows = input
        .rank_rows
        .map(|compact| {
            let horizontal = super::rows::is_horizontal(&arena, root);
            if horizontal {
                super::rows::transpose(&mut arena, root);
            }
            graph.place_rank_rows(&mut arena, root, horizontal, compact)?;
            if input.align {
                graph.remove_table_columns()?;
                graph.initialize_ranks();
                graph.align_hierarchy(
                    &mut arena,
                    root,
                    compact,
                    crate::limits::Cancellation::None,
                )?;
            }

            if horizontal {
                super::rows::transpose(&mut arena, root);
            }
            Ok::<_, Error>(geometry(&arena))
        })
        .transpose()?;

    if input.remove_table_columns {
        graph.remove_table_columns()?;
        graph.initialize_ranks();
    }
    let next_random = random.as_mut().map(|random| random.int63().to_string());
    Ok(capture(&graph, &arena, next_random, score, rank_rows))
}

fn mapped_roots(arena: &GraphArena, roots: Vec<i64>) -> Result<Vec<usize>, Error> {
    roots
        .into_iter()
        .map(|id| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .position(|node| node.id == id)
                .ok_or(Error::InvalidGraph)
        })
        .collect()
}

fn geometry(arena: &GraphArena) -> Vec<RankGeometry> {
    let mut values: Vec<_> = arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .filter_map(|(node, state)| {
            state
                .top_left
                .map(|point| (node.id, point.x, point.y, node.width, node.height))
        })
        .collect();
    values.sort_by_key(|value| value.0);
    values
}

fn capture(
    graph: &PlacementGraph,
    arena: &GraphArena,
    next_random: Option<String>,
    score: Option<(i64, f64)>,
    rank_rows: Option<Vec<RankGeometry>>,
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
        score,
        rank_rows,
    }
}

fn score_levels(graph: &PlacementGraph) -> Result<(i64, f64), Error> {
    let mut work = CrossingScratch::default();
    let mut crossings = 0;
    let mut length = 0.0;
    for nodes in graph.levels.values() {
        work.collect(graph, nodes, false, true);
        crossings += work.crossings()?;
        length += work.length();
    }
    Ok((crossings, length))
}
