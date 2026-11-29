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
        Ok(())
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

fn ranked_fan(kind: &str) -> GraphArena {
    let mut bodies = vec![[0.0, 100.0, 40.0, 80.0]];
    let leaves = [85.0, 140.0, 200.0, 260.0];
    bodies.extend(leaves.map(|x| [x - 10.0, 0.0, 20.0, 20.0]));
    let mut edges = leaves
        .into_iter()
        .enumerate()
        .map(|(index, x)| {
            fan_test_edge(
                index,
                index + 2,
                1,
                &[[x, 20.0], [x, 140.0], [40.0, 140.0]],
                true,
            )
        })
        .collect::<Vec<_>>();
    let mut obstacle = [400.0, 200.0, 30.0, 20.0];
    let mut remote = None;
    match kind {
        "capacity" => bodies[0] = [0.0, 128.0, 40.0, 24.0],
        "obstacle" => obstacle = [80.0, 105.0, 30.0, 20.0],
        "outside-label" => obstacle = [100.0, 75.0, 30.0, 20.0],
        "unrelated-route" => {
            remote = Some([130.0, 230.0, 20.0, 20.0]);
            edges.push(fan_test_edge(
                4,
                6,
                7,
                &[
                    [400.0, 210.0],
                    [145.0, 210.0],
                    [145.0, 100.0],
                    [140.0, 100.0],
                    [140.0, 230.0],
                ],
                false,
            ));
        }
        "rounded-foreign" => {
            obstacle = [222.0, 71.0, 30.0, 20.0];
            remote = Some([263.0, 140.0, 20.0, 20.0]);
            edges.push(fan_test_edge(
                4,
                6,
                7,
                &[[235.0, 91.0], [235.0, 94.0], [263.0, 94.0], [263.0, 140.0]],
                false,
            ));
        }
        _ => {}
    }
    bodies.push(obstacle);
    bodies.extend(remote);
    let nodes = bodies
        .into_iter()
        .enumerate()
        .map(|(slot, [x, y, width, height])| {
            json!({
                "id": slot + 1, "topLeft": {"x": x,"y": y}, "width": width, "height": height,
                "fixed": false, "table": false, "isContainer": false, "forceHierarchy": false,
                "active": true, "ownsGraph": true, "nears": []
            })
        })
        .collect::<Vec<_>>();
    let members = (1..=nodes.len()).collect::<Vec<_>>();
    let input = serde_json::from_value(json!({
        "nodes": nodes, "edges": edges, "containers": [[null, members]], "sequences": [],
        "rootHierarchy": false, "extractOnly": false
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    arena.hierarchy_records.push(HierarchyView::default());
    for node in &mut arena.node_state[..5] {
        node.hierarchy = Some(HierarchyId(0));
    }
    if kind == "outside-label" {
        arena.ordered_graph.nodes[5].label = Some(crate::layout_graph::Label {
            text: "Legend".into(),
            width: 80.0,
            height: 32.0,
        });
        arena.set_decoration_positions(5, Some(11), None);
    }
    if kind == "edge-label" {
        arena.ordered_graph.edges[0].label = Some(crate::layout_graph::Label {
            text: "keep".into(),
            width: 36.0,
            height: 20.0,
        });
        arena.edge_labels.insert(
            0,
            crate::layout_graph::source_views::EdgeLabelState {
                anchor: Some(crate::route_output::Anchor::UnlockedMiddle),
                ..Default::default()
            },
        );
    }
    arena
}

fn fan_test_edge(
    slot: usize,
    from: usize,
    to: usize,
    points: &[[f64; 2]],
    marked: bool,
) -> serde_json::Value {
    let route: Vec<_> = points.iter().map(|&[x, y]| Point { x, y }).collect();
    json!({
        "id": 10+slot, "from": from, "to": to, "route": route,
        "arrows": ["none", if marked { "triangle" } else { "none" }]
    })
}

#[test]
fn hierarchy_fan_redistributes_arrivals_only_when_the_local_strip_is_clear() {
    for kind in [
        "detached",
        "obstacle",
        "outside-label",
        "unrelated-route",
        "rounded-foreign",
        "capacity",
        "edge-label",
    ] {
        let mut arena = ranked_fan(kind);
        let original = [0, 1, 2, 3].map(|edge| {
            let route = &arena.edge_routes[&edge];
            (route.as_ptr(), route.clone())
        });
        arena
            .refine_source_hierarchy_fan(arena.root(), Cancellation::None)
            .unwrap();
        let mut positions = Vec::new();
        for (edge, (backing, before)) in original.iter().enumerate() {
            assert_eq!(before[2].y, 140.0, "{kind}");
            let after = &arena.edge_routes[&edge];
            assert_eq!(after[0], before[0], "{kind}");
            if !positions.contains(&after[2].y) {
                positions.push(after[2].y);
            }
            if kind == "detached" {
                assert_ne!(after.as_ptr(), *backing, "{kind}");
            } else {
                assert_eq!(after.as_ptr(), *backing, "{kind}");
                assert_eq!(after, before, "{kind}");
            }
        }
        assert_eq!(
            positions.len(),
            if kind == "detached" { 4 } else { 1 },
            "{kind}"
        );
    }
}

#[test]
fn selected_route_replacement_survives_reuse_of_its_working_address() {
    let mut arena = facing_dogleg();
    let view = arena.root();
    let mut journal = SelectedRouteHeaders::capture(&mut arena, view);
    let intermediate = journal.arena.edge_routes[&0][..2].to_vec();
    let mut reused = journal.arena.edge_routes.insert(0, intermediate).unwrap();
    journal.record_replacements();
    reused[1].x += 1.0;
    let final_route = reused.clone();
    let final_backing = reused.as_ptr();
    journal.arena.edge_routes.insert(0, reused);
    journal.record_replacements();
    assert!(journal.changed());
    journal.install_replacements();
    journal.committed = true;
    drop(journal);
    assert_eq!(arena.edge_routes[&0], final_route);
    assert_eq!(arena.edge_routes[&0].as_ptr(), final_backing);
}
