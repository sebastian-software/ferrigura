// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/node_graph_ownership.go.

use super::{GraphArena, SnapshotError, ViewId};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};

const STAGE: &str = "NodeGraphOwnershipSnapshot";

pub(crate) struct NodeGraphOwnershipSnapshot(Vec<(usize, Option<ViewId>)>);

impl NodeGraphOwnershipSnapshot {
    pub(crate) fn restore(&self, arena: &mut GraphArena) {
        for &(slot, owner) in &self.0 {
            arena.node_state[slot].graph = owner;
        }
    }
}

impl GraphArena {
    pub(crate) fn snapshot_node_graph_ownership(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<NodeGraphOwnershipSnapshot, SnapshotError> {
        let mut guard = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
        let objects = self.collect_snapshot_objects(view, &mut guard)?;
        let mut owners = Vec::with_capacity(objects.nodes.order.len());
        for slot in objects.nodes.order {
            guard.step()?;
            owners.push((slot, self.node_state[slot].graph));
        }
        guard.finish()?;
        Ok(NodeGraphOwnershipSnapshot(owners))
    }
}

#[cfg(test)]
mod tests;
