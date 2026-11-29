// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/pool_bounds_test.go.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::Cancellation;

#[test]
fn source_layout_scratch_aborted_descendant_walk_clears_lists() {
    for name in ["walk descendants", "walk exceptions"] {
        drop(DESCENDANT_SCRATCH.with(Cell::take));
        let mut graph = arena(9, &[]);
        let root = graph.root();
        graph.node_state[0].is_container = true;
        graph.containers_mut(root).insert(Some(0), (1..9).collect());
        let calls = Cell::new(0);
        let poll = || {
            let checked = calls.get() + 1;
            calls.set(checked);
            assert_eq!(checked, 1, "abort the graph walk with populated scratch");
            None
        };
        let mut work = WorkGuard::new(Cancellation::Poll(&poll), "walk", 1000).unwrap();
        let aborted = catch_unwind(AssertUnwindSafe(|| {
            if name == "walk descendants" {
                graph
                    .all_descendants_with_work(root, Some(0), true, &mut work)
                    .unwrap();
            } else {
                let mut scratch = ScratchLease::<DescendantScratch>::new();
                assert_eq!(
                    graph.walk_descendants(root, Some(0), true, &mut scratch),
                    16
                );
                scratch.except_descendants();
                assert_eq!(scratch.exceptions, (1..9).collect::<Vec<_>>());
                work.finish().unwrap();
            }
        }));
        assert!(aborted.is_err());
        assert_eq!(calls.get(), 2);
        let retained = ScratchLease::<DescendantScratch>::new();
        assert!(retained.pending.is_empty());
        assert!(retained.visited.is_empty());
        assert!(retained.seen.is_empty());
        assert!(retained.descendants.is_empty());
        assert!(retained.exceptions.is_empty());
        assert!(retained.descendants.capacity() >= 8);
        if name == "walk exceptions" {
            assert!(retained.exceptions.capacity() >= 8);
        }
        drop(retained);
        assert_eq!(
            graph.all_descendants(root, Some(0), true),
            (1..9).collect::<Vec<_>>()
        );
        println!("TALA_SOURCE_LAYOUT_SCRATCH aborted {name} cleared");
    }
}

#[test]
fn source_layout_scratch_bounds_the_descendant_walk() {
    drop(DESCENDANT_SCRATCH.with(Cell::take));
    let mut small = ScratchLease::<DescendantScratch>::new();
    small.pending.reserve_exact(64);
    drop(small);
    let retained = DESCENDANT_SCRATCH.with(Cell::take).unwrap();
    assert!(retained.pending.capacity() >= 64);
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded small descendant retained");
    let over = MAX_RETAINED_ENTRIES + 1;
    for index in 0..5 {
        let mut scratch = ScratchLease::<DescendantScratch>::new();
        match index {
            0 => scratch.pending.reserve_exact(over),
            1 => scratch.visited.reserve_exact(over),
            2 => scratch.descendants.reserve_exact(over),
            3 => scratch.exceptions.reserve_exact(over),
            4 => scratch.seen.extend(0..over),
            _ => unreachable!(),
        }
        drop(scratch);
        assert!(DESCENDANT_SCRATCH.with(Cell::take).is_none());
        println!("TALA_SOURCE_LAYOUT_SCRATCH bounded descendant {index} dropped");
    }
}
