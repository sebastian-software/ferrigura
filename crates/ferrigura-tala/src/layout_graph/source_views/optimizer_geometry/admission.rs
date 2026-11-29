// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimization_guard,sizeless_optimizer}.go.

use super::*;

impl GraphArena {
    pub(crate) fn optimizer_is_descendant_of(
        &self,
        mut current: Option<usize>,
        ancestor: Option<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut seen = HashSet::new();
        loop {
            work.step().map_err(OptimizationError::into_layout_error)?;
            if current == ancestor {
                return Ok(true);
            }
            let Some(slot) = current else {
                return Ok(false);
            };
            if seen.contains(&slot) {
                return Err(Error::InvalidGraph);
            }
            if seen.len() >= MAX_NODES {
                return Err(Error::WorkLimit);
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
    ) -> Result<bool, Error> {
        let node = self
            .ordered_graph
            .nodes
            .get(slot)
            .ok_or(Error::InvalidGraph)?;
        if node.incident_edges.is_empty() {
            let mut has_usable_near = false;
            for &near in &self.node_state[slot].nears {
                work.step().map_err(OptimizationError::into_layout_error)?;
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
