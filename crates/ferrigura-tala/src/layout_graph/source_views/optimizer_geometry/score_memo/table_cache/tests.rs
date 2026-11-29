// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_score_table_test.go.

use std::collections::HashSet;
use std::sync::Barrier;
use std::thread;

use super::*;
use crate::source_engine::score_table_cache_placement_receipt;

fn inventory(cache: &ScoreTableCache) -> (usize, usize) {
    let buckets = cache.buckets();
    let mut identities = HashSet::new();
    let mut slots = 0;
    for (size_class, tables) in buckets.iter().enumerate() {
        for table in tables.iter().flatten() {
            assert_eq!(table.len(), MIN_SLOTS << size_class);
            assert!(table.iter().all(|slot| *slot == Slot::default()));
            assert!(identities.insert(table.as_ptr()));
            slots += table.len();
        }
    }
    assert!(slots <= TABLES_PER_SIZE * ((MIN_SLOTS << SIZES) - MIN_SLOTS));
    (identities.len(), slots)
}

#[test]
fn source_score_table_cache_matches_bounded_releases() {
    let cache = ScoreTableCache::new();
    let mut expected_cached = 0;
    for shift in 0..=9 {
        let size = MIN_SLOTS << shift;
        for round in 0..5 {
            let mut table = cache.get(size);
            assert_eq!(table.len(), size);
            for slot in &mut table {
                slot.version = 7;
                slot.score.length = 1.5;
            }
            cache.put(table);
            let (tables, slots) = inventory(&cache);
            if round == 0 && size <= MAX_CACHED_SLOTS {
                expected_cached += 1;
            }
            assert_eq!(tables, expected_cached);
            println!("FERRIGURA_SCORE_TABLE_BOUNDS {size} {round} {tables} {slots}");
        }
    }
    let retained = {
        let tables = cache.buckets();
        tables[0][0].as_ref().unwrap().as_ptr()
    };
    let best = cache.get(MIN_SLOTS);
    assert_eq!(best.as_ptr(), retained);
    cache.put(best);

    // Fill both reuse slots at once, then return a third live allocation.
    let first = cache.get(MIN_SLOTS);
    let second = cache.get(MIN_SLOTS);
    let excess = cache.get(MIN_SLOTS);
    let expected = [first.as_ptr(), second.as_ptr()];
    cache.put(first);
    cache.put(second);
    cache.put(excess);
    let tables = cache.buckets();
    assert_eq!(
        tables[0]
            .each_ref()
            .map(|slot| slot.as_ref().unwrap().as_ptr()),
        expected
    );
}

#[test]
fn source_score_table_cache_is_bounded_after_concurrent_original_placements() {
    let workers = 3;
    let start = Barrier::new(workers);
    thread::scope(|scope| {
        for worker in 0..workers {
            let start = &start;
            scope.spawn(move || {
                start.wait();
                for trial in 0..4 {
                    let seed = i64::try_from(300 + 10 * worker + trial).unwrap();
                    let result = score_table_cache_placement_receipt(seed);
                    println!("FERRIGURA_SCORE_TABLE_PLACEMENT {result}");
                    inventory(&SCORE_TABLES);
                }
            });
        }
    });
    assert!(inventory(&SCORE_TABLES).0 > 0);
}
