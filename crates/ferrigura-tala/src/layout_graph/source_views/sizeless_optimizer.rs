// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sizeless_optimizer.go.

use crate::geometry::source_mul_add;

use std::cmp::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::optimizer_geometry::{GuardedOptimizerError, OptimizerCandidateMovement};
use super::optimizer_snapshot::OptimizerMutationSnapshot;
use super::scoring::SizelessScoreSweep;
use super::{GraphArena, ViewId};
use crate::go_rand::GoRand;
use crate::layout_graph::{MAX_NODES, geometry::go_max};
use crate::limits::{
    Cancellation, MAX_OPTIMIZATION_WORK_UNITS, OptimizationWorkGuard, WorkError, WorkErrorKind,
};
use crate::sizeless::precision_compare;
use crate::{Error, Point};

#[cfg(test)]
mod matrix;
mod occupancy;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
use occupancy::Occupancy;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceSizelessPassInput, source_sizeless_pass_checkpoint};

pub(crate) struct SourceSizelessOptimizer {
    view: ViewId,
    nodes: Vec<usize>,
    occupied: Occupancy,
    snapshot: OptimizerMutationSnapshot,
    movement: OptimizerCandidateMovement,
    neighbors: Vec<usize>,
    points: Vec<Point>,
    #[cfg(test)]
    trial_changed: bool,
    #[cfg(test)]
    force_copy_occupancy: bool,
}

impl SourceSizelessOptimizer {
    pub(crate) fn new(
        arena: &GraphArena,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, GuardedOptimizerError> {
        let mut occupied = Occupancy::default();
        let admitted = arena.prepare_sizeless_optimizer_with(view, cancellation, || {
            occupied.reset(positioned_nodes(arena, view));
        })?;
        let nodes = arena
            .view(view)
            .nodes
            .iter()
            .zip(admitted)
            .filter_map(|(&node, admitted)| admitted.then_some(node))
            .collect();
        Ok(Self {
            view,
            nodes,
            occupied,
            snapshot: OptimizerMutationSnapshot::default(),
            movement: OptimizerCandidateMovement::default(),
            neighbors: Vec::new(),
            points: Vec::new(),
            #[cfg(test)]
            trial_changed: false,
            #[cfg(test)]
            force_copy_occupancy: false,
        })
    }

    pub(crate) fn idle(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(crate) fn reset_occupied(&mut self, arena: &GraphArena) {
        self.occupied.reset(positioned_nodes(arena, self.view));
    }

    pub(crate) fn optimize(
        &mut self,
        arena: &mut GraphArena,
        temperature: f64,
        rng: &mut GoRand,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = OptimizationWorkGuard::new(
            cancellation,
            "sizelessOptimizer.optimize",
            MAX_OPTIMIZATION_WORK_UNITS,
        )
        .map_err(|error| error.into_layout_error())?;
        self.optimize_transaction(arena, temperature, rng, cancellation, &mut work)
            .map_err(GuardedOptimizerError::into_layout_error)
    }

    fn optimize_transaction(
        &mut self,
        arena: &mut GraphArena,
        temperature: f64,
        rng: &mut GoRand,
        cancellation: Cancellation<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let mut started = false;
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.snapshot.capture(arena, self.view, work)?;
            let finite = |point: Point| point.x.is_finite() && point.y.is_finite();
            let finite_positions = positioned_nodes(arena, self.view)
                .all(|(_, point)| finite(point))
                && self
                    .nodes
                    .iter()
                    .all(|&node| arena.node_state[node].top_left.is_some_and(finite));
            #[cfg(test)]
            let finite_positions = finite_positions && !self.force_copy_occupancy;
            self.occupied.begin(finite_positions, work)?;
            started = true;
            self.optimize_guarded(arena, temperature, rng, cancellation, work)?;
            work.finish()?;
            Ok(())
        }));
        if started {
            let complete = matches!(result, Ok(Ok(())));
            if !complete {
                self.snapshot.restore(arena);
            }
            self.occupied.finish(complete);
        }
        self.snapshot.release();
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn optimize_guarded(
        &mut self,
        arena: &mut GraphArena,
        temperature: f64,
        rng: &mut GoRand,
        cancellation: Cancellation<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        if self.nodes.len() > MAX_NODES {
            return Err(Error::WorkLimit.into());
        }
        let mut indices = Vec::with_capacity(self.nodes.len());
        for index in 0..self.nodes.len() {
            work.step()?;
            indices.push(index);
        }
        rng.shuffle(&mut indices, || work.step())?;
        let mut scorer = SizelessScoreSweep::default();
        let mut peer_scorer = SizelessScoreSweep::default();
        for index in indices {
            work.step()?;
            let node = self.nodes[index];
            let original = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            self.occupied.delete(original);
            let median = self.median(arena, node, temperature, rng, work)?;
            let distance = self.nearest_distance(arena, node, median, work)?;
            self.placement_points(arena, node, median, distance, work)?;
            rng.shuffle(&mut self.points, || work.step())?;
            scorer.turn_to(node);
            let moved = self.move_node_to_best(arena, &mut scorer, cancellation, work)?;
            if !moved
                && let Some(peer) = self.best_swap(
                    arena,
                    [&mut scorer, &mut peer_scorer],
                    rng,
                    cancellation,
                    work,
                )?
            {
                arena.optimizer_swap_positions([node, peer], work, false, |_, _| Ok(()))?;
                self.occupied.insert(
                    arena.node_state[peer].top_left.ok_or(Error::InvalidGraph)?,
                    peer,
                );
            }
            self.occupied.insert(
                arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?,
                node,
            );
        }
        work.finish()?;
        Ok(())
    }

    fn median(
        &mut self,
        arena: &GraphArena,
        node: usize,
        temperature: f64,
        rng: &mut GoRand,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Point, GuardedOptimizerError> {
        let median = arena.optimizer_sizeless_median(node, &mut self.neighbors, work)?;
        let floor = sized_floor(arena, self.view, node, work)?;
        let mut perturb = |median: f64, floor: Option<f64>| {
            let start = floor
                .filter(|&floor| median < floor)
                .map_or(median, |floor| floor + temperature);
            let value = start + source_mul_add(rng.float64(), 2.0 * temperature, -temperature);
            floor.map_or(value, |floor| go_max(value, floor)).round()
        };
        Ok(Point {
            x: perturb(median.x, floor.map(|point| point.x)),
            y: perturb(median.y, floor.map(|point| point.y)),
        })
    }

    fn nearest_distance(
        &self,
        arena: &GraphArena,
        node: usize,
        median: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<i32, GuardedOptimizerError> {
        let floor = rounded_floor(arena, node, work)?;
        for distance in 0_i32..=100 {
            work.step()?;
            for x in (-distance..=distance).rev() {
                work.step()?;
                let y = f64::from(distance - x.abs());
                let x = median.x + f64::from(x);
                if (y != 0.0 && self.available(Point { x, y: median.y - y }, floor))
                    || self.available(Point { x, y: median.y + y }, floor)
                {
                    return Ok(distance);
                }
            }
        }
        Err(Error::UnsupportedGraph.into())
    }

    fn placement_points(
        &mut self,
        arena: &GraphArena,
        node: usize,
        median: Point,
        nearest: i32,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let distance = nearest + 1;
        let count = usize::try_from(2 * distance * (distance + 1) + 2).expect("bounded diamond");
        self.points.clear();
        if self.points.capacity() < count {
            self.points = Vec::with_capacity(count);
        }
        let floor = rounded_floor(arena, node, work)?;
        for x in (-distance..=distance).rev() {
            work.step()?;
            for y in 0..=distance - x.abs() {
                work.step()?;
                let x = median.x + f64::from(x);
                let y = f64::from(y);
                let above = Point { x, y: median.y - y };
                let below = Point { x, y: median.y + y };
                if y != 0.0 && self.available(above, floor) {
                    self.points.push(above);
                }
                if self.available(below, floor) {
                    self.points.push(below);
                }
            }
        }
        Ok(())
    }

    fn available(&self, point: Point, floor: Option<Point>) -> bool {
        !floor.is_some_and(|floor| point.x < floor.x || point.y < floor.y)
            && self.occupied.get(point).is_none()
    }

    fn move_node_to_best(
        &mut self,
        arena: &mut GraphArena,
        scorer: &mut SizelessScoreSweep,
        cancellation: Cancellation<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let node = scorer.node();
        let original = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let mut best = original;
        let mut least = f64::INFINITY;
        self.movement.capture(arena, node, work)?;
        let result = (|| {
            for &point in &self.points {
                work.step()?;
                self.movement.move_abs(arena, point, work)?;
                #[cfg(test)]
                {
                    self.trial_changed |= arena.node_state[node].top_left != Some(original);
                }
                let score = score(arena, scorer, cancellation, work)?;
                match precision_compare(score, least) {
                    Ordering::Less => {
                        best = point;
                        least = score;
                    }
                    Ordering::Equal if point == original => {
                        best = point;
                        least = score;
                    }
                    _ => {}
                }
            }
            check_scoring(cancellation)?;
            if least == f64::INFINITY {
                return Err(Error::UnsupportedGraph.into());
            }
            self.movement.move_abs(arena, best, work)?;
            Ok(arena.node_state[node].top_left != Some(original))
        })();
        if result.is_err() {
            self.movement.restore(arena);
        }
        result
    }

    fn best_swap(
        &self,
        arena: &mut GraphArena,
        [scorer, peer_scorer]: [&mut SizelessScoreSweep; 2],
        rng: &mut GoRand,
        cancellation: Cancellation<'_>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<usize>, GuardedOptimizerError> {
        let node = scorer.node();
        let mut least = score(arena, scorer, cancellation, work)?;
        let mut best = None;
        let mut candidates = self.swap_candidates(arena, node, work)?;
        rng.shuffle(&mut candidates, || work.step())?;
        for peer in candidates {
            work.step()?;
            peer_scorer.turn_to(peer);
            let current = score(arena, peer_scorer, cancellation, work)?;
            let mut own = 0.0;
            let mut other = 0.0;
            arena.optimizer_swap_positions([node, peer], work, true, |arena, work| {
                own = score(arena, scorer, cancellation, work)?;
                if precision_compare(own, least) == Ordering::Less {
                    other = score(arena, peer_scorer, cancellation, work)?;
                }
                Ok(())
            })?;
            if precision_compare(own, least) == Ordering::Less
                && precision_compare(other, current) != Ordering::Greater
            {
                least = own;
                best = Some(peer);
            }
        }
        check_scoring(cancellation)?;
        Ok(best)
    }

    fn swap_candidates(
        &self,
        arena: &GraphArena,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Vec<usize>, GuardedOptimizerError> {
        let origin = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let mut candidates = Vec::with_capacity(4);
        let mut failure = None;
        // Go tests all four locations and reports the last error it encountered.
        for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
            let trial = (|| {
                work.step()?;
                let peer = self.occupied.get(Point {
                    x: origin.x + dx,
                    y: origin.y + dy,
                });
                if let Some(peer) = peer
                    && arena.optimizer_can_optimize_sizeless(self.view, peer, work)?
                {
                    candidates.push(peer);
                }
                Ok::<(), GuardedOptimizerError>(())
            })();
            if let Err(error) = trial {
                failure = Some(error);
            }
        }
        failure.map_or(Ok(candidates), Err)
    }
}

fn positioned_nodes(arena: &GraphArena, view: ViewId) -> impl Iterator<Item = (usize, Point)> {
    arena
        .view(view)
        .nodes
        .iter()
        .filter_map(|&node| arena.node_state[node].top_left.map(|point| (node, point)))
}

fn sized_floor(
    arena: &GraphArena,
    view: ViewId,
    node: usize,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Option<Point>, GuardedOptimizerError> {
    let origin = arena.optimizer_fixed_origin(view, arena.owning_container(node), work)?;
    origin
        .map(|point| {
            let cell = arena.view(view).cell_size;
            if !cell.is_finite() || cell <= 0.0 {
                return Err(Error::InvalidGraph.into());
            }
            Ok(Point {
                x: point.x / cell,
                y: point.y / cell,
            })
        })
        .transpose()
}

fn rounded_floor(
    arena: &GraphArena,
    node: usize,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<Option<Point>, GuardedOptimizerError> {
    let view = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
    Ok(sized_floor(arena, view, node, work)?.map(|point| Point {
        x: point.x.round(),
        y: point.y.round(),
    }))
}

fn score(
    arena: &GraphArena,
    scorer: &mut SizelessScoreSweep,
    cancellation: Cancellation<'_>,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<f64, GuardedOptimizerError> {
    arena.charge_optimizer_scoring(scorer.node(), 0, false, work)?;
    Ok(scorer.score(arena, cancellation)?)
}

fn check_scoring(cancellation: Cancellation<'_>) -> Result<(), GuardedOptimizerError> {
    if let Some(reason) = cancellation.reason() {
        return Err(WorkError {
            location: "EdgeLength",
            kind: WorkErrorKind::Cancelled(reason),
        }
        .into());
    }
    Ok(())
}
