// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/hubs.go.

use super::{GraphArena, ViewId, preflight::PreflightError};
use crate::fast_hash::FastHashMap;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AddHubsError {
    Preflight(PreflightError),
    Work(WorkError),
}

impl AddHubsError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Preflight(error) => error.into_layout_error(),
            Self::Work(error) => error.into_layout_error(),
        }
    }
}

impl GraphArena {
    pub(crate) fn add_hubs(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), AddHubsError> {
        self.validate_source_view(view, cancellation, "AddHubs")
            .map_err(AddHubsError::Preflight)?;
        let mut guard = WorkGuard::new(cancellation, "AddHubs", MAX_ENGINE_WORK_UNITS)
            .map_err(AddHubsError::Work)?;
        self.add_hubs_guarded(view, &mut guard)
            .map_err(AddHubsError::Work)
    }

    fn add_hubs_guarded(
        &mut self,
        view: ViewId,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), WorkError> {
        let mut hubs = FastHashMap::default();
        for &node in &self.view(view).nodes {
            guard.step()?;
            let mut has_connected = false;
            let mut spokes = Vec::new();
            for &edge in &self.ordered_graph.nodes[node].incident_edges {
                guard.step()?;
                let edge = &self.ordered_graph.edges[edge];
                let adjacent = if edge.from == node {
                    edge.to
                } else {
                    edge.from
                };
                if self.owning_container(adjacent) != self.owning_container(node) {
                    continue;
                }
                if self.ordered_graph.nodes[adjacent].incident_edges.len() == 1 {
                    spokes.push(adjacent);
                } else {
                    has_connected = true;
                }
            }
            if has_connected && !spokes.is_empty() {
                hubs.insert(node, spokes.into());
            }
        }
        guard.finish()?;
        self.views[view.0].entities.hubs = self.tables.hubs.insert(hubs);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
