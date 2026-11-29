// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sized_optimizer_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, Cancellation, MAX_OPTIMIZATION_WORK_UNITS, WorkError};

thread_local! {
    static SWAPPED_FIRST: Cell<Option<Point>> = const { Cell::new(None) };
}

pub(super) struct SwapObservation(Option<Point>);

impl Drop for SwapObservation {
    fn drop(&mut self) {
        SWAPPED_FIRST.set(self.0);
    }
}

pub(super) fn observe_swap(arena: &GraphArena, first: usize) -> SwapObservation {
    SwapObservation(SWAPPED_FIRST.replace(arena.node_state[first].top_left))
}

#[test]
fn source_sized_swap_restores_both_positions_during_symmetry_cancellation() {
    let mut graph = arena(2, &[]);
    let view = graph.root();
    graph.compute_cell_size(view);
    graph.view_mut(view).cell_size = 100.0;
    let first = Point { x: 0.0, y: 0.0 };
    let second = Point { x: 80.0, y: 0.0 };
    for (slot, point) in [first, second].into_iter().enumerate() {
        graph.node_state[slot].top_left = Some(point);
        graph.node_state[slot].position_identity = 100 + slot as u64;
        graph.ordered_graph.nodes[slot].width = 10.0;
        graph.ordered_graph.nodes[slot].height = 10.0;
    }
    let total = Cell::new(0);
    let swapped_polls = Cell::new(0);
    let callback = || {
        total.set(total.get() + 1);
        if SWAPPED_FIRST.get() != Some(second) {
            return None;
        }
        swapped_polls.set(swapped_polls.get() + 1);
        (swapped_polls.get() > 3).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&callback);
    let mut work =
        OptimizationWorkGuard::new(cancellation, "LocalOptimize", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap();
    let mut index = OptimizerSpatialIndex::default();
    index.rebuild(&graph, view, &mut work).unwrap();
    let result = SizedSwapScratch::default().best_candidate(
        &mut graph,
        &mut index,
        SizedSwapRequest {
            view,
            node: 0,
            abductions: None,
            current: None,
        },
        &mut GoRand::new(1),
        cancellation.into(),
        &mut work,
    );
    assert_eq!(
        result,
        Err(GuardedOptimizerError::Scoring(WorkError {
            location: "EdgeLength",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        }))
    );
    assert_eq!(swapped_polls.get(), 4);
    assert!(SWAPPED_FIRST.get().is_none());
    assert_eq!(graph.node_state[0].top_left, Some(first));
    assert_eq!(graph.node_state[1].top_left, Some(second));
    assert_eq!(graph.node_state[0].position_identity, 100);
    assert_eq!(graph.node_state[1].position_identity, 101);
    println!(
        "FERRIGURA_SIZED_SWAP_CANCEL {} {} {} restored",
        total.get(),
        swapped_polls.get(),
        work.used()
    );
}
