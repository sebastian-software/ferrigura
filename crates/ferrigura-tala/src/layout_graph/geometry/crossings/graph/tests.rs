use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};
use std::sync::Arc;

use super::*;
use crate::limits::{CancelReason, WorkErrorKind};

const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

const ROOT_CROSSING: [(usize, Point); 4] = [
    (0, point(0.5, 0.5)),
    (0, point(10.5, 10.5)),
    (0, point(0.5, 10.5)),
    (0, point(10.5, 0.5)),
];
const ROOT_EDGES: [Option<[usize; 2]>; 2] = [Some([0, 1]), Some([2, 3])];

type PositionedNodes = Vec<(usize, Point)>;

fn levels() -> (PositionedNodes, [Option<[usize; 2]>; 6]) {
    let mut nodes = ROOT_CROSSING.to_vec();
    nodes.push((0, point(120.0, 120.0)));
    nodes.extend(ROOT_CROSSING.map(|(_, center)| (1, point(center.x + 100.0, center.y + 100.0))));
    (
        nodes,
        [
            ROOT_EDGES[0],
            ROOT_EDGES[1],
            Some([5, 6]),
            Some([7, 8]),
            Some([0, 5]),
            None,
        ],
    )
}

fn cancel_on_poll(calls: &Cell<usize>, cancel_at: usize) -> impl Fn() -> Option<CancelReason> + '_ {
    move || {
        calls.set(calls.get() + 1);
        (calls.get() >= cancel_at).then_some(CancelReason::Cancelled)
    }
}

fn assert_cancelled(result: Result<i64, WorkError>) {
    assert_eq!(result.unwrap_or(0), 0);
    let error = result.unwrap_err();
    assert_eq!(
        error.kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
    assert_eq!(error.to_string(), "EdgeLength: context canceled");
}

fn assert_scratch_released() {
    CROSSING_SCRATCH.with(|scratch| {
        let scratch = scratch.borrow();
        assert!(scratch.level_slots.is_empty());
        assert!(scratch.groups.iter().all(Vec::is_empty));
    });
}

#[test]
fn graph_crossing_poll_cancels_during_the_pair_scan() {
    let calls = Cell::new(0);
    let poll = cancel_on_poll(&calls, 4);
    let positioned = |node: usize| ROOT_CROSSING.get(node).copied();
    assert_cancelled(graph_edge_crossings(
        ROOT_EDGES,
        positioned,
        Cancellation::Poll(&poll),
    ));
    assert_eq!(calls.get(), 4);
    assert_scratch_released();
    assert_eq!(
        graph_edge_crossings(ROOT_EDGES, positioned, Cancellation::None),
        Ok(1)
    );
}

#[test]
fn empty_graph_crossing_count_checks_final_cancellation() {
    let calls = Cell::new(0);
    let poll = cancel_on_poll(&calls, 2);
    assert_cancelled(graph_edge_crossings(
        [],
        |_| None,
        Cancellation::Poll(&poll),
    ));
    assert_eq!(calls.get(), 2);
    assert_scratch_released();
}

#[test]
fn cancelling_graph_crossing_grouping_releases_scratch_for_the_next_graph() {
    let calls = Cell::new(0);
    let poll = cancel_on_poll(&calls, 3);
    assert_cancelled(graph_edge_crossings(
        [Some([0, 1]); 65],
        |node| ROOT_CROSSING.get(node).copied(),
        Cancellation::Poll(&poll),
    ));
    assert_eq!(calls.get(), 3);
    assert_scratch_released();
    let (nodes, edges) = levels();
    assert_eq!(
        graph_edge_crossings(edges, |node| nodes.get(node).copied(), Cancellation::None),
        Ok(2)
    );
}

#[test]
fn graph_crossings_group_by_level_and_release_reused_scratch() {
    let (nodes, edges) = levels();
    let positioned = |node| nodes.get(node).copied();
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    for _ in 0..25 {
        assert_eq!(graph_edge_crossings(edges, positioned, cancellation), Ok(2));
        assert_scratch_released();
        assert_eq!(graph_edge_crossings([], |_| None, cancellation), Ok(0));
        assert_scratch_released();
    }
}

#[test]
fn graph_crossing_scratch_releases_after_prior_context_panic() {
    let (nodes, edges) = levels();
    let positioned = |node| nodes.get(node).copied();
    let calls = Cell::new(0);
    let sentinel = Arc::new(0_i32);
    let panic_during_group = || {
        calls.set(calls.get() + 1);
        if calls.get() == 3 {
            panic_any(sentinel.clone());
        }
        None
    };
    let resource = catch_unwind(AssertUnwindSafe(|| {
        graph_edge_crossings(edges, positioned, Cancellation::Poll(&panic_during_group))
    }));
    let panic = resource.unwrap_err().downcast::<Arc<i32>>().unwrap();
    assert!(Arc::ptr_eq(&panic, &sentinel));
    assert_scratch_released();
    assert_eq!(
        graph_edge_crossings(edges, positioned, Cancellation::None),
        Ok(2)
    );
}

#[test]
fn graph_crossing_scratch_is_independent_across_concurrent_evaluations() {
    let (nodes, edges) = levels();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let positioned = |node| nodes.get(node).copied();
            scope.spawn(move || {
                for _ in 0..50 {
                    assert_eq!(
                        graph_edge_crossings(edges, positioned, Cancellation::None),
                        Ok(2)
                    );
                }
            });
        }
    });
}

#[test]
fn nested_graph_crossing_evaluation_keeps_outer_scratch_intact() {
    let positioned = |node: usize| ROOT_CROSSING.get(node).copied();
    let calls = Cell::new(0);
    let nested = || {
        calls.set(calls.get() + 1);
        if calls.get() == 3 {
            assert_eq!(
                graph_edge_crossings(ROOT_EDGES, positioned, Cancellation::None),
                Ok(1)
            );
        }
        None
    };
    assert_eq!(
        graph_edge_crossings(ROOT_EDGES, positioned, Cancellation::Poll(&nested)),
        Ok(1)
    );
    assert_scratch_released();
}
