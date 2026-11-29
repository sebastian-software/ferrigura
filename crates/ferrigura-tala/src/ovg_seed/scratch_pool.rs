// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_scratch.go.

use std::sync::Mutex;

pub(crate) const MAX_POOLED_ROUTE_SEARCH_NODES: usize = 8192;

/// One idle buffer across native flavor workers. A checkout owns the value
/// exclusively, and the mutex is held only while moving it into or out of
/// the idle slot.
pub(crate) struct RouteScratchPool<T>(Mutex<Option<T>>);

impl<T: Default> RouteScratchPool<T> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(crate) fn take(&self) -> T {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap_or_default()
    }

    pub(crate) fn put(&self, value: T) {
        let mut idle = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if idle.is_none() {
            *idle = Some(value);
        }
    }
}
