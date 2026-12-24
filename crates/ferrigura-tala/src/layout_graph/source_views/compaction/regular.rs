// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{compaction,moves}.go.

use std::cmp::Ordering;

use super::{
    AxisGeometry, AxisPass, CompactionAxis, GraphArena, GuardedOptimizerError, ViewId,
    candidates::CandidateMoves,
    shifts::{CompactionCost, CompactionScoreRequest, ScoreCompaction, ShiftOptions},
    source_mul_add,
};
use crate::{
    Error, Point,
    layout_graph::source_views::SourceEdgeAbduction,
    limits::{
        Cancellation, MAX_OPTIMIZATION_WORK_UNITS, OptimizationError, OptimizationWorkGuard,
        WorkError, WorkErrorKind,
    },
};

mod schedule;

#[cfg(test)]
mod tests;
pub(crate) use schedule::{CompactionPolicy, CompactionSchedule};

const PASSES_PER_SWEEP: usize = 20;

#[derive(Clone, Copy)]
pub(crate) struct RegularCompaction<'a> {
    pub(crate) axis: CompactionAxis,
    pub(crate) include_sizes: bool,
    pub(crate) factor: f64,
    pub(crate) edge_abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) move_work_limit: u64,
}

#[derive(Default)]
struct CandidateScores {
    edge_length: Option<f64>,
    sized_terms: Option<[f64; 2]>,
}

struct NodeSweep<'a, 'c> {
    geometry: AxisGeometry,
    factor: f64,
    behind: &'a [Vec<usize>],
    abductions: Option<&'a [SourceEdgeAbduction]>,
    cancellation: Cancellation<'c>,
}

impl GraphArena {
    /// Runs the source non-transition Compaction as one atomic placement stage.
    /// The caller supplies the live source score operators used by both sweeps.
    pub(crate) fn compact_source_layout_axis(
        &mut self,
        view: ViewId,
        options: RegularCompaction<'_>,
        cancellation: Cancellation<'_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<(), Error> {
        let geometry = AxisGeometry {
            axis: options.axis,
            include_sizes: options.include_sizes,
        };
        let pass = AxisPass {
            geometry,
            factor: options.factor,
            transition: false,
        };
        self.compaction_with(view, pass, cancellation, |arena, behind| {
            let options_for_shifts = ShiftOptions {
                geometry,
                factor: options.factor,
                behind,
                edge_abductions: options.edge_abductions,
                cancellation,
            };
            for _ in 0..PASSES_PER_SWEEP {
                if !arena.shift_compaction_subgraphs(view, options_for_shifts, score)? {
                    break;
                }
            }
            let limit = match options.move_work_limit {
                1..=MAX_OPTIMIZATION_WORK_UNITS => options.move_work_limit,
                _ => MAX_OPTIMIZATION_WORK_UNITS,
            };
            let mut work = OptimizationWorkGuard::new(cancellation, "CompactionMoves", limit)
                .map_err(OptimizationError::into_layout_error)?;
            let sweep = NodeSweep {
                geometry,
                factor: options.factor,
                behind,
                abductions: options.edge_abductions,
                cancellation,
            };
            for _ in 0..PASSES_PER_SWEEP {
                if !arena.compact_source_nodes(view, &sweep, &mut work, score)? {
                    break;
                }
            }
            if cancellation.reason().is_some() {
                return Err(Error::Cancelled);
            }
            Ok(())
        })
    }

    fn compact_source_nodes(
        &mut self,
        view: ViewId,
        sweep: &NodeSweep<'_, '_>,
        work: &mut OptimizationWorkGuard<'_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<bool, Error> {
        let ordered = self.ordered_compaction_nodes(view, sweep.geometry)?;
        let mut changed = false;
        for node in ordered {
            if self.ordered_graph.nodes[node].fixed_top_left.is_some() {
                continue;
            }
            let mut candidates = self.compaction_candidates(
                view,
                node,
                0,
                CandidateMoves {
                    geometry: sweep.geometry,
                    factor: sweep.factor,
                    incoming: &sweep.behind[node],
                    cancellation: sweep.cancellation,
                },
            )?;
            candidates.push(self.node_state[node].top_left.ok_or(Error::InvalidGraph)?);
            changed |= self
                .move_source_compaction_node(view, node, &candidates, sweep, work, score)
                .map_err(GuardedOptimizerError::into_layout_error)?;
        }
        Ok(changed)
    }

    fn move_source_compaction_node(
        &mut self,
        view: ViewId,
        node: usize,
        candidates: &[Point],
        sweep: &NodeSweep<'_, '_>,
        work: &mut OptimizationWorkGuard<'_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<bool, GuardedOptimizerError> {
        #[cfg(test)]
        tests::observe_move_start(self);
        work.finish()?;
        let cell = self.view(view).cell_size;
        let sized = sweep.geometry.include_sizes;
        let symmetry_cost = cell * self.ordered_graph.nodes[node].incident_edges.len() as f64;
        let current = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let mut best = (f64::INFINITY, current);
        let mut fixed = self.optimizer_fixed_origin(view, self.owning_container(node), work)?;
        if !sized && let Some(fixed) = fixed.as_mut() {
            fixed.x = (fixed.x / cell).round();
            fixed.y = (fixed.y / cell).round();
        }

        // Behind the last other position, an unrivaled current position needs no score.
        let rivals = if self.compaction_scores_are_pure(view, sweep.cancellation) {
            candidates
                .iter()
                .rposition(|&point| point != current)
                .map_or(0, |index| index + 1)
        } else {
            candidates.len()
        };
        let mut unrivaled = false;
        let mut previous: Option<CandidateScores> = None;
        for (index, &point) in candidates.iter().enumerate() {
            work.step()?;
            if fixed.is_some_and(|origin| point.x < origin.x || point.y < origin.y)
                || (point != current && !self.optimizer_can_move(node, point, sized, work)?)
            {
                previous = None;
                continue;
            }
            let unmoved = self.node_state[node].top_left == Some(point);
            self.optimizer_move_node_abs(node, point, work)?;
            self.charge_optimizer_scoring(
                node,
                sweep.abductions.map_or(0, <[_]>::len),
                sized,
                work,
            )?;
            unrivaled |= index >= rivals && best.0 == f64::INFINITY;
            if unrivaled {
                best = (0.0, point);
                continue;
            }
            if !unmoved {
                previous = None;
            }
            let terms = previous.get_or_insert_with(CandidateScores::default);
            let mut edge_length = terms.with_edge_length(self, view, node, sweep, score)?;
            if sized {
                if best.0 != f64::INFINITY
                    && precision_compare(edge_length - symmetry_cost, best.0).is_gt()
                {
                    continue;
                }
                let [crossing, symmetry] =
                    terms.with_sized_terms(self, view, node, sweep, score)?;
                edge_length += crossing;
                edge_length = source_mul_add(-symmetry, symmetry_cost, edge_length);
            }
            let relation = precision_compare(edge_length, best.0);
            if relation.is_lt() || (relation.is_eq() && point == current) {
                best = (edge_length, point);
            }
        }

        if let Some(reason) = sweep.cancellation.reason() {
            return Err(WorkError {
                location: "EdgeLength",
                kind: WorkErrorKind::Cancelled(reason),
            }
            .into());
        }
        if best.0 == f64::INFINITY {
            return Err(Error::InvalidGraph.into());
        }
        self.optimizer_move_node_abs(node, best.1, work)?;
        work.finish()?;
        Ok(self.node_state[node].top_left != Some(current))
    }
}

impl CandidateScores {
    fn with_edge_length(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        node: usize,
        sweep: &NodeSweep<'_, '_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<f64, GuardedOptimizerError> {
        if let Some(value) = self.edge_length {
            return Ok(value);
        }
        let value = sweep.score_node(
            arena,
            view,
            node,
            CompactionCost::NodeEdgeLength {
                include_sizes: sweep.geometry.include_sizes,
            },
            score,
        )?;
        self.edge_length = Some(value);
        Ok(value)
    }

    fn with_sized_terms(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        node: usize,
        sweep: &NodeSweep<'_, '_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<[f64; 2], GuardedOptimizerError> {
        if let Some(values) = self.sized_terms {
            return Ok(values);
        }
        let crossing =
            sweep.score_node(arena, view, node, CompactionCost::ColumnCrossing, score)?;
        let symmetry = sweep.score_node(arena, view, node, CompactionCost::NodeSymmetry, score)?;
        let values = [crossing, symmetry];
        self.sized_terms = Some(values);
        Ok(values)
    }
}

impl NodeSweep<'_, '_> {
    fn score_node(
        &self,
        arena: &mut GraphArena,
        view: ViewId,
        node: usize,
        cost: CompactionCost,
        score: &mut dyn ScoreCompaction,
    ) -> Result<f64, GuardedOptimizerError> {
        score.score(
            arena,
            CompactionScoreRequest {
                view,
                nodes: std::slice::from_ref(&node),
                edge_abductions: self.abductions,
                cost,
            },
            self.cancellation,
        )
    }
}

fn precision_compare(a: f64, b: f64) -> Ordering {
    if (a - b).abs() < 0.0001 {
        Ordering::Equal
    } else if a < b {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}
