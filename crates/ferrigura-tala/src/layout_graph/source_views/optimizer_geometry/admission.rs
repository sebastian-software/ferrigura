// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimization_guard,sizeless_optimizer}.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::MAX_EDGES;
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

impl GraphArena {
    pub(crate) fn prepare_sizeless_optimizer(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<bool>, GuardedOptimizerError> {
        self.prepare_sizeless_optimizer_with(view, cancellation, || {})
    }

    pub(in crate::layout_graph::source_views) fn prepare_sizeless_optimizer_with(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        reset_occupied: impl FnOnce(),
    ) -> Result<Vec<bool>, GuardedOptimizerError> {
        let graph = self.view(view);
        if graph.nodes.len() > MAX_NODES || graph.edges.len() > MAX_EDGES {
            return Err(Error::WorkLimit.into());
        }
        let mut work = OptimizationWorkGuard::new(
            cancellation,
            "sizelessOptimizer.setup",
            MAX_OPTIMIZATION_WORK_UNITS,
        )?;
        self.validate_optimizer_nodes(view, &mut work)?;
        let mut admitted = Vec::with_capacity(graph.nodes.len());
        reset_occupied();
        for &slot in &graph.nodes {
            work.step()?;
            admitted.push(self.optimizer_can_optimize_sizeless(view, slot, &mut work)?);
        }
        work.finish()?;
        Ok(admitted)
    }

    pub(super) fn validate_optimizer_nodes(
        &self,
        view: ViewId,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let graph = self.view(view);
        for &slot in &graph.nodes {
            work.step()?;
            let node = self
                .ordered_graph
                .nodes
                .get(slot)
                .ok_or(Error::InvalidGraph)?;
            let state = self.node_state.get(slot).ok_or(Error::InvalidGraph)?;
            let owner = state.graph.ok_or(Error::InvalidGraph)?;
            if node.incident_edges.len() > MAX_EDGES || state.nears.len() > MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            if self.view(owner).cell_size != graph.cell_size {
                return Err(Error::InvalidGraph.into());
            }
        }
        Ok(())
    }

    pub(crate) fn optimizer_is_descendant_of(
        &self,
        mut current: Option<usize>,
        ancestor: Option<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let mut seen = FastHashSet::default();
        loop {
            work.step()?;
            if current == ancestor {
                return Ok(true);
            }
            let Some(slot) = current else {
                return Ok(false);
            };
            if seen.contains(&slot) {
                return Err(Error::InvalidGraph.into());
            }
            if seen.len() >= MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            seen.insert(slot);
            let node = self
                .ordered_graph
                .nodes
                .get(slot)
                .ok_or(Error::InvalidGraph)?;
            let state = self.node_state.get(slot).ok_or(Error::InvalidGraph)?;
            // Follow raw memberships in this order even when a vessel is inactive.
            current = if node.parent.is_some() {
                node.parent
            } else if let Some(id) = state.cluster {
                self.cluster_records
                    .get(id.0)
                    .ok_or(Error::InvalidGraph)?
                    .vessel
            } else if let Some(id) = state.sequence {
                self.sequence_records
                    .get(id.0)
                    .ok_or(Error::InvalidGraph)?
                    .vessel
            } else {
                None
            };
        }
    }

    pub(crate) fn optimizer_can_optimize_sizeless(
        &self,
        view: ViewId,
        slot: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let node = self
            .ordered_graph
            .nodes
            .get(slot)
            .ok_or(Error::InvalidGraph)?;
        if node.incident_edges.is_empty() {
            let mut has_usable_near = false;
            for &near in &self.node_state[slot].nears {
                work.step()?;
                if self.optimizer_is_descendant_of(Some(near), node.parent, work)? {
                    has_usable_near = true;
                    break;
                }
            }
            if !has_usable_near {
                return Ok(false);
            }
        }
        if node.fixed_top_left.is_some() {
            return Ok(false);
        }
        Ok(!self
            .node_to_tree(view)
            .is_some_and(|trees| trees.contains_key(&slot)))
    }
}
