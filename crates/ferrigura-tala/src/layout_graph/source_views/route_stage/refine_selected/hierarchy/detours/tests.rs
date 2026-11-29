// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ordinary_detours_test.go.

use serde_json::json;

use super::*;
use crate::layout_graph::source_trees::source_fixture;

#[test]
fn source_boundary_detour_retains_an_exterior_lane_blocked_by_a_child() {
    let bodies = [
        [0.0, 0.0, 200.0, 500.0],
        [65.0, 400.0, 72.0, 66.0],
        [65.0, 65.0, 72.0, 66.0],
        [0.0, 200.0, 200.0, 66.0],
    ];
    let nodes = bodies.into_iter().enumerate().map(|(slot, [x,y,width,height])| {
        json!({
            "id": slot+1, "parent": (slot != 0).then_some(1), "isContainer": slot == 0,
            "topLeft": {"x": x, "y": y}, "width": width, "height": height, "fixed": false,
            "table": false, "forceHierarchy": false, "active": true, "ownsGraph": true, "nears": []
        })
    }).collect::<Vec<_>>();
    let before =
        [[65.0, 433.0], [-40.0, 433.0], [-40.0, 98.0], [65.0, 98.0]].map(|[x, y]| Point { x, y });
    let input = serde_json::from_value(json!({
        "nodes": nodes,
        "edges": [{"id":10,"from":2,"to":3,"route":before,"arrows":["none","none"]}],
        "containers": [[null,[1]],[1,[2,3,4]]], "sequences": [],
        "rootHierarchy": false, "extractOnly": false
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    let original = arena.edge_routes[&0].as_ptr();
    let capacity = arena.edge_routes[&0].capacity();
    arena
        .refine_source_ordinary_detours(arena.root(), Cancellation::None)
        .unwrap();
    assert_eq!(arena.edge_routes[&0], before);
    assert_eq!(arena.edge_routes[&0].as_ptr(), original);
    assert_eq!(arena.edge_routes[&0].capacity(), capacity);
}

#[test]
fn source_detour_counts_only_crossings_on_painted_straight_runs() {
    let bent = [[0.0, 0.0], [60.0, 0.0], [60.0, 60.0]].map(|[x, y]| Point { x, y });
    let corner = [[58.0, -50.0], [58.0, 2.0], [120.0, 2.0]].map(|[x, y]| Point { x, y });
    let across = [[30.0, -40.0], [30.0, 40.0]].map(|[x, y]| Point { x, y });
    assert!(!cross_on_straight_runs(&bent, &corner));
    assert!(cross_on_straight_runs(&bent, &across));
}
