// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placementcost/edge_length_runtime_test.go.

use std::cell::Cell;

use super::{Cancellation, SourceEdgeLengthOptions, WorkError};
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, WorkErrorKind};

#[test]
fn source_node_edge_length_cancels_when_the_incidence_scan_begins() {
    let mut arena = arena(2, &[[0, 1]]);
    let root = arena.root();
    arena.containers_mut(root).clear();
    arena.ordered_graph.edges[0].target_arrow = false;
    let options = SourceEdgeLengthOptions {
        abductions: Some(&[]),
        ..SourceEdgeLengthOptions::SIZELESS
    };
    let calls = Cell::new(0);
    let cancel = || {
        let calls_before = calls.get();
        calls.set(calls_before + 1);
        (calls_before >= 3).then_some(CancelReason::Cancelled)
    };
    let expected = WorkError {
        location: "EdgeLength",
        kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
    };
    let got = arena
        .source_node_edge_length(0, options, Cancellation::Poll(&cancel))
        .unwrap_err();
    assert_eq!(got, expected);
    assert_eq!(calls.get(), 4);
    println!(
        "TALA_SOURCE_SCORING_CANCEL {}",
        serde_json::json!([got.location, calls.get(), "canceled"])
    );
}

#[test]
fn source_scoring_entry_points_reject_preexisting_signal_cancellation() {
    let chain: Vec<_> = (0..11).map(|node| [node, node + 1]).collect();
    let mut arena = arena(12, &chain);
    for (slot, state) in arena.node_state.iter_mut().enumerate() {
        let number = f64::from(u32::try_from(slot).unwrap());
        state.top_left = Some(crate::Point {
            x: number * 40.0,
            y: f64::from(u32::try_from((slot % 4) * 30).unwrap()),
        });
        let body = &mut arena.ordered_graph.nodes[slot];
        body.width = 20.0 + number;
        body.height = 10.0 + f64::from(u32::try_from(slot % 3).unwrap());
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
    let root = arena.root();
    let nodes = arena.view(root).nodes.clone();
    arena.compute_cell_size(root);
    let polls = Cell::new(0);
    let canceled = || {
        polls.set(polls.get() + 1);
        Some(CancelReason::Cancelled)
    };
    let signal = Cancellation::Signal(&canceled);
    let options = SourceEdgeLengthOptions::POSITIONED;
    let mut scorer = super::PositionedScoreSweep::new(0, options);
    let outcomes = [
        (
            "EdgeLength",
            arena.source_edge_length(root, options, signal).map(|_| ()),
        ),
        (
            "NodesEdgeLength",
            arena
                .source_nodes_edge_length(&nodes, options, signal)
                .map(|_| ()),
        ),
        (
            "NodeEdgeLength",
            arena
                .source_node_edge_length(0, options, signal)
                .map(|_| ()),
        ),
        ("Score", scorer.score(&mut arena, signal, None).map(|_| ())),
        (
            "NodeSymmetry",
            arena.source_node_symmetry(0, None, signal).map(|_| ()),
        ),
        (
            "NodesSymmetry",
            arena
                .source_nodes_symmetry(&nodes, None, signal)
                .map(|_| ()),
        ),
        (
            "ColumnCrossingCost",
            arena
                .source_column_crossing_cost(0, None, signal)
                .map(|_| ()),
        ),
        (
            "GraphEdgeCrossings",
            arena.source_graph_edge_crossings(root, signal).map(|_| ()),
        ),
        (
            "ContainerAlignmentCost",
            arena
                .source_container_alignment_cost(root, signal)
                .map(|_| ()),
        ),
    ];
    assert_eq!(polls.get(), outcomes.len());
    for (name, outcome) in outcomes {
        let error = outcome.unwrap_err();
        assert_eq!(error.location, "EdgeLength", "{name}");
        assert_eq!(
            error.kind,
            WorkErrorKind::Cancelled(CancelReason::Cancelled),
            "{name}"
        );
        println!(
            "TALA_SOURCE_SCORING_CANCELED_ENTRY {}",
            serde_json::json!([name, error.location, "canceled"])
        );
    }
}

mod inline_reference;

mod memo;
