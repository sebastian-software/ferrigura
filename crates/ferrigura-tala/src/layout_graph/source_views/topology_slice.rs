// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_snapshot.go.

use std::fmt;
use std::ops::{Deref, DerefMut};

use serde::{Serialize, Serializer};

/// A source topology row exposes a logical prefix of its backing allocation.
/// Keeping initialized cells in the backing Vec lets rollback preserve them
/// safely when a row was shortened without discarding its allocation.
pub(crate) struct TopologySlice<T> {
    initialized: Vec<T>,
    len: usize,
}

impl<T> TopologySlice<T> {
    #[cfg(test)]
    pub(super) fn from_initialized_backing(initialized: Vec<T>, len: usize) -> Self {
        assert!(len <= initialized.len());
        Self { initialized, len }
    }

    pub(crate) fn as_slice(&self) -> &[T] {
        &self.initialized[..self.len]
    }

    #[cfg(test)]
    pub(super) fn initialized_backing(&self) -> &[T] {
        &self.initialized
    }

    pub(crate) fn capacity(&self) -> usize {
        self.initialized.capacity()
    }

    pub(crate) fn push(&mut self, value: T) {
        if let Some(cell) = self.initialized.get_mut(self.len) {
            *cell = value;
        } else {
            self.initialized.push(value);
        }
        self.len += 1;
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }
}

impl<T> Default for TopologySlice<T> {
    fn default() -> Self {
        Self::from(Vec::new())
    }
}

impl<T: Clone> Clone for TopologySlice<T> {
    fn clone(&self) -> Self {
        let mut initialized = Vec::with_capacity(self.capacity());
        initialized.extend_from_slice(&self.initialized);
        Self {
            initialized,
            len: self.len,
        }
    }
}

impl<T> Deref for TopologySlice<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T> DerefMut for TopologySlice<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.initialized[..self.len]
    }
}

impl<T> From<Vec<T>> for TopologySlice<T> {
    fn from(initialized: Vec<T>) -> Self {
        let len = initialized.len();
        Self { initialized, len }
    }
}

impl<T> From<TopologySlice<T>> for Vec<T> {
    fn from(mut row: TopologySlice<T>) -> Self {
        row.initialized.truncate(row.len);
        row.initialized
    }
}

impl<T> FromIterator<T> for TopologySlice<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl<T> IntoIterator for TopologySlice<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        Vec::from(self).into_iter()
    }
}

impl<'a, T> IntoIterator for &'a TopologySlice<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: fmt::Debug> fmt::Debug for TopologySlice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T: PartialEq> PartialEq for TopologySlice<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: Eq> Eq for TopologySlice<T> {}

impl<T: PartialEq> PartialEq<Vec<T>> for TopologySlice<T> {
    fn eq(&self, other: &Vec<T>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<T: PartialEq, const N: usize> PartialEq<[T; N]> for TopologySlice<T> {
    fn eq(&self, other: &[T; N]) -> bool {
        self.as_slice() == other
    }
}

impl<T: Serialize> Serialize for TopologySlice<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}
