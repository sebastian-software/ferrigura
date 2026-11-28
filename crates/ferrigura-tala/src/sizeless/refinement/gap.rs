// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{gapreduction,stages,tuning}.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::super::precision_compare;
use super::super::transition::oriented_body_gap;
use super::session::PlacementCostSnapshot;
use super::{Axis, Refinement, Work, cell_size, end, start};
use crate::layout_graph::compound_frame_padding;
use crate::{Error, NodeGeometry, Point};

#[cfg(test)]
mod tests;

const LARGE_GAP_THRESHOLD: f64 = 0.5;
const IDEAL_GAP_SIZE: f64 = 150.0;

#[derive(Clone, Copy)]
struct Traversal {
    axis: Axis,
    forwards: bool,
}

impl Traversal {
    fn reverse(self) -> Self {
        Self {
            forwards: !self.forwards,
            ..self
        }
    }

    fn entry(self, body: &NodeGeometry) -> f64 {
        if self.forwards {
            start(self.axis, body)
        } else {
            -end(self.axis, body)
        }
    }

    fn exit(self, body: &NodeGeometry) -> f64 {
        if self.forwards {
            end(self.axis, body)
        } else {
            -start(self.axis, body)
        }
    }

    fn delta(self, distance: f64) -> Point {
        let distance = if self.forwards { distance } else { -distance };
        match self.axis {
            Axis::Horizontal => Point {
                x: distance,
                y: 0.0,
            },
            Axis::Vertical => Point {
                x: 0.0,
                y: distance,
            },
        }
    }
}

enum GapTrial {
    Blocked,
    NoImprovement,
    Accepted(f64),
}

struct GapBaseline<'a> {
    rollback: &'a [NodeGeometry],
    overlaps: &'a [NodeGeometry],
    cost: f64,
}

enum ScoreRollback {
    Untracked,
    AwaitingFirstScore,
    Captured(PlacementCostSnapshot),
}

struct GapWork<'stage, 'context> {
    work: &'stage mut Work<'context>,
    scores: ScoreRollback,
}

impl GapWork<'_, '_> {
    fn score(&mut self, refinement: &Refinement<'_>) -> Result<f64, Error> {
        if matches!(self.scores, ScoreRollback::AwaitingFirstScore) {
            self.scores =
                ScoreRollback::Captured(refinement.edge_length_cache.snapshot(self.work)?);
        }
        let cancellation = self.work.0.cancellation();
        refinement.score_with_cancellation(self.work, false, cancellation)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum GapCheckpoint {
    CloneGeometry,
    Finish,
}

impl Refinement<'_> {
    pub(super) fn reduce_cluster_gap(
        &mut self,
        vessel: usize,
        axis: Axis,
        work: &mut Work,
    ) -> Result<(), Error> {
        let before = self.nodes.clone();
        let mut gap_work = GapWork {
            work,
            scores: ScoreRollback::Untracked,
        };
        self.reduce_gap(
            vessel,
            Traversal {
                axis,
                forwards: true,
            },
            true,
            &before,
            &mut gap_work,
        )?;
        Ok(())
    }

    pub(super) fn normalize_gaps(&mut self, work: &mut Work) -> Result<bool, Error> {
        self.normalize_gaps_with_checkpoint(work, |_, _| {})
    }

    fn normalize_gaps_with_checkpoint(
        &mut self,
        work: &mut Work<'_>,
        checkpoint: impl FnMut(GapCheckpoint, &Self),
    ) -> Result<bool, Error> {
        work.finish()?;
        let original = self.nodes.clone();
        let original_score = self.scorer.pass_state();
        let crossing_cost_used = self.crossing_cost_used.get();
        let non_center_port_cost = self.non_center_port_cost.get();
        let mut gap_work = GapWork {
            work,
            scores: ScoreRollback::AwaitingFirstScore,
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.normalize_gaps_guarded(&original, &mut gap_work, checkpoint)
        }));
        if !matches!(result, Ok(Ok(_))) {
            self.nodes.clone_from_slice(&original);
            if let ScoreRollback::Captured(scores) = gap_work.scores {
                self.edge_length_cache.restore(scores);
            }
            self.scorer.restore_pass_state(original_score);
            self.crossing_cost_used.set(crossing_cost_used);
            self.non_center_port_cost.set(non_center_port_cost);
        }
        result.unwrap_or_else(|panic| resume_unwind(panic))
    }

    fn normalize_gaps_guarded(
        &mut self,
        original_overlaps: &[NodeGeometry],
        work: &mut GapWork<'_, '_>,
        mut checkpoint: impl FnMut(GapCheckpoint, &Self),
    ) -> Result<bool, Error> {
        let mut scopes = Vec::new();
        if let Some(compound) = &self.compound {
            for frame in compound
                .topology
                .container_order()
                .into_iter()
                .filter_map(|i| i.checked_sub(1))
            {
                let scope = self
                    .order
                    .iter()
                    .copied()
                    .filter(|&node| compound.ancestors[node].contains(&frame))
                    .collect::<Vec<_>>();
                scopes.push(scope);
            }
        }
        scopes.push(self.order.to_vec());
        // The forward, reverse and mirrored D2 transactions share the
        // overlap exceptions created at the start of NormalizeGaps.
        let mut accepted = false;
        for mut order in scopes {
            order.sort_unstable_by_key(|&node| {
                (
                    std::cmp::Reverse(self.adjacency[node].len()),
                    self.ranks[node],
                )
            });
            for axis in [Axis::Horizontal, Axis::Vertical] {
                for forwards in [true, false] {
                    let traversal = Traversal { axis, forwards };
                    for &node in &order {
                        checkpoint(GapCheckpoint::CloneGeometry, self);
                        work.work.finish()?;
                        if self.compound.is_none() {
                            self.reduce_gap(node, traversal, true, original_overlaps, work)?;
                            accepted = true;
                            continue;
                        }
                        let before = self.nodes.clone();
                        self.reduce_gap(node, traversal, true, original_overlaps, work)?;
                        // Even a no-op is an accepted transaction if it can
                        // refresh the container bounds and validate.
                        self.wrap_containers();
                        if self.validate_gap_moves(&before, original_overlaps, work.work)? {
                            accepted = true;
                        } else {
                            self.nodes.clone_from_slice(&before);
                        }
                    }
                }
            }
        }
        self.scorer.reset_cached_turn_cost();
        checkpoint(GapCheckpoint::Finish, self);
        work.work.finish()?;
        Ok(accepted)
    }

    fn reduce_gap(
        &mut self,
        behind: usize,
        traversal: Traversal,
        recover_symmetry: bool,
        original_overlaps: &[NodeGeometry],
        work: &mut GapWork<'_, '_>,
    ) -> Result<Option<f64>, Error> {
        let Some(initial_ahead) = self.nearest_connected_ahead(behind, traversal) else {
            return Ok(None);
        };
        let mut blocked = vec![behind];
        if let Some(compound) = &self.compound
            && let Some(herd) = self.scorer.herd_fence(behind)
        {
            blocked.extend(
                compound
                    .siblings(behind)
                    .iter()
                    .copied()
                    .filter(|&sibling| {
                        sibling != behind
                            && !compound.descends_from(initial_ahead, sibling)
                            && self
                                .scorer
                                .herd_fence(sibling)
                                .is_some_and(|peer| peer.side == herd.side)
                    }),
            );
        }
        let connected = self.connected_nodes(initial_ahead, &blocked, false, work.work)?;
        let nearest = self
            .nearest_between(behind, initial_ahead, &connected, traversal)
            .unwrap_or(initial_ahead);
        let before = self.nodes.clone();
        let baseline = GapBaseline {
            rollback: &before,
            overlaps: original_overlaps,
            cost: work.score(self)?,
        };
        let threshold = LARGE_GAP_THRESHOLD * cell_size(&self.nodes);
        let candidates = std::iter::once(behind)
            .chain(self.order.iter().copied().filter(|&node| {
                node != behind
                    && node != nearest
                    && !connected.contains(&node)
                    && self.is_gap_blocker(node, behind, nearest, traversal)
            }))
            .collect::<Vec<_>>();
        let mut accepted_score = None;
        for mut candidate in candidates {
            if let Some(compound) = &self.compound {
                let Some(projected) = compound.project_parent(candidate, compound.parent(nearest))
                else {
                    continue;
                };
                candidate = projected;
            }
            let gap =
                traversal.entry(&self.nodes[nearest]) - traversal.exit(&self.nodes[candidate]);
            if gap <= threshold || gap == IDEAL_GAP_SIZE {
                continue;
            }
            let delta = traversal.delta(IDEAL_GAP_SIZE - gap);
            self.translate(&connected, delta);
            let attempt =
                self.score_gap_trial(behind, &baseline, traversal, recover_symmetry, work);
            match attempt {
                Ok(GapTrial::Accepted(score)) => {
                    accepted_score = Some(score);
                    break;
                }
                Ok(GapTrial::Blocked) => self.nodes.clone_from(&before),
                Ok(GapTrial::NoImprovement) => {
                    self.nodes.clone_from(&before);
                    break;
                }
                Err(error) => {
                    self.nodes.clone_from(&before);
                    return Err(error);
                }
            }
        }
        if self.compound.is_some() {
            let mut score = accepted_score.unwrap_or(baseline.cost);
            let shifted = self.shift_to_frame_side(
                behind,
                nearest,
                traversal,
                original_overlaps,
                &mut score,
                work,
            )?;
            if shifted {
                accepted_score = Some(score);
            }
        }
        Ok(accepted_score)
    }

    fn shift_to_frame_side(
        &mut self,
        mut node: usize,
        ahead: usize,
        traversal: Traversal,
        original_overlaps: &[NodeGeometry],
        score: &mut f64,
        work: &mut GapWork<'_, '_>,
    ) -> Result<bool, Error> {
        let mut moved = false;
        loop {
            let compound = self.compound.as_ref().expect("compound frame packing");
            let Some(frame) = compound.parent(node) else {
                break;
            };
            if compound.parent(ahead) == Some(frame) {
                break;
            }
            let body = &self.nodes[frame];
            let [left, top, right, bottom] = compound_frame_padding(compound.graph, frame, body);
            let current = &self.nodes[node];
            let (side, padding) = match (traversal.axis, traversal.forwards) {
                (Axis::Horizontal, true) => (body.x.round() + body.width.round(), right),
                (Axis::Horizontal, false) => (-body.x.round(), left),
                (Axis::Vertical, true) => (body.y.round() + body.height.round(), bottom),
                (Axis::Vertical, false) => (-body.y.round(), top),
            };
            let gap = side - traversal.exit(current);
            let delta = gap - padding;
            if gap > LARGE_GAP_THRESHOLD * cell_size(&self.nodes) && delta != 0.0 {
                let fallback = compound
                    .siblings(node)
                    .iter()
                    .copied()
                    .filter(|&peer| peer != node)
                    .map(|peer| {
                        traversal.entry(&self.nodes[peer])
                            - traversal.exit(current)
                            - IDEAL_GAP_SIZE
                    })
                    .filter(|&distance| distance > 0.0)
                    .reduce(f64::min);
                for distance in std::iter::once(delta).chain(fallback) {
                    let before = self.nodes.clone();
                    self.translate_subtrees(&[node], traversal.delta(distance));
                    self.wrap_containers();
                    if self.validate_gap_moves(&before, original_overlaps, work.work)? {
                        let trial = work.score(self)?;
                        if precision_compare(trial, *score).is_lt() {
                            *score = trial;
                            moved = true;
                            break;
                        }
                    }
                    self.nodes.clone_from_slice(&before);
                }
            }
            node = frame;
        }
        Ok(moved)
    }

    fn score_gap_trial(
        &mut self,
        behind: usize,
        baseline: &GapBaseline<'_>,
        traversal: Traversal,
        recover_symmetry: bool,
        work: &mut GapWork<'_, '_>,
    ) -> Result<GapTrial, Error> {
        let score = work.score(self)?;
        let mut accepted = score < baseline.cost;
        if recover_symmetry {
            let forward = self.nodes.clone();
            let reverse =
                self.reduce_gap(behind, traversal.reverse(), false, baseline.overlaps, work)?;
            if reverse.is_some_and(|reverse| reverse < score && reverse < baseline.cost) {
                self.wrap_containers();
                if self.validate_gap_moves(&forward, baseline.overlaps, work.work)? {
                    accepted = true;
                } else {
                    self.nodes.clone_from(&forward);
                }
            } else {
                self.nodes.clone_from(&forward);
            }
        }
        if !accepted {
            return Ok(GapTrial::NoImprovement);
        }
        self.wrap_containers();
        if !self.validate_gap_moves(baseline.rollback, baseline.overlaps, work.work)? {
            return Ok(GapTrial::Blocked);
        }
        // The upstream routine returns the forward score even if reversing
        // the other side also became part of the committed move.
        Ok(GapTrial::Accepted(score))
    }

    fn validate_gap_moves(
        &self,
        before: &[NodeGeometry],
        original_overlaps: &[NodeGeometry],
        work: &mut Work,
    ) -> Result<bool, Error> {
        let moving = self
            .nodes
            .iter()
            .zip(before)
            .enumerate()
            .filter_map(|(index, (new, old))| (new.x != old.x || new.y != old.y).then_some(index))
            .collect::<Vec<_>>();
        self.validate_move(original_overlaps, &moving, work)
    }

    fn nearest_connected_ahead(&self, behind: usize, traversal: Traversal) -> Option<usize> {
        let trailing = traversal.exit(&self.nodes[behind]);
        self.adjacency[behind]
            .iter()
            .copied()
            .filter(|&node| traversal.entry(&self.nodes[node]) >= trailing)
            .min_by(|&a, &b| {
                traversal
                    .entry(&self.nodes[a])
                    .total_cmp(&traversal.entry(&self.nodes[b]))
            })
    }

    fn nearest_between(
        &self,
        behind: usize,
        ahead: usize,
        connected: &[usize],
        traversal: Traversal,
    ) -> Option<usize> {
        let trailing = &self.nodes[behind];
        let leading = &self.nodes[ahead];
        let across = traversal.axis.opposite();
        connected
            .iter()
            .copied()
            .filter(|&node| {
                if node == behind
                    || node == ahead
                    || self.compound.as_ref().is_some_and(|compound| {
                        compound.parent(node) != compound.shared_parent(behind, ahead)
                    })
                {
                    return false;
                }
                let body = &self.nodes[node];
                let gap = oriented_body_gap(trailing, body, self.gaps[behind][node]);
                end(across, body) >= start(across, trailing) - gap
                    && start(across, body) <= end(across, trailing) + gap
                    && traversal.exit(body) >= traversal.exit(trailing)
                    && traversal.entry(body) <= traversal.entry(leading)
            })
            .min_by(|&a, &b| {
                traversal
                    .entry(&self.nodes[a])
                    .total_cmp(&traversal.entry(&self.nodes[b]))
            })
    }

    fn is_gap_blocker(
        &self,
        node: usize,
        behind: usize,
        ahead: usize,
        traversal: Traversal,
    ) -> bool {
        let body = &self.nodes[node];
        let trailing = &self.nodes[behind];
        let leading = &self.nodes[ahead];
        let across = traversal.axis.opposite();
        traversal.entry(body) >= traversal.exit(trailing)
            && traversal.exit(body) <= traversal.entry(leading)
            && start(across, body) <= start(across, trailing).max(start(across, leading))
            && end(across, body) >= end(across, trailing).min(end(across, leading))
    }
}
