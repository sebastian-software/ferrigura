// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/typedpool/pool.go.

use std::cell::Cell;
use std::ops::{Deref, DerefMut};
use std::thread::LocalKey;

pub(super) const MAX_RETAINED_ENTRIES: usize = 4096;

/// Where a thread keeps one scratch between leases.
pub(super) type Pool<T> = Cell<Option<Box<T>>>;

pub(super) trait Scratch: Default + 'static {
    fn pool() -> &'static LocalKey<Pool<Self>>;
    fn reset_for_pool(&mut self) -> bool;
}

const LEASED: &str = "a lease holds its scratch until it is dropped";

/// Owns its storage between polls. Nested or reentrant operations can lease
/// independent buffers because the thread-local slot is never borrowed. The
/// storage stays boxed, so taking and returning it moves a pointer.
pub(super) struct ScratchLease<T: Scratch>(Option<Box<T>>);

impl<T: Scratch> ScratchLease<T> {
    pub(super) fn new() -> Self {
        let pooled = T::pool().try_with(Cell::take).ok().flatten();
        Self(Some(pooled.unwrap_or_default()))
    }
}

impl<T: Scratch> Deref for ScratchLease<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().expect(LEASED)
    }
}

impl<T: Scratch> DerefMut for ScratchLease<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_deref_mut().expect(LEASED)
    }
}

impl<T: Scratch> Drop for ScratchLease<T> {
    fn drop(&mut self) {
        if let Some(mut scratch) = self.0.take()
            && scratch.reset_for_pool()
        {
            let _ = T::pool().try_with(|slot| {
                let retained = slot.take().unwrap_or(scratch);
                slot.set(Some(retained));
            });
        }
    }
}
