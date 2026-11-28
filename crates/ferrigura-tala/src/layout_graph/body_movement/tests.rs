// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node_test.go.

use super::*;
use crate::{Graph, Node};

#[test]
fn relative_movement_preserves_fractional_offsets_on_parent_and_child() {
    let (graph, mut bodies) = parent_and_child();
    move_bodies(
        &mut bodies,
        Some(&graph),
        0,
        Movement::By(Point { x: 0.5, y: 1.25 }),
    );
    assert_eq!(position(&bodies[0]), Point { x: 10.5, y: 11.25 });
    assert_eq!(position(&bodies[1]), Point { x: 15.5, y: 16.25 });
}

#[test]
fn absolute_and_relative_movement_use_the_original_delta_arithmetic() {
    let (graph, mut bodies) = parent_and_child();
    bodies[0].x = 1_000_000_000.0;
    let original = bodies.clone();
    move_bodies(
        &mut bodies,
        Some(&graph),
        0,
        Movement::To(Point {
            x: 0.000_000_03,
            y: 12.25,
        }),
    );
    assert_eq!(position(&bodies[0]), Point { x: 0.0, y: 12.25 });
    assert_eq!(
        position(&bodies[1]),
        Point {
            x: -999_999_985.0,
            y: 17.25
        }
    );

    bodies = original;
    move_bodies(
        &mut bodies,
        Some(&graph),
        0,
        Movement::By(Point {
            x: 0.000_000_03,
            y: 1.25,
        }),
    );
    assert_eq!(
        position(&bodies[0]),
        Point {
            x: 1_000_000_000.0,
            y: 11.25
        }
    );
    assert_eq!(
        position(&bodies[1]),
        Point {
            x: 15.000_000_03,
            y: 16.25
        }
    );
}

#[test]
fn mirroring_uses_the_full_extent_of_asymmetric_loop_bounds() {
    let reserve = |left, top, right, bottom| LoopExtents {
        left,
        top,
        right,
        bottom,
    };
    let no_loops = LoopExtents::default();
    for (size, origin, offsets) in [
        (40.0, [20.0, 20.0], reserve(10.0, 10.0, 0.0, 0.0)),
        (40.0, [10.0, 10.0], reserve(0.0, 0.0, 10.0, 10.0)),
        (25.0, [20.0, 25.0], reserve(10.0, 15.0, 15.0, 10.0)),
    ] {
        let mut plain = body("plain", [10.0, 10.0], 50.0);
        let mut loop_host = body("with-loop", origin, size);
        assert_eq!(bounds(&plain, no_loops), bounds(&loop_host, offsets));
        mirror_body(&mut plain, no_loops, (true, true));
        mirror_body(&mut loop_host, offsets, (true, true));
        assert_eq!(bounds(&plain, no_loops), bounds(&loop_host, offsets));
        assert_eq!(bounds(&plain, no_loops), [[-60.0, -60.0], [-10.0, -10.0]]);
    }
}

fn parent_and_child() -> (LayoutGraph, Vec<NodeGeometry>) {
    let bodies = vec![
        body("parent", [10.0, 10.0], 20.0),
        body("child", [15.0, 15.0], 10.0),
    ];
    let graph = LayoutGraph::translate(&Graph {
        direction: None,
        edges: Vec::new(),
        nodes: bodies
            .iter()
            .enumerate()
            .map(|(index, body)| Node {
                id: body.id.clone(),
                parent_id: (index == 1).then(|| "parent".to_owned()),
                direction: None,
                is_group: index == 0,
                shape: "rectangle".to_owned(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    })
    .unwrap();
    (graph, bodies)
}

fn body(id: &str, [x, y]: [f64; 2], size: f64) -> NodeGeometry {
    NodeGeometry {
        id: id.to_owned(),
        x,
        y,
        width: size,
        height: size,
    }
}

fn position(body: &NodeGeometry) -> Point {
    Point {
        x: body.x,
        y: body.y,
    }
}

fn bounds(body: &NodeGeometry, loops: LoopExtents) -> [[f64; 2]; 2] {
    [
        [body.x - loops.left, body.y - loops.top],
        [
            body.x + body.width + loops.right,
            body.y + body.height + loops.bottom,
        ],
    ]
}
