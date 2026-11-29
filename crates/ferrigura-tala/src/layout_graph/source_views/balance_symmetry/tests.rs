// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{centered_neighbors,symmetry_resource}_test.go.

use std::cell::Cell;
use std::panic::panic_any;

use super::super::tests::arena;
use super::*;
use crate::limits::CancelReason;

fn positioned(boxes: &[[f64; 4]], edges: &[[usize; 2]]) -> GraphArena {
    let mut arena = arena(boxes.len(), edges);
    let root = arena.root();
    arena.containers_mut(root).clear();
    for (slot, &[x, y, width, height]) in boxes.iter().enumerate() {
        arena.ordered_graph.nodes[slot].width = width;
        arena.ordered_graph.nodes[slot].height = height;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    arena
}

fn hubs(second_qualifies: bool) -> GraphArena {
    let mut arena = positioned(
        &[
            [0.0, 40.0, 10.0, 10.0],
            [100.0, 0.0, 10.0, 10.0],
            [100.0, 100.0, 10.0, 10.0],
            [2000.0, 40.0, 10.0, 10.0],
            [2100.0, 0.0, 10.0, 10.0],
            [2100.0, 100.0, 10.0, 10.0],
        ],
        &[[0, 1], [0, 2], [3, 4], [3, 5]],
    );
    if !second_qualifies {
        for edge in [2, 3] {
            arena.edge_columns.insert(edge, [Some(0), None]);
        }
    }
    arena
}

fn positions(arena: &GraphArena) -> Vec<Option<Point>> {
    arena.node_state.iter().map(|node| node.top_left).collect()
}

#[test]
fn balance_respects_the_exact_peer_centerline_on_both_axes() {
    let boxes = [
        [300.0, 400.0, 80.0, 60.0],
        [0.0, 220.0, 80.0, 60.0],
        [250.0, 200.0, 80.0, 100.0],
        [375.0, 220.0, 80.0, 60.0],
    ];
    for transpose in [false, true] {
        let boxes = boxes.map(|[x, y, w, h]| {
            if transpose {
                [y, x, h, w]
            } else {
                [x, y, w, h]
            }
        });
        let mut arena = positioned(&boxes, &[[0, 1], [0, 2], [0, 3]]);
        assert!(arena.source_axis_score(&[1, 2, 3]) > 1.0);
        let mut work = WorkGuard::new(Cancellation::None, "BalanceSymmetry", 1_000_000).unwrap();
        arena
            .balance_source_symmetry(arena.root(), Cancellation::None, &mut work)
            .unwrap();
        let hub = center(arena.node_box(0).unwrap().unwrap());
        assert_eq!(if transpose { hub.y } else { hub.x }, 227.0);
    }
}

#[test]
fn balance_uses_one_budget_for_all_hubs_and_restores_the_stage() {
    let mut baseline = hubs(false);
    let mut work = WorkGuard::new(Cancellation::None, "BalanceSymmetry", 1_000_000).unwrap();
    baseline
        .balance_source_symmetry(baseline.root(), Cancellation::None, &mut work)
        .unwrap();
    assert_eq!(positions(&baseline)[0].unwrap().y, 50.0);
    let capacity = work.used();
    let mut arena = hubs(true);
    let before = positions(&arena);
    let mut work = WorkGuard::new(Cancellation::None, "BalanceSymmetry", capacity).unwrap();
    assert_eq!(
        arena.balance_source_symmetry(arena.root(), Cancellation::None, &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(work.used(), capacity + 1);
    assert_eq!(positions(&arena), before);
}

#[test]
fn balance_preserves_empty_context_preflight() {
    let cancel = Cell::new(false);
    let poll = || cancel.get().then_some(CancelReason::Cancelled);
    let context = Cancellation::Poll(&poll);
    let mut work = WorkGuard::new(context, "BalanceSymmetry", 1_000_000).unwrap();
    let mut arena = positioned(&[], &[]);
    arena
        .balance_source_symmetry(arena.root(), context, &mut work)
        .unwrap();
    cancel.set(true);
    assert_eq!(
        arena.balance_source_symmetry(arena.root(), context, &mut work),
        Err(Error::Cancelled)
    );
}

#[test]
fn balance_rolls_back_an_earlier_commit_after_later_cancellation_or_panic() {
    let count = Cell::new(0);
    let count_polls = || {
        count.set(count.get() + 1);
        None
    };
    let context = Cancellation::Poll(&count_polls);
    let mut baseline = hubs(false);
    let mut work = WorkGuard::new(context, "BalanceSymmetry", 1_000_000).unwrap();
    baseline
        .balance_source_symmetry(baseline.root(), context, &mut work)
        .unwrap();
    assert_eq!(positions(&baseline)[0].unwrap().y, 50.0);
    let first_commit_plus_one = count.get();
    for panic in [false, true] {
        let mut arena = hubs(true);
        let before = positions(&arena);
        let count = Cell::new(0);
        let interrupt = || {
            count.set(count.get() + 1);
            if count.get() < first_commit_plus_one {
                return None;
            }
            if panic {
                panic_any(79_u32);
            }
            Some(CancelReason::Cancelled)
        };
        let context = Cancellation::Poll(&interrupt);
        let mut work = WorkGuard::new(context, "BalanceSymmetry", 1_000_000).unwrap();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            arena.balance_source_symmetry(arena.root(), context, &mut work)
        }));
        if panic {
            assert_eq!(outcome.unwrap_err().downcast_ref::<u32>(), Some(&79));
        } else {
            assert_eq!(outcome.unwrap(), Err(Error::Cancelled));
        }
        assert_eq!(positions(&arena), before);
    }
}

#[test]
fn balance_keeps_both_accepted_centers() {
    let mut arena = hubs(true);
    let mut work = WorkGuard::new(Cancellation::None, "BalanceSymmetry", 1_000_000).unwrap();
    arena
        .balance_source_symmetry(arena.root(), Cancellation::None, &mut work)
        .unwrap();
    for node in [0, 3] {
        assert_eq!(positions(&arena)[node].unwrap().y, 50.0);
    }
}
