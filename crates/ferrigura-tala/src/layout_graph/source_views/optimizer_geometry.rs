// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimization_guard.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{GraphArena, ViewId, overlap::MAX_SAFE_DELTA};
use crate::{
    Error, Point,
    layout_graph::MAX_NODES,
    limits::{OptimizationError, OptimizationErrorKind, OptimizationWorkGuard, WorkError},
};

mod admission;
mod candidate_motion;
pub(super) mod candidates;
#[cfg(test)]
use candidate_motion::DescendantScratch;
pub(super) use candidate_motion::OptimizerCandidateMovement;
use candidate_motion::OptimizerMoveScratch;
mod neighbors;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
pub(super) mod score_memo;
pub(super) mod sized_median;
pub(super) mod sized_move;
pub(super) mod sized_swap;
mod sizing;
pub(super) mod spatial_index;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{OptimizerGeometryScenario, optimizer_geometry_checkpoint};
#[cfg(any(test, feature = "oracle-probes"))]
pub use spatial_index::{SourceUnoccupiedCase, source_unoccupied_checkpoints};

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GuardedOptimizerError {
    Graph(Error),
    Work(OptimizationError),
    Scoring(WorkError),
    Movement(MovementInputError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MovementInputError {
    NilDescendant,
    UnpositionedDescendant,
    UnpositionedNode,
    UnpositionedSwap,
}

impl From<MovementInputError> for GuardedOptimizerError {
    fn from(error: MovementInputError) -> Self {
        Self::Movement(error)
    }
}

impl From<Error> for GuardedOptimizerError {
    fn from(error: Error) -> Self {
        Self::Graph(error)
    }
}

impl From<OptimizationError> for GuardedOptimizerError {
    fn from(error: OptimizationError) -> Self {
        Self::Work(error)
    }
}

impl From<crate::context::Cancelled> for GuardedOptimizerError {
    fn from(cancelled: crate::context::Cancelled) -> Self {
        Self::from(WorkError::from_cancellation(cancelled))
    }
}

impl From<WorkError> for GuardedOptimizerError {
    fn from(error: WorkError) -> Self {
        Self::Scoring(error)
    }
}

impl GuardedOptimizerError {
    pub(crate) fn into_layout_error(self) -> Error {
        match self {
            Self::Graph(error) => error,
            Self::Work(error) => error.into_layout_error(),
            Self::Scoring(error) => error.into_layout_error(),
            Self::Movement(_) => Error::InvalidGraph,
        }
    }
}

impl GraphArena {
    /// The first positioned fixed node in the requested owning container
    /// establishes the origin. The search consumes the active view's order.
    pub(crate) fn optimizer_fixed_origin(
        &self,
        view: ViewId,
        container: Option<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<Point>, Error> {
        let nodes = &self.view(view).nodes;
        if nodes.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        for &node in nodes {
            work.step().map_err(OptimizationError::into_layout_error)?;
            if self.owning_container(node) != container {
                continue;
            }
            if let Some(origin) = self.node_state[node]
                .top_left
                .and_then(|point| self.ordered_graph.nodes[node].fixed_origin(point))
            {
                return Ok(Some(origin));
            }
        }
        Ok(None)
    }

    pub(crate) fn optimizer_can_move(
        &self,
        node: usize,
        target: Point,
        include_sizes: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, Error> {
        let state = self.node_state.get(node).ok_or(Error::InvalidGraph)?;
        let owner = state.graph.ok_or(Error::InvalidGraph)?;
        let current = state.top_left.ok_or(Error::InvalidGraph)?;
        if current == target {
            return Ok(true);
        }
        if self
            .optimizer_first_occupied(owner, target, work)?
            .is_some()
        {
            return Ok(false);
        }
        if !include_sizes {
            return Ok(true);
        }
        Ok(!self.optimizer_does_overlap(node, target, &[], work)?)
    }

    pub(super) fn optimizer_first_occupied(
        &self,
        view: ViewId,
        target: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<usize>, Error> {
        let nodes = &self.view(view).nodes;
        if nodes.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        for &node in nodes {
            work.step().map_err(OptimizationError::into_layout_error)?;
            if self
                .node_state
                .get(node)
                .ok_or(Error::InvalidGraph)?
                .top_left
                == Some(target)
            {
                return Ok(Some(node));
            }
        }
        Ok(None)
    }

    pub(crate) fn optimizer_does_overlap(
        &self,
        node: usize,
        target: Point,
        exceptions: &[usize],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, Error> {
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        if self.view(view).nodes.len() > MAX_NODES || exceptions.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        let mut units = 0;
        let measured = self.scan_optimizer_overlap(view, node, target, exceptions, |amount| {
            units += amount;
            Ok(())
        });
        if let Ok(overlap) = measured {
            if units == 0 {
                return Ok(overlap);
            }
            match work.add(units) {
                Ok(()) => return Ok(overlap),
                Err(error) if matches!(error.kind, OptimizationErrorKind::Limit(_)) => {}
                Err(error) => return Err(error.into_layout_error()),
            }
        }
        self.scan_optimizer_overlap(view, node, target, exceptions, |amount| {
            work.add(amount)
                .map_err(OptimizationError::into_layout_error)
        })
    }

    fn scan_optimizer_overlap(
        &self,
        view: ViewId,
        node: usize,
        target: Point,
        exceptions: &[usize],
        mut charge: impl FnMut(u64) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let body = &self.ordered_graph.nodes[node];
        let right = target.x + body.width;
        let bottom = target.y + body.height;
        let reach_right = right + MAX_SAFE_DELTA;
        let reach_bottom = bottom + MAX_SAFE_DELTA;
        let node_box = crate::geometry::Box {
            x: target.x,
            y: target.y,
            width: body.width,
            height: body.height,
        };
        let has_exceptions = !exceptions.is_empty();
        let mut cached_node_spacing = None;
        let mut cached_plain_max_gap = None;
        for &obstacle in &self.view(view).nodes {
            charge(1)?;
            if obstacle == node {
                continue;
            }
            if has_exceptions {
                let mut excluded = false;
                for &exception in exceptions {
                    charge(1)?;
                    if exception == obstacle {
                        excluded = true;
                        break;
                    }
                }
                if excluded {
                    continue;
                }
            }
            let Some(obstacle_box) = self.node_box(obstacle)? else {
                continue;
            };
            if target.x > obstacle_box.right() + MAX_SAFE_DELTA
                || reach_right < obstacle_box.x
                || target.y > obstacle_box.bottom() + MAX_SAFE_DELTA
                || reach_bottom < obstacle_box.y
            {
                continue;
            }
            charge(body.incident_edges.len() as u64)?;
            let node_spacing =
                cached_node_spacing.get_or_insert_with(|| self.source_node_spacing(node));
            if node_spacing.plain && self.is_plain_spacing(obstacle) {
                let max_gap = match cached_plain_max_gap {
                    Some(gap) => gap,
                    None => {
                        let gap = self.plain_max_gap(node)?;
                        cached_plain_max_gap = Some(gap);
                        gap
                    }
                };
                let obs_right = obstacle_box.right();
                let obs_bottom = obstacle_box.bottom();
                if !(target.x < obs_right + max_gap
                    && right + max_gap > obstacle_box.x
                    && target.y < obs_bottom + max_gap
                    && bottom + max_gap > obstacle_box.y)
                {
                    continue;
                }
                let min_gap = super::overlap::NODE_GAP as f64;
                if target.x < obs_right + min_gap
                    && right + min_gap > obstacle_box.x
                    && target.y < obs_bottom + min_gap
                    && bottom + min_gap > obstacle_box.y
                {
                    return Ok(true);
                }
            }
            let padding = self.node_gap_counted_with(
                node,
                node_spacing,
                node_box,
                obstacle,
                Some(obstacle_box),
                &mut 0,
            )? as f64;
            if target.x < obstacle_box.right() + padding
                && right + padding > obstacle_box.x
                && target.y < obstacle_box.bottom() + padding
                && bottom + padding > obstacle_box.y
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn charge_optimizer_scoring(
        &self,
        node: usize,
        abductions: usize,
        include_symmetry: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), Error> {
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let edges = self.ordered_graph.nodes[node].incident_edges.len() as u64 + 1;
        let search = self.view(view).nodes.len() as u64;
        let search = search
            .checked_add(abductions as u64)
            .and_then(|search| search.checked_add(1))
            .and_then(|search| search.checked_add(if include_symmetry { edges } else { 0 }))
            .ok_or(Error::WorkLimit)?;
        work.add_product(edges, search)
            .map_err(OptimizationError::into_layout_error)
    }

    /// Guarded source movement retains both work expenditure and a reusable
    /// position snapshot. An interrupted descendant translation is atomic.
    pub(crate) fn optimizer_move_node_abs(
        &mut self,
        node: usize,
        target: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), Error> {
        OptimizerMoveScratch::default()
            .move_abs(self, node, target, work)
            .map_err(GuardedOptimizerError::into_layout_error)
    }

    fn translate_optimizer_node(&mut self, node: usize, delta: Point) {
        self.translate_node_position(node, delta)
            .expect("position captured");
    }

    #[cfg(test)]
    pub(in crate::layout_graph::source_views) fn optimizer_descendants(
        &self,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut scratch = DescendantScratch::default();
        scratch
            .collect(self, node, work)
            .map_err(GuardedOptimizerError::into_layout_error)?;
        Ok(scratch.into_descendants())
    }

    fn optimizer_child_lists(&self, view: ViewId, node: usize) -> [&[usize]; 3] {
        let state = &self.node_state[node];
        let sequence = self
            .sequences(view)
            .get(&node)
            .map(|id| self.sequence_records[id.0].nodes.as_slice());
        let cluster = self
            .clusters(view)
            .get(&node)
            .filter(|_| state.is_cluster_vessel)
            .map(|id| self.cluster_records[id.0].nodes.as_slice());
        let children = self
            .containers(view)
            .get(&Some(node))
            .filter(|_| state.is_container)
            .map(Vec::as_slice);
        [sequence, cluster, children].map(Option::unwrap_or_default)
    }
}
