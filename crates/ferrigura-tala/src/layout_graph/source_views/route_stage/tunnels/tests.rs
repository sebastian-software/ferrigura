// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/tunnel_test.go.

use super::*;
use crate::{
    Point,
    layout_graph::source_views::{SequenceId, SequenceView, tests::arena},
    limits::Cancellation,
};

#[test]
fn source_narrow_sequence_step_retains_a_vertical_tunnel_in_both_orders() {
    let mut arena = arena(3, &[]);
    let view = arena.root();
    arena.view_mut(view).nodes = vec![0, 1];
    for (node, origin) in arena
        .ordered_graph
        .nodes
        .iter_mut()
        .zip([0.0, 100.0, 200.0])
    {
        node.width = 30.0;
        node.height = 40.0;
        arena.node_state[node.input_index].top_left = Some(Point { x: 0.0, y: origin });
    }
    arena.node_state[0].sequence = Some(SequenceId(0));
    arena.sequence_records.push(SequenceView {
        nodes: vec![0, 2].into(),
        ..SequenceView::default()
    });
    let mut guard = SourceRouteGuard::new(Cancellation::None, 100).unwrap();
    for pair in [[0, 1], [1, 0]] {
        let ranges = arena
            .source_tunnel_ranges(view, pair, false, &mut guard)
            .unwrap()
            .unwrap();
        assert!(!ranges.horizontal);
        assert_eq!(ranges.spans.len(), 1);
        assert_eq!([ranges.spans[0].start, ranges.spans[0].end], [0.0, 15.0]);
    }
    assert_eq!(guard.used(), 10);
}
