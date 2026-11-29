// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/cancellation_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, MAX_ENGINE_WORK_UNITS};
use crate::source_engine::container_direct::direct_component;

#[test]
fn source_direct_and_alignment_move_cancel_before_work_or_graph_access() {
    let mut graph = arena(1, &[]);
    let root = graph.root();
    graph.view_mut(root).nodes.clear();
    graph.containers_mut(root).clear();
    let before = graph.node_state[0].top_left;
    let polls = Cell::new(0);
    let canceled = || {
        polls.set(polls.get() + 1);
        Some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&canceled);
    assert_eq!(
        direct_component(&mut graph, root, None, None, cancellation, |_, _| {
            panic!("direction work started after cancellation")
        }),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.replace(0), 1);
    let mut guard = WorkGuard::new(
        Cancellation::None,
        "PlacementTransactions",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    let mut transaction = graph
        .begin_placement_transaction(root, Default::default(), &mut guard)
        .unwrap();
    let charged = guard.used();
    let score = AlignScore {
        view: root,
        abductions: None,
        cancellation,
    };
    // The empty graph has no edge at slot zero. The transaction must cancel
    // before a move attempts to inspect the edge.
    let trial = AlignTrial {
        edge: 0,
        nodes: &[],
        delta: Point { x: 1.0, y: 1.0 },
    };
    assert_eq!(
        graph.align_try_move(&score, trial, &mut guard, &mut transaction),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), 1);
    assert_eq!(guard.used(), charged);
    assert_eq!(graph.node_state[0].top_left, before);
    assert!(graph.view(root).nodes.is_empty());
}
