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
pub(super) use candidate_motion::OptimizerCandidateMovement;
mod neighbors;
mod proof;
pub(super) mod score_memo;
pub(super) mod sized_median;
pub(super) mod sized_move;
pub(super) mod sized_swap;
mod sizing;
pub(super) mod spatial_index;
pub use proof::{OptimizerGeometryScenario, optimizer_geometry_checkpoint};
pub use spatial_index::{SourceUnoccupiedCase, source_unoccupied_checkpoints};

#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GuardedOptimizerError {
    Graph(Error),
    Work(OptimizationError),
    Scoring(WorkError),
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
        for &obstacle in &self.view(view).nodes {
            charge(1)?;
            if obstacle == node {
                continue;
            }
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
            let Some(obstacle_box) = self.node_box(obstacle)? else {
                continue;
            };
            if target.x > obstacle_box.right() + MAX_SAFE_DELTA
                || right + MAX_SAFE_DELTA < obstacle_box.x
                || target.y > obstacle_box.bottom() + MAX_SAFE_DELTA
                || bottom + MAX_SAFE_DELTA < obstacle_box.y
            {
                continue;
            }
            charge(body.incident_edges.len() as u64)?;
            let padding = self.node_gap_counted(node, obstacle, target, &mut 0)? as f64;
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
        let state = self.node_state.get(node).ok_or(Error::InvalidGraph)?;
        let current = state.top_left.ok_or(Error::InvalidGraph)?;
        if current == target {
            return work.step().map_err(OptimizationError::into_layout_error);
        }
        let view = state.graph.ok_or(Error::InvalidGraph)?;
        let delta = Point {
            x: target.x - current.x,
            y: target.y - current.y,
        };
        if !state.is_container
            && !state.is_cluster_vessel
            && !self.sequences(view).contains_key(&node)
        {
            self.translate_optimizer_node(node, delta);
            return Ok(());
        }

        let descendants = self.optimizer_descendants(node, work)?;
        let mut snapshots = Vec::with_capacity(1 + descendants.len());
        snapshots.push((node, current));
        for &child in &descendants {
            work.step().map_err(OptimizationError::into_layout_error)?;
            let before = self.node_state[child].top_left.ok_or(Error::InvalidGraph)?;
            snapshots.push((child, before));
        }

        let mutation = catch_unwind(AssertUnwindSafe(|| {
            self.translate_optimizer_node(node, delta);
            for child in descendants {
                work.step().map_err(OptimizationError::into_layout_error)?;
                self.translate_optimizer_node(child, delta);
            }
            Ok(())
        }));
        match mutation {
            Ok(Ok(())) => Ok(()),
            interrupted => {
                for (slot, before) in snapshots {
                    self.node_state[slot].top_left = Some(before);
                }
                match interrupted {
                    Ok(result) => result,
                    Err(payload) => resume_unwind(payload),
                }
            }
        }
    }

    fn translate_optimizer_node(&mut self, node: usize, delta: Point) {
        let origin = self.node_state[node]
            .top_left
            .as_mut()
            .expect("position captured");
        origin.x += delta.x;
        origin.y += delta.y;
    }

    pub(in crate::layout_graph::source_views) fn optimizer_descendants(
        &self,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let mut seen = HashSet::from([node]);
        let mut stack = Vec::new();
        let enqueue = |node: usize,
                       stack: &mut Vec<usize>,
                       seen: &mut HashSet<usize>,
                       work: &mut OptimizationWorkGuard<'_>| {
            for children in self.optimizer_child_lists(view, node) {
                if children.len() > MAX_NODES {
                    return Err(Error::WorkLimit);
                }
                for &child in children.iter().rev() {
                    work.step().map_err(OptimizationError::into_layout_error)?;
                    if child >= self.node_state.len() {
                        return Err(Error::InvalidGraph);
                    }
                    if seen.contains(&child) {
                        continue;
                    }
                    if seen.len() >= MAX_NODES {
                        return Err(Error::WorkLimit);
                    }
                    seen.insert(child);
                    stack.push(child);
                }
            }
            Ok(())
        };
        enqueue(node, &mut stack, &mut seen, work)?;
        let mut descendants = Vec::new();
        while !stack.is_empty() {
            work.step().map_err(OptimizationError::into_layout_error)?;
            let next = stack.pop().expect("checked descendant stack");
            descendants.push(next);
            enqueue(next, &mut stack, &mut seen, work)?;
        }
        Ok(descendants)
    }

    fn optimizer_child_lists(&self, view: ViewId, node: usize) -> [&[usize]; 3] {
        let state = &self.node_state[node];
        let sequence = self
            .sequences(view)
            .get(&node)
            .map(|id| &self.sequence_records[id.0].nodes);
        let cluster = self
            .clusters(view)
            .get(&node)
            .filter(|_| state.is_cluster_vessel)
            .map(|id| &self.cluster_records[id.0].nodes);
        let children = self
            .containers(view)
            .get(&Some(node))
            .filter(|_| state.is_container);
        [sequence, cluster, children].map(|children| children.map_or(&[][..], Vec::as_slice))
    }
}
