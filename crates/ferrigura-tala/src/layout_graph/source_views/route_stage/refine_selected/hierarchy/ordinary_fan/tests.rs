// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ordinary_fan_lanes_test.go.

use serde_json::json;

use super::*;
use crate::layout_graph::{Label, source_trees::source_fixture};

fn fixture(mode: &str) -> GraphArena {
    let mut bodies = vec![[0.0, 180.0, 160.0, 50.0]];
    let mut edges = Vec::new();
    let mut source = 0;
    for i in 0..3 {
        let mut x = 200.0 + i as f64 * 60.0;
        if mode != "parallel" || i == 0 {
            bodies.push([x - 30.0, 0.0, 60.0, 50.0]);
            source = bodies.len();
        } else {
            x = 200.0;
        }
        let route = [[x, 50.0], [x, 115.0], [80.0, 115.0], [80.0, 180.0]].map(|[x, y]| {
            if mode == "rotated" {
                Point { x: y, y: x }
            } else {
                Point { x, y }
            }
        });
        edges.push(json!({
            "id": 40 + i, "from": source, "to": 1, "route": route,
            "arrows": [if mode == "bidirectional" { "triangle" } else { "none" }, "triangle"]
        }));
    }
    if mode == "blocked" {
        bodies.push([0.0, 105.0, 350.0, 20.0]);
    }
    let nodes = bodies
        .into_iter()
        .enumerate()
        .map(|(slot, [x, y, w, h])| {
            let [x, y, width, height] = if mode == "rotated" {
                [y, x, h, w]
            } else {
                [x, y, w, h]
            };
            json!({
                "id": slot + 1, "topLeft": {"x": x, "y": y},
                "width": width, "height": height, "fixed": false, "table": false,
                "isContainer": false, "forceHierarchy": slot == 0 && mode == "forced",
                "active": true, "ownsGraph": true, "nears": []
            })
        })
        .collect::<Vec<_>>();
    let members = (1..=nodes.len()).collect::<Vec<_>>();
    let input = serde_json::from_value(json!({
        "nodes": nodes, "edges": edges, "containers": [[null, members]], "sequences": [],
        "rootHierarchy": mode == "root", "extractOnly": false
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    if mode == "parallel" {
        arena.ordered_graph.nodes[0].label = Some(Label {
            text: "outside".into(),
            width: 12.0,
            height: 12.0,
        });
        arena.set_decoration_positions(0, Some(2), None);
    }
    arena
}

#[test]
fn source_ordinary_fan_obeys_selection_hierarchy_caption_and_port_constraints() {
    for mode in [
        "fan",
        "parallel",
        "rotated",
        "bidirectional",
        "blocked",
        "unselected",
        "root",
        "forced",
    ] {
        let mut arena = fixture(mode);
        let before = [0, 1, 2].map(|edge| {
            let route = &arena.edge_routes[&edge];
            (route.as_ptr(), route.clone())
        });
        let selected: &[usize] = if mode == "unselected" {
            &[0]
        } else {
            &[0, 1, 2]
        };
        arena
            .refine_source_ordinary_fan(arena.root(), selected, Cancellation::None)
            .unwrap();
        let moved = matches!(mode, "fan" | "parallel" | "rotated");
        for (edge, (backing, prior)) in before.iter().enumerate() {
            let actual = &arena.edge_routes[&edge];
            if !moved {
                assert_eq!((actual.as_ptr(), actual), (*backing, prior), "{mode}");
                continue;
            }
            assert_eq!(actual.len(), 4, "{mode}");
            if mode != "parallel" {
                assert_eq!(actual[0], prior[0], "{mode}");
            }
            for other in 0..edge {
                assert!(
                    !actual.windows(2).any(|leg| {
                        arena.edge_routes[&other]
                            .windows(2)
                            .any(|other_leg| shortcut_segments_meet(leg, other_leg))
                    }),
                    "{mode}"
                );
            }
            if mode == "parallel" {
                let label = arena
                    .source_label_host(0)
                    .unwrap()
                    .caption_box(2, [12.0, 12.0]);
                let limits = Some([side_span(label, true), side_span(label, false)]);
                assert!(!segment_intersects_box(
                    Some(actual[2]),
                    Some(actual[3]),
                    limits
                ));
            }
        }
    }
}
