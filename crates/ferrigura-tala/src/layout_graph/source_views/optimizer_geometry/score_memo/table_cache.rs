// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_score_memo.go.

use std::sync::{Mutex, MutexGuard};

use super::{MIN_SLOTS, Slot};

const SIZES: usize = 6;
const TABLES_PER_SIZE: usize = 2;
const MAX_CACHED_SLOTS: usize = MIN_SLOTS << (SIZES - 1);

type Buckets = [[Option<Vec<Slot>>; TABLES_PER_SIZE]; SIZES];

pub(super) static SCORE_TABLES: ScoreTableCache = ScoreTableCache::new();

pub(super) struct ScoreTableCache(Mutex<Buckets>);

impl ScoreTableCache {
    const fn new() -> Self {
        Self(Mutex::new(
            [const { [const { None }; TABLES_PER_SIZE] }; SIZES],
        ))
    }

    fn bucket(size: usize) -> Option<usize> {
        if (MIN_SLOTS..=MAX_CACHED_SLOTS).contains(&size) && size.is_power_of_two() {
            Some((size / MIN_SLOTS).ilog2() as usize)
        } else {
            None
        }
    }

    fn buckets(&self) -> MutexGuard<'_, Buckets> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn get(&self, size: usize) -> Vec<Slot> {
        if let Some(bucket) = Self::bucket(size)
            && let Some(table) = self.buckets()[bucket].iter_mut().find_map(Option::take)
        {
            return table;
        }
        vec![Slot::default(); size]
    }

    pub(super) fn put(&self, mut table: Vec<Slot>) {
        let Some(bucket) = Self::bucket(table.len()) else {
            return;
        };
        table.fill(Slot::default());
        if let Some(slot) = self.buckets()[bucket]
            .iter_mut()
            .find(|slot| slot.is_none())
        {
            *slot = Some(table);
        }
    }
}

#[cfg(test)]
mod tests;
