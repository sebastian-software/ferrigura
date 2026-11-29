// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction.go.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::{ExistingOverlaps, GeometryValues};

const MAX_SPARE_STATES: usize = 4;

#[derive(Default)]
pub(crate) struct TransactionStorage(OnceLock<Arc<Storage>>);

#[derive(Default)]
struct Storage {
    spare: Mutex<SpareStates>,
}

#[derive(Default)]
pub(super) struct SpareStates {
    pub(super) geometry: Vec<PlacementFrame>,
    pub(super) overlaps: Vec<ExistingOverlaps>,
}

#[derive(Default)]
pub(super) struct PlacementFrame {
    pub(super) geometry: GeometryValues,
    pub(super) order: Vec<usize>,
}

impl Deref for PlacementFrame {
    type Target = GeometryValues;

    fn deref(&self) -> &Self::Target {
        &self.geometry
    }
}

pub(super) trait Reusable: Default {
    fn spare(storage: &mut SpareStates) -> &mut Vec<Self>;
    fn reset(&mut self);
}

impl Reusable for PlacementFrame {
    fn spare(storage: &mut SpareStates) -> &mut Vec<Self> {
        &mut storage.geometry
    }

    fn reset(&mut self) {
        self.geometry.clear();
        self.order.clear();
    }
}

impl Reusable for ExistingOverlaps {
    fn spare(storage: &mut SpareStates) -> &mut Vec<Self> {
        &mut storage.overlaps
    }

    fn reset(&mut self) {
        self.nodes.clear();
        self.index.clear();
        for row in self.near.iter_mut().chain(&mut self.exact) {
            row.clear();
        }
    }
}

pub(super) struct ReusableState<T: Reusable> {
    value: Option<T>,
    owner: Weak<Storage>,
}

impl TransactionStorage {
    pub(super) fn take<T: Reusable>(&self) -> ReusableState<T> {
        let owner = self.0.get_or_init(Default::default);
        let value = T::spare(&mut owner.spare.lock().expect("spare placement states")).pop();
        ReusableState {
            value: Some(value.unwrap_or_default()),
            owner: Arc::downgrade(owner),
        }
    }

    #[cfg(test)]
    pub(super) fn inspect<T>(&self, read: impl FnOnce(&SpareStates) -> T) -> T {
        if let Some(storage) = self.0.get() {
            read(&storage.spare.lock().expect("spare placement states"))
        } else {
            read(&SpareStates::default())
        }
    }
}

impl<T: Reusable> Deref for ReusableState<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value.as_ref().expect("live placement state")
    }
}

impl<T: Reusable> DerefMut for ReusableState<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("live placement state")
    }
}

impl<T: Reusable> Drop for ReusableState<T> {
    fn drop(&mut self) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let mut value = self.value.take().expect("released placement state");
        value.reset();
        let mut spare = owner.spare.lock().expect("spare placement states");
        let slots = T::spare(&mut spare);
        if slots.len() < MAX_SPARE_STATES {
            slots.push(value);
        }
    }
}
