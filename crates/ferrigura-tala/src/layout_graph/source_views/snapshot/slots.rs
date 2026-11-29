// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/snapshot_slots.go.

use std::{collections::HashMap, sync::OnceLock};

use super::{GraphArena, geometry::BodyGeometry};

#[derive(Default)]
pub(super) struct SnapshotSlots {
    entries: Vec<(usize, BodyGeometry)>,
    index: OnceLock<HashMap<usize, usize>>,
}

impl SnapshotSlots {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            index: OnceLock::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.index.take();
    }

    pub(super) fn reserve(&mut self, capacity: usize) {
        self.entries.reserve(capacity);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn entries(&self) -> &[(usize, BodyGeometry)] {
        &self.entries
    }

    pub(super) fn recorded_during_capture(&self, arena: &GraphArena, node: usize) -> bool {
        self.hinted_slot(arena, node).is_some()
    }

    pub(super) fn add(&mut self, arena: &GraphArena, node: usize) {
        let index = i32::try_from(self.entries.len()).expect("bounded snapshot entries");
        arena.node_state[node].snapshot_slot.set(index);
        self.entries
            .push((node, BodyGeometry::capture(arena, node)));
    }

    fn hinted_slot(&self, arena: &GraphArena, node: usize) -> Option<usize> {
        let hint = usize::try_from(arena.node_state.get(node)?.snapshot_slot.get()).ok()?;
        self.entries
            .get(hint)
            .is_some_and(|&(recorded, _)| recorded == node)
            .then_some(hint)
    }

    fn slot_of(&self, arena: &GraphArena, node: Option<usize>) -> Option<usize> {
        let node = node?;
        self.hinted_slot(arena, node).or_else(|| {
            self.index
                .get_or_init(|| {
                    self.entries
                        .iter()
                        .enumerate()
                        .map(|(index, &(node, _))| (node, index))
                        .collect()
                })
                .get(&node)
                .copied()
        })
    }

    pub(super) fn lookup(&self, arena: &GraphArena, node: Option<usize>) -> Option<BodyGeometry> {
        self.slot_of(arena, node).map(|index| self.entries[index].1)
    }
}

#[cfg(test)]
mod tests;
