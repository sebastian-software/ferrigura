// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/sequences_regression_test.go.

use super::*;
use crate::layout_graph::{
    source_trees::source_fixture,
    source_views::{SequenceId, SequenceView},
};
use crate::node_shape::STEP_WEDGE_WIDTH;
use serde_json::json;

#[test]
fn sync_sequences_in_graph_moves_only_steps_of_active_vessels() {
    let width = 200.0 - STEP_WEDGE_WIDTH;
    let first = [1000.0, 1100.0 - STEP_WEDGE_WIDTH];
    let second = [1500.0, 1600.0 - STEP_WEDGE_WIDTH];
    let nodes: Vec<_> = [first[0], first[1], second[0], second[1], 2000.0, 2000.0]
        .into_iter()
        .enumerate()
        .map(|(slot, x)| {
            json!({
                "id":slot + 1,"fixed":false,"topLeft":{"x":x,"y":1000.0},
                "width":if slot < 4 { 100.0 } else { width },"height":100.0,
                "table":false,"active":([2,3,4].contains(&slot)),"ownsGraph":true,
                "isContainer":false,"forceHierarchy":false,"nears":[],
            })
        })
        .collect();
    let request = serde_json::from_value(json!({
        "nodes":nodes,"edges":[],"containers":[[null,[5,3,4]]],
        "sequences":[],"rootHierarchy":false,"extractOnly":false,
    }))
    .unwrap();
    let mut arena = source_fixture(&request).unwrap();
    let root = arena.root();
    arena.view_mut(root).nodes = vec![4, 2, 3];
    for (vessel, members) in [(4, [0, 1]), (5, [2, 3])] {
        let id = SequenceId(arena.sequence_records.len());
        arena.sequence_records.push(SequenceView {
            vessel: Some(vessel),
            nodes: members.to_vec().into(),
            ..SequenceView::default()
        });
        arena.sequences_mut(root).insert(vessel, id);
    }

    arena.sync_source_sequences(root).unwrap();

    let xs = [2000.0, 2100.0 - STEP_WEDGE_WIDTH, second[0], second[1]];
    for (state, x) in arena.node_state[..4].iter().zip(xs) {
        assert_eq!(state.top_left, Some(Point { x, y: 1000.0 }));
    }
    assert_eq!(arena.ordered_graph.nodes[4].width, width);
    assert_eq!(arena.ordered_graph.nodes[5].width, width);
}
