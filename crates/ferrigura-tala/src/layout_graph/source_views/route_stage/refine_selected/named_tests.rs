// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/selected_routes_test.go.

use std::cell::Cell;

use serde_json::json;

use super::*;
use crate::{
    layout_graph::{
        source_trees::source_fixture,
        source_views::{HierarchyId, HierarchyView},
    },
    limits::CancelReason,
};

fn facing_dogleg() -> GraphArena {
    let nodes: Vec<_> = [[290.0, 624.0, 63.0], [260.0, 780.0, 62.0]]
        .into_iter()
        .enumerate()
        .map(|(slot, [x, y, width])| {
            json!({
                "id": slot + 1, "topLeft": {"x": x, "y": y}, "width": width, "height": 66,
                "fixed": false, "table": false, "isContainer": false, "forceHierarchy": false,
                "active": true, "ownsGraph": true, "nears": []
            })
        })
        .collect();
    let route =
        [[313., 690.], [313., 735.], [286., 735.], [286., 780.]].map(|[x, y]| Point { x, y });
    let input = serde_json::from_value(json!({
        "nodes": nodes, "edges": [{"id": 10, "from": 1, "to": 2, "route": route, "arrows": ["none", "none"]}],
        "containers": [[null, [1, 2]]], "sequences": [], "rootHierarchy": false, "extractOnly": false
    })).unwrap();
    let mut arena = source_fixture(&input).unwrap();
    arena.hierarchy_records.push(HierarchyView::default());
    for node in &mut arena.node_state {
        node.hierarchy = Some(HierarchyId(0));
    }
    arena
}

#[test]
fn cancellation_at_selected_route_commit_restores_the_hierarchy_winner() {
    let mut accepted = facing_dogleg();
    let count = Cell::new(0);
    let observe = || {
        count.set(count.get() + 1);
        None
    };
    assert_eq!(
        accepted.refine_source_selected_routes(accepted.root(), Cancellation::Poll(&observe)),
        Ok(SelectedRefinementOutcome::Complete)
    );
    assert_eq!(
        accepted.selected_route(0),
        [Point { x: 313.0, y: 690.0 }, Point { x: 313.0, y: 780.0 }]
    );

    let mut arena = facing_dogleg();
    let before = arena.edge_routes[&0].clone();
    let original_backing = arena.edge_routes[&0].as_ptr();
    let original_capacity = arena.edge_routes[&0].capacity();
    let checks = Cell::new(count.get());
    let stop_at_commit = || {
        checks.set(checks.get() - 1);
        (checks.get() == 0).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        arena.refine_source_selected_routes(arena.root(), Cancellation::Poll(&stop_at_commit)),
        Err(Error::Cancelled)
    );
    assert_eq!(checks.get(), 0);
    assert_eq!(arena.edge_routes[&0], before);
    assert_eq!(arena.edge_routes[&0].as_ptr(), original_backing);
    assert_eq!(arena.edge_routes[&0].capacity(), original_capacity);
}
