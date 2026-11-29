// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/hierarchy_corridors_test.go.

use std::cell::Cell;

use serde::Deserialize;

use super::*;
use crate::layout_graph::source_views::{HierarchyId, HierarchyView, tests::arena};
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct Receipt {
    points: Vec<[f64; 2]>,
    capacity: usize,
    polls: usize,
    used: u64,
    observed: bool,
    restored: bool,
}

#[test]
fn source_hierarchy_corridor_late_cancel_restores_point_values_and_route_backing() {
    let receipt: Receipt = serde_json::from_str(include_str!("corridor-cancel.json")).unwrap();
    let mut graph = arena(2, &[[0, 1]]);
    graph.hierarchy_records.push(HierarchyView::default());
    for (slot, [x, y, width, height]) in [[290.0, 624.0, 63.0, 66.0], [260.0, 780.0, 62.0, 66.0]]
        .into_iter()
        .enumerate()
    {
        graph.node_state[slot].top_left = Some(Point { x, y });
        graph.node_state[slot].hierarchy = Some(HierarchyId(0));
        graph.ordered_graph.nodes[slot].width = width;
        graph.ordered_graph.nodes[slot].height = height;
    }
    graph.ordered_graph.edges[0].target_arrow = false;
    let original: Vec<_> = receipt
        .points
        .into_iter()
        .map(|[x, y]| Point { x, y })
        .collect();
    let mut points = Vec::with_capacity(receipt.capacity);
    points.extend_from_slice(&original);
    let backing = points.as_ptr();
    graph.edge_routes.insert(0, points);
    let view = graph.root();
    // Source corridorFixture uses Graph.AddNode without indexing root children.
    graph.containers_mut(view).clear();
    let write = Cell::new(false);
    let observed = Cell::new(false);
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        if write.get() {
            observed.set(true);
            return Some(CancelReason::Cancelled);
        }
        None
    };
    let record_write = |slot| {
        assert_eq!(slot, 0);
        write.set(true);
    };
    let result = graph.refine_hierarchy_corridors_with(
        view,
        Cancellation::Poll(&poll),
        |current, view, guard| {
            guard.route_write = Some(&record_write);
            current.refine_live_corridors(view, guard)?;
            assert_eq!(
                current.edge_routes[&0],
                [Point { x: 313.0, y: 690.0 }, Point { x: 313.0, y: 780.0 }],
            );
            assert_eq!(guard.used(), receipt.used);
            Ok(())
        },
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert!(receipt.observed && observed.get());
    assert_eq!(polls.get(), receipt.polls);
    let points = &graph.edge_routes[&0];
    assert!(receipt.restored);
    assert_eq!(*points, original);
    assert_eq!(points.capacity(), receipt.capacity);
    assert_eq!(points.as_ptr(), backing);
}
