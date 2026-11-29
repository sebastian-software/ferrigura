// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/join.go.

use std::collections::HashMap;

use super::GraphArena;
use crate::{Error, Point};

/// Explicit identity for positioned source nodes that share a single Go point.
/// Slot values mirror the shared point while the join owns their mutation.
pub(crate) struct SharedJoinPositions<'a> {
    groups: &'a [&'a [usize]],
    group_by_slot: HashMap<usize, usize>,
}

impl<'a> SharedJoinPositions<'a> {
    pub(super) fn new(arena: &GraphArena, groups: &'a [&'a [usize]]) -> Result<Self, Error> {
        let mut group_by_slot = HashMap::new();
        for (group, &members) in groups.iter().enumerate() {
            let [first, _, ..] = members else {
                return Err(Error::InvalidGraph);
            };
            let expected = coordinate_bits(arena, *first)?;
            for &slot in members {
                if group_by_slot.insert(slot, group).is_some()
                    || coordinate_bits(arena, slot)? != expected
                {
                    return Err(Error::InvalidGraph);
                }
            }
        }
        Ok(Self {
            groups,
            group_by_slot,
        })
    }

    pub(super) fn set(&self, arena: &mut GraphArena, slot: usize, position: Option<Point>) {
        if let Some(&group) = self.group_by_slot.get(&slot) {
            for &member in self.groups[group] {
                arena.node_state[member].top_left = position;
            }
        } else {
            arena.node_state[slot].top_left = position;
        }
    }
}

fn coordinate_bits(arena: &GraphArena, slot: usize) -> Result<[u64; 2], Error> {
    let position = arena
        .node_state
        .get(slot)
        .and_then(|state| state.top_left)
        .ok_or(Error::InvalidGraph)?;
    Ok([position.x.to_bits(), position.y.to_bits()])
}
