// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimizer_unoccupied,optimizer_spatial_index}.go.

use super::{MAX_PLACEMENT_CANDIDATES, coordinate_bits};
use crate::{Error, Point};

/// Raw offsets examined for the current node, shared with its hub re-search.
#[derive(Default)]
pub(crate) struct CheckedOffsets {
    keys: Vec<Point>,
    slots: Vec<usize>,
}

impl CheckedOffsets {
    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn points(&self) -> &[Point] {
        &self.keys
    }

    fn contains(&self, key: Point) -> bool {
        if self.slots.is_empty() || key.x.is_nan() || key.y.is_nan() {
            return false;
        }
        let mask = self.slots.len() - 1;
        let mut slot = self.start_slot(key);
        loop {
            let index = self.slots[slot];
            if index == 0 {
                return false;
            }
            let candidate = self.keys[index - 1];
            if candidate.x == key.x && candidate.y == key.y {
                return true;
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(crate) fn register(&mut self, key: Point) -> Result<bool, Error> {
        if self.contains(key) {
            return Ok(false);
        }
        if self.keys.len() >= MAX_PLACEMENT_CANDIDATES {
            return Err(Error::WorkLimit);
        }
        self.keys.push(key);
        if key.x.is_nan() || key.y.is_nan() {
            // NaNs add to the count and are never found, as in a Go map.
            return Ok(true);
        }
        if self.keys.len() * 2 > self.slots.len() {
            self.rebuild_slots((4 * self.keys.len()).next_power_of_two().max(64));
        } else {
            self.index(self.keys.len() - 1);
        }
        Ok(true)
    }

    pub(crate) fn clear(&mut self) {
        self.truncate(0);
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        if len < self.keys.len() {
            self.keys.truncate(len);
            self.rebuild_slots(self.slots.len());
        }
    }

    fn rebuild_slots(&mut self, size: usize) {
        self.slots.resize(size, 0);
        self.slots.fill(0);
        for index in 0..self.keys.len() {
            let key = self.keys[index];
            if !key.x.is_nan() && !key.y.is_nan() {
                self.index(index);
            }
        }
    }

    fn start_slot(&self, key: Point) -> usize {
        let mut hash = coordinate_bits(key.x).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ coordinate_bits(key.y).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
        hash ^= hash >> 31;
        hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
        hash ^= hash >> 29;
        let mask = u64::try_from(self.slots.len() - 1).expect("bounded offset table");
        usize::try_from(hash & mask).expect("masked offset table slot")
    }

    fn index(&mut self, index: usize) {
        let mask = self.slots.len() - 1;
        let mut slot = self.start_slot(self.keys[index]);
        while self.slots[slot] != 0 {
            slot = (slot + 1) & mask;
        }
        self.slots[slot] = index + 1;
    }
}

#[cfg(test)]
mod tests;
