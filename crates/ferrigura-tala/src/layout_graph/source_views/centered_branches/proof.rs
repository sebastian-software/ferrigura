// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{Cancellation, Direction, Error, GraphArena, Point};
use crate::layout_graph::source_views::{
    HierarchyId, HierarchyView, LongDistanceNeighborRequirements,
    combine::proof::CombineSubgraphScenario,
};
use crate::limits::CancelReason;
use crate::quality::LayoutScore;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CenteredBranchScenario {
    authored: Drawing,
    incumbent: Drawing,
    eligible: bool,
    only_candidate: bool,
    cancel_at: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drawing {
    graph: CombineSubgraphScenario,
    direction: Option<Direction>,
    root_hierarchy: bool,
    node_text: Vec<Option<String>>,
    edge_text: Vec<Option<String>>,
    edge_ids: Vec<i64>,
    edge_size: Vec<[f64; 2]>,
    edge_curves: Vec<bool>,
    edge_invisible: Vec<bool>,
    ranks: Vec<Option<[usize; 2]>>,
    long_distance: Vec<Vec<[i64; 4]>>,
    hubs: Vec<(usize, Vec<usize>)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    polls: usize,
    geometry: Geometry,
    score: Option<[String; 2]>,
    consumed: Vec<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Geometry {
    positions: Vec<(i64, [String; 2])>,
    routes: Vec<(i64, Vec<[String; 2]>)>,
}

/// Replays the live centered-branch stage for the pinned differential checker.
///
/// # Errors
/// Returns an error if witness state is invalid.
pub fn centered_branch_checkpoints(
    inputs: Vec<CenteredBranchScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: CenteredBranchScenario) -> Result<Observation, Error> {
    let authored = input.authored.prepare()?;
    let incumbent = input.incumbent.prepare()?;
    let before = geometry(&incumbent)?;
    let polls = Cell::new(0);
    let poll = || {
        let index = polls.get() + 1;
        polls.set(index);
        (input.cancel_at != 0 && index >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let result = if input.only_candidate {
        incumbent
            .source_centered_branch_candidate(cancellation)
            .map(|candidate| candidate.map(|arena| (arena, None, Vec::new())))
    } else {
        incumbent
            .consider_source_centered_branches(&authored, input.eligible, cancellation)
            .map(|candidate| {
                candidate.map(|(arena, result)| {
                    let mut consumed: Vec<_> = result.consumed_sequence_edges.into_iter().collect();
                    consumed.sort_unstable();
                    (arena, Some(result.score), consumed)
                })
            })
    };
    assert_eq!(geometry(&incumbent)?, before);
    let (status, current, score, consumed) = match result {
        Ok(Some((arena, score, consumed))) => ("accepted", geometry(&arena)?, score, consumed),
        Ok(None) => ("retained", before, None, Vec::new()),
        Err(Error::Cancelled) => ("cancelled", before, None, Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(Observation {
        status,
        polls: polls.get(),
        geometry: current,
        score: score.map(|LayoutScore { penalty, area }| [penalty, area].map(bits)),
        consumed,
    })
}

impl Drawing {
    fn prepare(self) -> Result<GraphArena, Error> {
        let (mut arena, _) = self.graph.arena()?;
        let root = arena.root();
        arena.view_mut(root).is_root_hierarchy = self.root_hierarchy;
        if let Some(direction) = self.direction {
            arena.directions_mut(root).insert(None, direction);
        }
        for (node, rank) in self.ranks.into_iter().enumerate() {
            if let Some([id, level]) = rank {
                if id >= arena.hierarchy_records.len() {
                    arena
                        .hierarchy_records
                        .resize_with(id + 1, HierarchyView::default);
                }
                let record = &mut arena.hierarchy_records[id];
                record.levels.insert(node, level);
                record.level_count = record.level_count.max(level + 1);
                arena.node_state[node].hierarchy = Some(HierarchyId(id));
            }
        }
        for (node, neighbors) in self.long_distance.into_iter().enumerate() {
            for [neighbor, count, max_width, max_height] in neighbors {
                let neighbor = usize::try_from(neighbor).map_err(|_| Error::InvalidGraph)?;
                let edge_count = usize::try_from(count).map_err(|_| Error::InvalidGraph)?;
                arena.node_state[node].long_distance_neighbors.insert(
                    neighbor,
                    LongDistanceNeighborRequirements {
                        edge_count,
                        max_width,
                        max_height,
                    },
                );
            }
        }
        let hubs = arena.view(root).entities.hubs;
        arena.tables.hubs.get_mut(hubs).extend(
            self.hubs
                .into_iter()
                .map(|(hub, spokes)| (hub, spokes.into())),
        );
        for (node, text) in arena.ordered_graph.nodes.iter_mut().zip(self.node_text) {
            if let Some((label, text)) = node.label.as_mut().zip(text) {
                label.text = text;
            }
        }
        for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
            edge.id = self.edge_ids[slot];
            [edge.min_width, edge.min_height] = self.edge_size[slot];
            edge.is_curve = self.edge_curves[slot];
            if self.edge_invisible[slot] {
                arena.sequence_edge_facts.entry(slot).or_default().invisible = true;
            }
            if let Some((label, text)) = edge.label.as_mut().zip(self.edge_text[slot].as_ref()) {
                label.text.clone_from(text);
            }
        }
        Ok(arena)
    }
}

fn geometry(arena: &GraphArena) -> Result<Geometry, Error> {
    let root = arena.view(arena.root());
    let positions = root
        .nodes
        .iter()
        .map(|&node| {
            let pos = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            Ok((arena.ordered_graph.nodes[node].id, point_bits(pos)))
        })
        .collect::<Result<_, Error>>()?;
    let routes = root
        .edges
        .iter()
        .map(|&edge| {
            let route = arena.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
            Ok((
                arena.ordered_graph.edges[edge].id,
                route.iter().copied().map(point_bits).collect(),
            ))
        })
        .collect::<Result<_, Error>>()?;
    Ok(Geometry { positions, routes })
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

#[cfg(test)]
mod tests;
