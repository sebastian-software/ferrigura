// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,symmetry}.go.

use std::cell::Cell;
use std::ops::{Deref, DerefMut};
use std::thread::LocalKey;

pub(super) const MAX_RETAINED_ENTRIES: usize = 4096;

pub(super) trait Scratch: Default + 'static {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>>;
    fn reset_for_pool(&mut self) -> bool;
}

/// Owns its storage between polls. Nested or reentrant scoring can lease
/// independent buffers because the thread-local slot is never borrowed.
pub(super) struct ScratchLease<T: Scratch>(T);

impl<T: Scratch> ScratchLease<T> {
    pub(super) fn new() -> Self {
        Self(
            T::pool()
                .try_with(Cell::take)
                .ok()
                .flatten()
                .unwrap_or_default(),
        )
    }
}

impl<T: Scratch> Deref for ScratchLease<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Scratch> DerefMut for ScratchLease<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Scratch> Drop for ScratchLease<T> {
    fn drop(&mut self) {
        if self.0.reset_for_pool() {
            let _ = T::pool().try_with(|slot| {
                let retained = slot.take().unwrap_or_else(|| std::mem::take(&mut self.0));
                slot.set(Some(retained));
            });
        }
    }
}
