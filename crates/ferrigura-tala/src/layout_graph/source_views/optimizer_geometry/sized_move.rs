// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_move.go.

use crate::geometry::source_mul_add;

use std::cmp::Ordering;

use super::{
    candidate_motion::MovementChildRows,
    score_memo::{CandidateMemo, CandidateScore, ScoreLevel, SizedScoring},
    spatial_index::OptimizerSpatialIndex,
    *,
};
use crate::geometry::Box;
use crate::layout_graph::source_views::{
    SourceEdgeAbduction,
    container_padding::CONTAINER_PADDING,
    scoring::{PositionedScoreSweep, SourceEdgeLengthOptions, SymmetrySweep},
};
use crate::limits::{Cancellation, WorkErrorKind};
use crate::sizeless::precision_compare;

#[derive(Clone, Copy)]
pub(crate) struct SizedMoveRequest<'a> {
    pub(crate) view: ViewId,
    pub(crate) node: usize,
    pub(crate) abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) obstacles: &'a [Box],
    pub(crate) fixed_origin: Option<Point>,
    pub(crate) must_improve: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct CurrentSizedScore {
    pub(crate) location: Point,
    pub(crate) edge_length: f64,
    pub(crate) full: Option<[f64; 2]>,
}

pub(crate) struct SizedMoveOutcome {
    pub(crate) moved: bool,
    pub(crate) exact: bool,
    pub(crate) current_score: Option<CurrentSizedScore>,
}

#[derive(Default)]
pub(crate) struct SizedMoveScratch {
    movement: OptimizerCandidateMovement,
    raw_without_search: bool,
    #[cfg(test)]
    pub(super) force_stepped: bool,
    #[cfg(test)]
    pub(in crate::layout_graph::source_views) trial_changed: bool,
}

/// A raw optimization can reach an absent point after its optional baseline
/// score. Authored engine input is validated before this internal boundary.
#[derive(Debug)]
pub(super) struct MissingRawOrigin;

impl SizedMoveScratch {
    pub(super) fn use_raw_without_search(&mut self, children: MovementChildRows) {
        self.raw_without_search = true;
        self.movement.set_source_children(children);
    }

    pub(crate) fn move_best(
        &mut self,
        arena: &mut GraphArena,
        index: &mut OptimizerSpatialIndex,
        input: SizedMoveRequest<'_>,
        points: &[Point],
        scoring: SizedScoring<'_, '_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<SizedMoveOutcome, GuardedOptimizerError> {
        #[cfg(test)]
        {
            self.trial_changed = false;
        }
        let state = arena
            .node_state
            .get(input.node)
            .ok_or(Error::InvalidGraph)?;
        let original = state.top_left;
        if original.is_none() && !self.raw_without_search {
            return Err(Error::InvalidGraph.into());
        }
        let moves_descendants = state.is_container
            || state.is_cluster_vessel
            || arena.sequences(input.view).contains_key(&input.node);
        let mut counted =
            !self.raw_without_search && index.counted_for(arena, input.view, input.node);
        #[cfg(test)]
        {
            counted &= !self.force_stepped;
        }
        if counted && moves_descendants {
            counted = self
                .movement
                .descendants_outside(arena, input.view, input.node);
        }
        let obstacles_known = index.take_obstacles(arena, input.view, input.node) && counted;
        let leaf = counted && !moves_descendants;
        let cancellation = scoring.cancellation;
        let mut memo = scoring
            .memo
            .filter(|_| leaf)
            .and_then(|memo| CandidateMemo::new(memo, arena, input.node, cancellation));
        let mut sweep = Sweep {
            arena,
            index,
            input,
            original,
            points,
            counted,
            obstacles_known,
            scorer: PositionedScoreSweep::new(
                input.node,
                SourceEdgeLengthOptions {
                    abductions: input.abductions,
                    ..SourceEdgeLengthOptions::POSITIONED
                },
            ),
            symmetry: SymmetrySweep::new(input.node, input.abductions),
            pending: 0,
            segment: 0,
        };
        let mut current = None;
        let mut least = f64::INFINITY;
        let symmetry_cost = sweep.arena.view(input.view).cell_size
            * sweep.arena.ordered_graph.nodes[input.node]
                .incident_edges
                .len() as f64;
        if input.must_improve {
            sweep.charge_scoring(work)?;
            let known = memo
                .as_mut()
                .zip(original)
                .map_or_else(CandidateScore::default, |(memo, original)| {
                    memo.lookup(original)
                });
            if let Some(memo) = &mut memo {
                memo.verify(sweep.arena, input.abductions, known, [symmetry_cost, least]);
            }
            let baseline = sweep.edge_length(known, None, cancellation)?;
            let extra = sweep.score_geometry(known, cancellation)?;
            if let Some((memo, original)) = memo.as_mut().zip(original) {
                memo.store(original, full_score(baseline, extra));
            }
            if leaf {
                current = Some(CurrentSizedScore {
                    location: original.expect("a counted leaf has a position"),
                    edge_length: baseline,
                    full: Some(extra),
                });
            }
            least = total_score(baseline, extra, symmetry_cost);
        }
        let original = original.unwrap_or_else(|| std::panic::panic_any(MissingRawOrigin));
        self.movement.capture(sweep.arena, input.node, work)?;
        let action = catch_unwind(AssertUnwindSafe(|| {
            let mut best = original;
            for (position, &point) in points.iter().enumerate() {
                if !sweep.can_place(position, work)? {
                    continue;
                }
                sweep.flush(position, true, work)?;
                self.movement.move_abs(sweep.arena, point, work)?;
                #[cfg(test)]
                {
                    self.trial_changed |= sweep.position()? != original;
                }
                sweep.charge_scoring(work)?;
                let at_original = point == original;
                let need_full =
                    leaf && at_original && current.is_none_or(|value| value.full.is_none());
                let bound = (!need_full).then_some([symmetry_cost, least]);
                let location = sweep.position()?;
                let known = memo
                    .as_mut()
                    .map_or_else(CandidateScore::default, |memo| memo.lookup(location));
                if let Some(memo) = &mut memo {
                    memo.verify(sweep.arena, input.abductions, known, [symmetry_cost, least]);
                }
                let edge_length = sweep.edge_length(known, bound, cancellation)?;
                let discarded = above_score(edge_length, [symmetry_cost, least]);
                if let Some(memo) = &mut memo {
                    let level = if discarded && !need_full {
                        ScoreLevel::LowerBound
                    } else {
                        ScoreLevel::EdgeLength
                    };
                    memo.store(
                        location,
                        CandidateScore {
                            level,
                            length: edge_length,
                            extra: [0.0; 2],
                        },
                    );
                }
                if discarded {
                    if leaf && at_original && current.is_none() {
                        current = Some(CurrentSizedScore {
                            location,
                            edge_length,
                            full: None,
                        });
                    }
                    continue;
                }
                let extra = sweep.score_geometry(known, cancellation)?;
                if let Some(memo) = &mut memo {
                    memo.store(location, full_score(edge_length, extra));
                }
                if leaf && at_original && current.is_none_or(|value| value.full.is_none()) {
                    current = Some(CurrentSizedScore {
                        location,
                        edge_length,
                        full: Some(extra),
                    });
                }
                let score = total_score(edge_length, extra, symmetry_cost);
                let score = sweep.with_obstacles(score, work)?;
                match precision_compare(score, least) {
                    Ordering::Less => {
                        least = score;
                        best = point;
                    }
                    Ordering::Equal if at_original => {
                        least = score;
                        best = point;
                    }
                    _ => {}
                }
            }
            sweep.flush(points.len().saturating_sub(1), true, work)?;
            if let Some(reason) = cancellation.reason() {
                return Err(WorkError {
                    location: "EdgeLength",
                    kind: WorkErrorKind::Cancelled(reason),
                }
                .into());
            }
            if least == f64::INFINITY {
                return Err(Error::UnsupportedGraph.into());
            }
            self.movement.move_abs(sweep.arena, best, work)?;
            let moved = sweep.position()? != original;
            Ok(SizedMoveOutcome {
                moved,
                exact: self.movement.exact(sweep.arena),
                current_score: if moved { None } else { current },
            })
        }));
        if !matches!(action, Ok(Ok(_))) {
            self.movement.restore(sweep.arena);
        }
        match action {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }
}

struct Sweep<'a, 'b> {
    arena: &'a mut GraphArena,
    index: &'a mut OptimizerSpatialIndex,
    input: SizedMoveRequest<'b>,
    original: Option<Point>,
    points: &'b [Point],
    counted: bool,
    obstacles_known: bool,
    scorer: PositionedScoreSweep<'b>,
    symmetry: SymmetrySweep<'b>,
    pending: u64,
    segment: usize,
}

impl Sweep<'_, '_> {
    fn position(&self) -> Result<Point, Error> {
        self.arena.node_state[self.input.node]
            .top_left
            .ok_or(Error::InvalidGraph)
    }

    fn can_place(
        &mut self,
        index: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let point = self.points[index];
        if self.counted {
            self.pending += 1;
        } else {
            work.step()?;
        }
        if self.below_floor(point) {
            return Ok(false);
        }
        if Some(point) == self.original {
            return Ok(true);
        }
        if self.counted {
            if let Some((allowed, units)) = self.index.count_movement_check(
                self.arena,
                self.input.view,
                self.input.node,
                point,
                self.obstacles_known,
                work.location(),
            ) {
                self.pending += units;
                return Ok(allowed);
            }
            self.flush(index, false, work)?;
        }
        self.index
            .can_move(self.arena, self.input.view, self.input.node, point, work)
    }

    fn below_floor(&self, point: Point) -> bool {
        self.input
            .fixed_origin
            .is_some_and(|floor| point.x < floor.x || point.y < floor.y)
    }

    fn flush(
        &mut self,
        end: usize,
        last_checked: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let units = std::mem::take(&mut self.pending);
        if units == 0 {
            return Ok(());
        }
        let start = std::mem::replace(&mut self.segment, end + 1);
        match work.add(units) {
            Ok(()) => return Ok(()),
            Err(error)
                if matches!(
                    error.kind,
                    OptimizationErrorKind::Limit(_) | OptimizationErrorKind::ArithmeticOverflow
                ) => {}
            Err(error) => return Err(error.into()),
        }
        for index in start..=end {
            work.step()?;
            if index == end && !last_checked {
                break;
            }
            let point = self.points[index];
            if Some(point) != self.original && !self.below_floor(point) {
                self.index
                    .can_move(self.arena, self.input.view, self.input.node, point, work)?;
            }
        }
        Ok(())
    }

    fn charge_scoring(
        &self,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        Ok(self.arena.charge_optimizer_scoring(
            self.input.node,
            self.input
                .abductions
                .map_or(0, <[SourceEdgeAbduction]>::len),
            true,
            work,
        )?)
    }

    fn edge_length(
        &mut self,
        known: CandidateScore,
        bound: Option<[f64; 2]>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, GuardedOptimizerError> {
        if known.level >= ScoreLevel::EdgeLength
            || (known.level == ScoreLevel::LowerBound
                && bound.is_some_and(|bound| above_score(known.length, bound)))
        {
            return Ok(known.length);
        }
        Ok(self.scorer.score(self.arena, cancellation, bound)?)
    }

    fn score_geometry(
        &mut self,
        known: CandidateScore,
        cancellation: Cancellation<'_>,
    ) -> Result<[f64; 2], GuardedOptimizerError> {
        if known.level == ScoreLevel::All {
            return Ok(known.extra);
        }
        let node = self.input.node;
        let abductions = self.input.abductions;
        let columns = self
            .arena
            .source_column_crossing_cost(node, abductions, cancellation)?;
        let symmetry = self.symmetry.score(self.arena, cancellation)?;
        Ok([columns, symmetry])
    }

    fn with_obstacles(
        &mut self,
        mut score: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<f64, GuardedOptimizerError> {
        let Some(rect) = self.arena.node_box(self.input.node)? else {
            return Err(Error::InvalidGraph.into());
        };
        for &obstacle in self.input.obstacles {
            work.step()?;
            if obstacle.x == -CONTAINER_PADDING && obstacle.y == -CONTAINER_PADDING {
                continue;
            }
            if rect.x < obstacle.right()
                && rect.right() > obstacle.x
                && rect.y < obstacle.bottom()
                && rect.bottom() > obstacle.y
            {
                score += 3.0 * self.arena.source_turn_cost(self.input.view);
            }
        }
        Ok(score)
    }
}

fn above_score(score: f64, [offset, bound]: [f64; 2]) -> bool {
    bound != f64::INFINITY && precision_compare(score - offset, bound) == Ordering::Greater
}

fn full_score(length: f64, extra: [f64; 2]) -> CandidateScore {
    CandidateScore {
        level: ScoreLevel::All,
        length,
        extra,
    }
}

fn total_score(edge_length: f64, [columns, symmetry]: [f64; 2], symmetry_cost: f64) -> f64 {
    source_mul_add(-symmetry, symmetry_cost, edge_length + columns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::source_views::tests::arena;
    use crate::limits::MAX_OPTIMIZATION_WORK_UNITS;

    #[test]
    fn source_sized_sweep_moves_to_the_best_unoccupied_candidate() {
        let mut graph = arena(5, &[[0, 4], [1, 4], [2, 4], [3, 4]]);
        for (slot, [x, y]) in [
            [100.0, 0.0],
            [0.0, 100.0],
            [200.0, 100.0],
            [100.0, 200.0],
            [0.0, 0.0],
        ]
        .into_iter()
        .enumerate()
        {
            graph.ordered_graph.nodes[slot].width = 50.0;
            graph.ordered_graph.nodes[slot].height = 50.0;
            graph.node_state[slot].top_left = Some(Point { x, y });
        }
        let view = graph.root();
        graph.compute_cell_size(view);
        let mut scratch = SizedMoveScratch::default();
        let mut index = OptimizerSpatialIndex::default();
        let input = SizedMoveRequest {
            view,
            node: 4,
            abductions: None,
            obstacles: &[],
            fixed_origin: None,
            must_improve: false,
        };
        let mut work = OptimizationWorkGuard::new(
            Cancellation::None,
            "LocalOptimize",
            MAX_OPTIMIZATION_WORK_UNITS,
        )
        .unwrap();
        assert!(
            !scratch
                .move_best(
                    &mut graph,
                    &mut index,
                    input,
                    &[Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 100.0 }],
                    Cancellation::None.into(),
                    &mut work
                )
                .unwrap()
                .moved
        );
        assert!(
            scratch
                .move_best(
                    &mut graph,
                    &mut index,
                    input,
                    &[
                        Point { x: 300.0, y: 200.0 },
                        Point { x: 400.0, y: 200.0 },
                        Point { x: 350.0, y: 200.0 }
                    ],
                    Cancellation::None.into(),
                    &mut work
                )
                .unwrap()
                .moved
        );
        assert_eq!(
            graph.node_state[4].top_left,
            Some(Point { x: 350.0, y: 200.0 })
        );
    }
}
