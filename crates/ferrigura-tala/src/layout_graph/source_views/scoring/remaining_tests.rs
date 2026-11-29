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
