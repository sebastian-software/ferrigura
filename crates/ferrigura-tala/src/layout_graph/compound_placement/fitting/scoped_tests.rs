// SPDX-License-Identifier: MPL-2.0
// Observed against D2 b463ea5, internal/layoutgraph/{node,graph}.go.

use super::*;
use crate::Graph;

#[test]
fn fixed_origin_is_applied_before_checking_each_boundary_caption() {
    let mut graph = fixture(false);
    graph.nodes[1].fixed_top_left = Some(Point { x: 80.0, y: 30.0 });
    graph.nodes[1].label = Some(crate::layout_graph::Label {
        text: "wide".to_owned(),
        width: 400.0,
        height: 20.0,
    });
    let mut bodies = vec![
        body("frame", [0.0, 0.0], [300.0, 200.0]),
        body("first", [100.0, 100.0], [40.0, 40.0]),
        body("second", [240.0, 100.0], [40.0, 40.0]),
    ];
    wrap(&graph, 0, &mut bodies);
    assert_eq!(
        (bodies[0].x, bodies[0].y, bodies[0].width, bodies[0].height),
        (-40.0, 10.0, 380.0, 190.0)
    );

    let slots = slots(&graph);
    let mut placed = [
        placed_body(&graph, 1, &bodies[1]),
        placed_body(&graph, 2, &bodies[2]),
    ];
    let result = fit(&graph, &slots, 0, &placed).unwrap();
    assert_eq!((result.width, result.height), (380.0, 190.0));
    let mut frame = placed_body(&graph, 0, &bodies[0]);
    frame.position = Point { x: 100.0, y: 150.0 };
    position_children(&graph, &slots, &frame, &mut placed).unwrap();
    assert_eq!(placed[0].position, Point { x: 240.0, y: 240.0 });
}

#[test]
fn a_fixed_outside_child_caption_contributes_its_own_box() {
    use crate::label_geometry::CaptionAlignment::Middle;
    let mut graph = fixture(false);
    graph.nodes[0].children.truncate(1);
    graph.nodes[1].label = Some(crate::layout_graph::Label {
        text: "fixed".to_owned(),
        width: 120.0,
        height: 20.0,
    });
    graph.nodes[1].packing_decoration.label_position = Some(CaptionPosition::Right(Middle));
    graph.nodes[1].packing_decoration.label_position_fixed = true;
    let mut bodies = [
        body("frame", [0.0, 0.0], [300.0, 200.0]),
        body("first", [60.0, 60.0], [40.0, 40.0]),
    ];
    wrap(&graph, 0, &mut bodies);
    assert_eq!(
        (bodies[0].x, bodies[0].y, bodies[0].width, bodies[0].height),
        (0.0, 0.0, 290.0, 160.0)
    );
}

#[test]
fn nested_pins_only_anchor_their_own_scope_and_foreign_bodies_do_not_move() {
    let mut graph = fixture(true);
    graph.nodes[2].fixed_top_left = Some(Point { x: 28.0, y: 19.0 });
    let slots = slots(&graph);
    let mut placed = [
        placed_body(&graph, 2, &body("deep", [100.0, 130.0], [30.0, 40.0])),
        placed_body(&graph, 1, &body("first", [80.0, 100.0], [100.0, 120.0])),
        placed_body(&graph, 3, &body("second", [240.0, 100.0], [40.0, 40.0])),
    ]
    .to_vec();
    let fitted = fit(&graph, &slots, 0, &placed).unwrap();
    assert_eq!((fitted.width, fitted.height), (320.0, 240.0));

    let frame = placed_body(&graph, 0, &body("frame", [10.0, 10.0], [320.0, 240.0]));
    placed.push(placed_body(
        &graph,
        4,
        &body("foreign", [600.0, 60.0], [40.0, 40.0]),
    ));
    let positions = placed.iter().map(|body| body.position).collect::<Vec<_>>();
    assert_eq!(
        position_children(&graph, &slots, &frame, &mut placed),
        Err(Error::InvalidGraph)
    );
    assert_eq!(
        placed.iter().map(|body| body.position).collect::<Vec<_>>(),
        positions
    );
}

#[test]
fn overflowing_fits_and_child_translations_fail_before_changing_the_scope() {
    let graph = fixture(false);
    let slots = slots(&graph);
    let mut children = [
        placed_body(&graph, 1, &body("first", [-1e308, 0.0], [40.0, 40.0])),
        placed_body(&graph, 2, &body("second", [1e308, 0.0], [40.0, 40.0])),
    ];
    assert!(matches!(
        fit(&graph, &slots, 0, &children),
        Err(Error::InvalidGraph)
    ));
    let frame = placed_body(&graph, 0, &body("frame", [1e308, 0.0], [320.0, 240.0]));
    let before = children.each_ref().map(|child| child.position);
    assert_eq!(
        position_children(&graph, &slots, &frame, &mut children),
        Err(Error::InvalidGraph)
    );
    assert_eq!(children.each_ref().map(|child| child.position), before);
}

fn fixture(nested: bool) -> LayoutGraph {
    let mut nodes = vec![
        serde_json::json!({"id":"frame","isGroup":true,"shape":"rect","width":300,"height":200,"label":"","labelWidth":0,"labelHeight":0}),
        serde_json::json!({"id":"first","parentId":"frame","isGroup":nested,"shape":"rect","width":40,"height":40,"label":"","labelWidth":0,"labelHeight":0}),
    ];
    if nested {
        nodes.push(serde_json::json!({"id":"deep","parentId":"first","isGroup":false,"shape":"rect","width":30,"height":40,"label":"","labelWidth":0,"labelHeight":0}));
    }
    nodes.extend([
        serde_json::json!({"id":"second","parentId":"frame","isGroup":false,"shape":"rect","width":40,"height":40,"label":"","labelWidth":0,"labelHeight":0}),
        serde_json::json!({"id":"foreign","isGroup":false,"shape":"rect","width":40,"height":40,"label":"","labelWidth":0,"labelHeight":0}),
    ]);
    let measured: Graph =
        serde_json::from_value(serde_json::json!({"nodes":nodes,"edges":[]})).unwrap();
    LayoutGraph::translate(&measured).unwrap()
}

fn body(id: &str, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> NodeGeometry {
    NodeGeometry {
        id: id.to_owned(),
        x,
        y,
        width,
        height,
    }
}

fn placed_body(graph: &LayoutGraph, slot: usize, body: &NodeGeometry) -> PlacedBody {
    PlacedBody {
        id: graph.nodes[slot].id,
        position: Point {
            x: body.x,
            y: body.y,
        },
        width: body.width,
        height: body.height,
    }
}

fn slots(graph: &LayoutGraph) -> HashMap<i64, usize> {
    graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect()
}
