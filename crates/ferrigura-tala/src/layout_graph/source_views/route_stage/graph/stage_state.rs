// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go (runGraphRouting and route observers).

use std::cell::{Cell, RefCell};

use super::{GraphArena, GraphRouteObservers, ViewId};
use crate::Error;

pub(crate) struct RouteStageState<Snapshot> {
    completed: Cell<bool>,
    snapshots: RefCell<Option<Vec<Snapshot>>>,
}

impl<Snapshot> Default for RouteStageState<Snapshot> {
    fn default() -> Self {
        Self {
            completed: Cell::new(false),
            snapshots: RefCell::new(None),
        }
    }
}

impl<Snapshot> RouteStageState<Snapshot> {
    pub(crate) fn completed(&self) -> bool {
        self.completed.get()
    }

    pub(crate) fn reset(&mut self) {
        self.completed.set(false);
        *self.snapshots.get_mut() = None;
    }

    pub(crate) fn take_snapshots(&mut self) -> Option<Vec<Snapshot>> {
        self.snapshots.get_mut().take()
    }

    #[cfg(test)]
    pub(crate) fn snapshots(&self) -> std::cell::Ref<'_, Option<Vec<Snapshot>>> {
        self.snapshots.borrow()
    }

    pub(crate) fn run<Routed>(
        &self,
        mut capture: Option<
            impl FnMut(&GraphArena, ViewId, Routed) -> Result<Option<Snapshot>, Error>,
        >,
        route: impl FnOnce(GraphRouteObservers<'_, Routed>) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let mut rollback = ObservationRollback {
            stage: self,
            completed: self.completed(),
            snapshots: None,
            committed: false,
        };
        let mut subgraph_routed = |arena: &GraphArena, view, result| {
            // An early return without a routed component keeps the last
            // snapshot header. Capture starts with a fresh list otherwise.
            if rollback.snapshots.is_none() {
                rollback.snapshots = Some(self.snapshots.take());
            }
            if let Some(capture) = &mut capture
                && let Some(snapshot) = capture(arena, view, result)?
            {
                self.snapshots
                    .borrow_mut()
                    .get_or_insert_default()
                    .push(snapshot);
            }
            Ok(())
        };
        let mut routing_completed = || self.completed.set(true);
        let completed = route(GraphRouteObservers {
            subgraph_routed: Some(&mut subgraph_routed),
            routing_completed: Some(&mut routing_completed),
            #[cfg(test)]
            split_owner_changed: None,
        })?;
        self.completed.set(completed);
        rollback.committed = true;
        Ok(())
    }
}

struct ObservationRollback<'a, Snapshot> {
    stage: &'a RouteStageState<Snapshot>,
    completed: bool,
    snapshots: Option<Option<Vec<Snapshot>>>,
    committed: bool,
}

impl<Snapshot> Drop for ObservationRollback<'_, Snapshot> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.stage.completed.set(self.completed);
        if let Some(snapshots) = self.snapshots.take() {
            *self.stage.snapshots.borrow_mut() = snapshots;
        }
    }
}

#[cfg(test)]
mod tests;
