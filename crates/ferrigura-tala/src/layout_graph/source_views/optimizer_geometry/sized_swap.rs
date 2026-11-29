// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sized_optimizer.go.

use crate::geometry::source_mul_add;

use std::cmp::Ordering;

use super::{
    score_memo::{CandidateMemo, CandidateScore, ScoreLevel, SizedScoring},
    sized_move::CurrentSizedScore,
    spatial_index::OptimizerSpatialIndex,
    *,
};
use crate::go_rand::GoRand;
use crate::layout_graph::geometry::interval_gap;
use crate::layout_graph::source_views::{SourceEdgeAbduction, scoring::SourceEdgeLengthOptions};
use crate::limits::WorkErrorKind;
use crate::sizeless::precision_compare;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) struct SizedSwapRequest<'a> {
    pub(crate) view: ViewId,
    pub(crate) node: usize,
    pub(crate) abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) current: Option<CurrentSizedScore>,
}

#[derive(Default)]
pub(crate) struct SizedSwapScratch {
    order: Vec<usize>,
    motion: OptimizerMoveScratch,
}

impl SizedSwapScratch {
    pub(crate) fn commit(
        &mut self,
        arena: &mut GraphArena,
        pair: [usize; 2],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        self.motion.swap(arena, pair, work, false, |_, _| Ok(()))
    }

    pub(crate) fn best_candidate(
        &mut self,
        arena: &mut GraphArena,
        index: &mut OptimizerSpatialIndex,
        input: SizedSwapRequest<'_>,
        rng: &mut GoRand,
        scoring: SizedScoring<'_, '_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<usize>, GuardedOptimizerError> {
        let SizedSwapRequest {
            view,
            node,
            abductions,
            current,
        } = input;
        let cancellation = scoring.cancellation;
        let mut memo = scoring.memo;
        let origin = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let current = current.filter(|cache| {
            cache.location.x.to_bits() == origin.x.to_bits()
                && cache.location.y.to_bits() == origin.y.to_bits()
        });
        let mut best = None;
        let mut least = f64::INFINITY;
        let cell = arena.view(view).cell_size;
        let score =
            |arena: &mut GraphArena, node, current, work: &mut OptimizationWorkGuard<'_>| {
                swap_score(
                    arena,
                    node,
                    abductions,
                    current,
                    cancellation.into(),
                    cell,
                    work,
                )
            };
        let original_cost = score(arena, node, current, work)?;
        self.order.clear();
        for &slot in &arena.view(view).nodes {
            work.step()?;
            self.order.push(slot);
        }
        rng.shuffle(&mut self.order, || work.step())?;
        for &peer in &self.order {
            work.step()?;
            if node == peer
                || arena.ordered_graph.nodes[peer].fixed_top_left.is_some()
                || !adjacent(arena, peer, node)?
                || arena
                    .node_to_tree(view)
                    .is_some_and(|trees| trees.contains_key(&peer))
            {
                continue;
            }
            let neighbor = arena.node_state[peer].top_left.ok_or(Error::InvalidGraph)?;
            let first = index.does_overlap(arena, peer, origin, &[node], work)?;
            let second = index.does_overlap(arena, node, neighbor, &[peer], work)?;
            if first || second {
                continue;
            }
            let peer_cost = swap_score(
                arena,
                peer,
                abductions,
                None,
                SizedScoring {
                    cancellation,
                    memo: memo.as_deref_mut(),
                },
                cell,
                work,
            )?;
            let mut swapped = None;
            self.motion
                .swap(arena, [node, peer], work, true, |arena, work| {
                    #[cfg(test)]
                    let _observation = tests::observe_swap(arena, node);
                    let first_point = arena.node_state[peer].top_left.ok_or(Error::InvalidGraph)?;
                    let second_point =
                        arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
                    let first = arena.optimizer_does_overlap(peer, first_point, &[], work)?;
                    let second = arena.optimizer_does_overlap(node, second_point, &[], work)?;
                    if first || second {
                        return Ok(());
                    }
                    let first = score(arena, node, None, work)?;
                    if precision_compare(first, original_cost) == Ordering::Less {
                        let second = score(arena, peer, None, work)?;
                        swapped = Some(first + second);
                    }
                    Ok(())
                })?;
            if let Some(swapped) = swapped
                && precision_compare(swapped, original_cost + peer_cost) == Ordering::Less
                && precision_compare(swapped, least) == Ordering::Less
            {
                least = swapped;
                best = Some(peer);
            }
        }
        if let Some(reason) = cancellation.reason() {
            return Err(WorkError {
                location: "EdgeLength",
                kind: WorkErrorKind::Cancelled(reason),
            }
            .into());
        }
        Ok(best)
    }
}

fn adjacent(arena: &GraphArena, peer: usize, node: usize) -> Result<bool, Error> {
    let first = arena.node_box(peer)?.ok_or(Error::InvalidGraph)?;
    let second = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
    let horizontal = interval_gap([first.x, first.right()], [second.x, second.right()]);
    let vertical = interval_gap([first.y, first.bottom()], [second.y, second.bottom()]);
    let distance = if horizontal == 0.0 {
        vertical.abs()
    } else if vertical == 0.0 {
        horizontal.abs()
    } else {
        source_mul_add(horizontal, horizontal, vertical * vertical).sqrt()
    };
    let owner = arena.node_state[peer].graph.ok_or(Error::InvalidGraph)?;
    Ok(distance <= arena.view(owner).cell_size)
}

fn swap_score(
    arena: &mut GraphArena,
    node: usize,
    abductions: Option<&[SourceEdgeAbduction]>,
    current: Option<CurrentSizedScore>,
    scoring: SizedScoring<'_, '_>,
    cell: f64,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<f64, GuardedOptimizerError> {
    arena.charge_optimizer_scoring(
        node,
        abductions.map_or(0, <[SourceEdgeAbduction]>::len),
        true,
        work,
    )?;
    let cancellation = scoring.cancellation;
    let point = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    let mut memo = scoring
        .memo
        .filter(|_| arena.optimizer_leaf(node))
        .and_then(|memo| CandidateMemo::new(memo, arena, node, cancellation));
    let known = memo
        .as_mut()
        .map_or_else(CandidateScore::default, |memo| memo.lookup(point));
    if let Some(memo) = &mut memo {
        memo.verify(arena, abductions, known, [0.0, f64::INFINITY]);
    }
    let length = if let Some(score) = current {
        score.edge_length
    } else if known.level >= ScoreLevel::EdgeLength {
        known.length
    } else {
        arena.source_node_edge_length(
            node,
            SourceEdgeLengthOptions {
                abductions,
                ..SourceEdgeLengthOptions::POSITIONED
            },
            cancellation,
        )?
    };
    let extra = if let Some(full) = current.and_then(|score| score.full) {
        full
    } else if known.level == ScoreLevel::All {
        known.extra
    } else {
        [
            arena.source_column_crossing_cost(node, abductions, cancellation)?,
            arena.source_node_symmetry(node, abductions, cancellation)?,
        ]
    };
    if let Some(memo) = &mut memo {
        memo.store(
            point,
            CandidateScore {
                level: ScoreLevel::All,
                length,
                extra,
            },
        );
    }
    let [columns, symmetry] = extra;
    Ok(arena.source_placement_term(node, length + columns, symmetry, cell))
}
