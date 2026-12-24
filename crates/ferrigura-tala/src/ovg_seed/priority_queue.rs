// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/priority_queue.go.

use crate::Error;

use super::flat_search::work::RouteScan;

/// Identifies a queue entry until the queue is reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryId(usize);

/// The routing state removed by a successful queue pop.
#[derive(Clone, Copy, Debug)]
pub struct Popped {
    pub id: EntryId,
    pub node: usize,
    pub horizontal: bool,
    pub priority: f64,
}

#[derive(Clone, Copy)]
struct Entry {
    node: usize,
    horizontal: bool,
    index: Option<usize>,
}

/// A place in the heap, with the priority next to the handle it orders.
#[derive(Clone, Copy)]
struct Item {
    priority: f64,
    id: EntryId,
}

impl Item {
    fn less(self, other: Self) -> bool {
        // Preserve Go's exact comparison with NaN. It does not fall through
        // to the insertion-order tie-break unless priorities compare equal.
        if self.priority != other.priority {
            self.priority < other.priority
        } else {
            self.id.0 < other.id.0
        }
    }
}

/// An indexed min-heap for visibility search. Equal priorities leave in
/// insertion order, including after decrease. Work is charged before mutation.
#[derive(Default)]
pub struct PriorityQueue {
    items: Vec<Item>,
    entries: Vec<Entry>,
}

impl PriorityQueue {
    pub fn reset(&mut self) {
        self.items.clear();
        self.entries.clear();
    }

    pub(super) fn storage(&self) -> usize {
        self.items.capacity().max(self.entries.capacity())
    }

    #[cfg(test)]
    pub(super) fn has_live_entries(&self) -> bool {
        !self.entries.is_empty()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds one routing state and returns its stable handle.
    ///
    /// # Errors
    /// Returns a work limit if the heap insertion cannot be reserved.
    pub fn push(
        &mut self,
        node: usize,
        horizontal: bool,
        priority: f64,
        work: &mut usize,
    ) -> Result<EntryId, Error> {
        self.push_guarded(node, horizontal, priority, work)
    }

    pub(super) fn push_guarded(
        &mut self,
        node: usize,
        horizontal: bool,
        priority: f64,
        work: &mut impl RouteScan,
    ) -> Result<EntryId, Error> {
        let index = self.items.len();
        reserve(work, index + 1, 1)?;
        let id = EntryId(self.entries.len());
        self.entries.push(Entry {
            node,
            horizontal,
            index: Some(index),
        });
        self.items.push(Item { priority, id });
        self.sift_up(index);
        Ok(id)
    }

    /// Removes the minimum routing state.
    ///
    /// # Errors
    /// Returns an invalid graph error for an empty queue or a work limit
    /// if the removal cannot be reserved.
    pub fn pop(&mut self, work: &mut usize) -> Result<Popped, Error> {
        self.pop_guarded(work)
    }

    pub(super) fn pop_guarded(&mut self, work: &mut impl RouteScan) -> Result<Popped, Error> {
        let &first = self.items.first().ok_or(Error::InvalidGraph)?;
        reserve(work, self.items.len(), 2)?;
        let last = self.items.pop().unwrap();
        let entry = &mut self.entries[first.id.0];
        entry.index = None;
        let state = Popped {
            id: first.id,
            node: entry.node,
            horizontal: entry.horizontal,
            priority: first.priority,
        };
        if !self.items.is_empty() {
            self.place(0, last);
            self.sift_down(0);
        }
        Ok(state)
    }

    /// Lowers the priority of an active entry while preserving insertion order.
    ///
    /// # Errors
    /// Returns an invalid graph error if the entry has left the queue or
    /// the priority is not lower, or a work limit if the move cannot be reserved.
    pub fn decrease(&mut self, id: EntryId, priority: f64, work: &mut usize) -> Result<(), Error> {
        self.decrease_guarded(id, priority, work)
    }

    pub(super) fn decrease_guarded(
        &mut self,
        id: EntryId,
        priority: f64,
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        let entry = self.entries.get(id.0).ok_or(Error::InvalidGraph)?;
        let index = entry.index.ok_or(Error::InvalidGraph)?;
        if self
            .items
            .get(index)
            .is_none_or(|item| item.id != id || priority >= item.priority)
        {
            return Err(Error::InvalidGraph);
        }
        reserve(work, index + 1, 1)?;
        self.items[index].priority = priority;
        self.sift_up(index);
        Ok(())
    }

    fn place(&mut self, index: usize, item: Item) {
        self.items[index] = item;
        self.entries[item.id.0].index = Some(index);
    }

    fn sift_up(&mut self, mut index: usize) {
        let item = self.items[index];
        while index > 0 {
            let parent = (index - 1) / 2;
            let next = self.items[parent];
            if !item.less(next) {
                break;
            }
            self.place(index, next);
            index = parent;
        }
        self.place(index, item);
    }

    fn sift_down(&mut self, mut index: usize) {
        let item = self.items[index];
        loop {
            let left = index * 2 + 1;
            let Some(&first) = self.items.get(left) else {
                break;
            };
            let right = left + 1;
            let child = if self.items.get(right).is_some_and(|next| next.less(first)) {
                right
            } else {
                left
            };
            let next = self.items[child];
            if !next.less(item) {
                break;
            }
            self.place(index, next);
            index = child;
        }
        self.place(index, item);
    }
}

fn reserve(work: &mut impl RouteScan, upper: usize, units: usize) -> Result<(), Error> {
    let levels = (usize::BITS - upper.leading_zeros()) as usize;
    work.add(levels * units)
}

#[cfg(test)]
mod tests;
