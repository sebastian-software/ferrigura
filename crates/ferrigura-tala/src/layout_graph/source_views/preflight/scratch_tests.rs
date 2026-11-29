// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/pool_bounds_test.go.

use super::*;

#[test]
fn source_layout_scratch_bounds_preflight_inventory_and_child_walk() {
    drop(PREFLIGHT_SCRATCH.with(Cell::take));
    drop(ScratchLease::<PreflightScratch>::new());
    assert!(PREFLIGHT_SCRATCH.with(Cell::take).is_some());
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded small preflight retained");
    let over = MAX_RETAINED_ENTRIES + 1;
    for index in 0..4 {
        let mut large = ScratchLease::<PreflightScratch>::new();
        match index {
            0 => large.lists[1].reserve_exact(over),
            1 => large.child_walk.children.reserve_exact(over),
            2 => large.child_walk.known.reserve_exact(over),
            3 => large.slots[1].extend((0..over).map(|slot| (slot, slot))),
            _ => unreachable!(),
        }
        drop(large);
        assert!(PREFLIGHT_SCRATCH.with(Cell::take).is_none());
        println!("TALA_SOURCE_LAYOUT_SCRATCH bounded preflight {index} dropped");
    }
}

#[test]
fn source_layout_scratch_bounds_parent_relation_overflow() {
    drop(PARENT_SCRATCH.with(Cell::take));
    let nodes = (0..10).collect::<Vec<_>>();
    let mut work = WorkGuard::new(Cancellation::None, "parent", 1000).unwrap();
    check_parents(&nodes, Some, |_| None, "parent", &mut work).unwrap();
    assert_eq!(work.used(), 10);
    let small = ScratchLease::<ParentRelationScratch>::new();
    assert!(small.known.capacity() >= 10);
    assert!(small.known.is_empty());
    drop(small);
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded small parent relation retained");

    let mut oversized = ScratchLease::<ParentRelationScratch>::new();
    oversized
        .extra
        .extend((0..=MAX_RETAINED_ENTRIES).map(|slot| (slot, 1)));
    drop(oversized);
    assert!(PARENT_SCRATCH.with(Cell::take).is_none());
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded parent relation dropped");
}
