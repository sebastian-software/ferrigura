// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/hierarchy_access.go.

use super::{GraphArena, ViewId};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DetachNearsError {
    Work(WorkError),
    MissingNodeOwner(usize),
}

impl From<WorkError> for DetachNearsError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl DetachNearsError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::MissingNodeOwner(_) => crate::Error::InvalidGraph,
        }
    }
}

pub(crate) struct PlacementNearJournal(Vec<(usize, usize)>);

impl PlacementNearJournal {
    /// Restores the directed entries that were hidden during local search.
    /// Calling it again has no effect.
    pub(crate) fn restore(&mut self, arena: &mut GraphArena) {
        for (node, near) in self.0.drain(..) {
            arena.node_state[node].nears.insert(near);
        }
    }
}

impl GraphArena {
    pub(crate) fn detach_placement_nears(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<PlacementNearJournal, DetachNearsError> {
        let mut guard =
            WorkGuard::new(cancellation, "DetachPlacementNears", MAX_ENGINE_WORK_UNITS)?;
        self.detach_placement_nears_guarded(view, &mut guard)
    }

    fn detach_placement_nears_guarded(
        &mut self,
        view: ViewId,
        guard: &mut WorkGuard<'_>,
    ) -> Result<PlacementNearJournal, DetachNearsError> {
        let mut detached = Vec::new();
        let mut collect = |node: usize| {
            guard.step()?;
            let own = &self.node_state[node];
            for &near in &own.nears {
                guard.step()?;
                if own.hierarchy != self.node_state[near].hierarchy
                    || self.owning_container(node) != self.owning_container(near)
                {
                    detached.push((node, near));
                }
            }
            Ok::<(), WorkError>(())
        };
        for &node in &self.view(view).nodes {
            collect(node)?;
            let owner = self.node_state[node]
                .graph
                .ok_or(DetachNearsError::MissingNodeOwner(node))?;
            let members = self
                .clusters(owner)
                .get(&node)
                .map(|id| self.cluster_records[id.0].nodes.as_slice())
                .or_else(|| {
                    self.sequences(owner)
                        .get(&node)
                        .map(|id| self.sequence_records[id.0].nodes.as_slice())
                })
                .unwrap_or_default();
            for &member in members {
                collect(member)?;
            }
        }
        guard.finish()?;
        for &(node, near) in &detached {
            self.node_state[node].nears.remove(&near);
        }
        Ok(PlacementNearJournal(detached))
    }
}

#[cfg(test)]
mod tests;
