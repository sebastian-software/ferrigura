//! Pinned nodes (`layout_pinned`): the top-left corner of a pinned node is where the pin puts it,
//! and the other nodes are laid out around it. The graph is Mermaid 13's
//! `e2e/diagrams/flowchart/nightly-check/layout-tala-pins.mmd` as its TALA adapter hands it to the
//! engine (`packages/conformance/src/tala/generated/mermaid/pins-fixture.input.json`).

use std::collections::HashMap;

use ferrigura_tala::{Edge, Graph, Node, Point, layout, layout_pinned};

fn node(id: &str, parent: Option<&str>) -> Node {
    Node {
        id: id.to_owned(),
        parent_id: parent.map(str::to_owned),
        direction: None,
        is_group: false,
        shape: "squareRect".to_owned(),
        width: 152.0,
        height: 41.0,
        label: id.to_owned(),
        label_width: 10.0,
        label_height: 17.0,
    }
}

fn edge(source: &str, target: &str) -> Edge {
    Edge {
        id: format!("L_{source}_{target}_0"),
        source: source.to_owned(),
        target: target.to_owned(),
        source_arrow: false,
        target_arrow: true,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn graph() -> Graph {
    let mut nodes: Vec<Node> = ["A", "B", "C", "D"].map(|id| node(id, None)).into();
    nodes.push(Node {
        is_group: true,
        shape: String::new(),
        width: 0.0,
        height: 0.0,
        label: "Group".to_owned(),
        label_width: 39.0,
        label_height: 17.0,
        ..node("s", None)
    });
    nodes.extend([node("E", Some("s")), node("F", Some("s")), node("G", None)]);
    Graph {
        direction: Some("LR".to_owned()),
        nodes,
        edges: vec![
            edge("A", "B"),
            edge("B", "C"),
            edge("C", "D"),
            edge("A", "D"),
            edge("E", "F"),
            edge("C", "E"),
            edge("G", "E"),
        ],
    }
}

fn pins() -> HashMap<String, Point> {
    [
        ("A", 0.0, 120.0),
        ("B", 200.0, 0.0),
        ("D", 420.0, 200.0),
        ("G", -160.0, 320.0),
    ]
    .into_iter()
    .map(|(id, x, y)| (id.to_owned(), Point { x, y }))
    .collect()
}

#[test]
fn a_pinned_node_keeps_its_top_left_corner_and_the_rest_is_laid_out_around_it() {
    let laid = layout_pinned(&graph(), &pins()).expect("a layout");
    let place = |id: &str| {
        let node = laid.nodes.iter().find(|node| node.id == id).expect(id);
        [node.x, node.y, node.width, node.height]
    };
    // The geometry TALA itself gives the same input (`pins-fixture.json`).
    for (id, expected) in [
        ("A", [0.0, 120.0, 152.0, 41.0]),
        ("B", [200.0, 0.0, 152.0, 41.0]),
        ("C", [186.0, 186.0, 152.0, 41.0]),
        ("D", [420.0, 200.0, 152.0, 41.0]),
        ("E", [122.0, 370.0, 152.0, 41.0]),
        ("F", [122.0, 494.0, 152.0, 41.0]),
        ("G", [-160.0, 320.0, 152.0, 41.0]),
        ("s", [62.0, 310.0, 282.0, 295.0]),
    ] {
        assert_eq!(place(id), expected, "{id}");
    }
    let route = |id: &str| -> Vec<(f64, f64)> {
        let edge = laid.edges.iter().find(|edge| edge.id == id).expect(id);
        edge.points.iter().map(|p| (p.x, p.y)).collect()
    };
    assert_eq!(
        route("L_A_D_0"),
        [(152.0, 140.0), (496.0, 140.0), (496.0, 200.0)]
    );
    assert_eq!(
        route("L_G_E_0"),
        [(-84.0, 361.0), (-84.0, 390.0), (122.0, 390.0)]
    );
}

#[test]
fn a_pin_inside_a_group_is_relative_to_the_group() {
    // `pins-subgraph`: B is pinned at (220, 60) in the group `one`, which TALA places at the
    // origin; the group's corner and its padding of 60 come first.
    let group = |id: &str| Node {
        is_group: true,
        shape: String::new(),
        width: 0.0,
        height: 0.0,
        label: id.to_owned(),
        label_width: 27.0,
        label_height: 17.0,
        ..node(id, None)
    };
    let graph = Graph {
        direction: Some("LR".to_owned()),
        nodes: vec![
            node("A", Some("one")),
            node("B", Some("one")),
            node("C", Some("two")),
            node("D", Some("two")),
            node("E", None),
            group("one"),
            group("two"),
        ],
        edges: vec![
            edge("A", "B"),
            edge("C", "D"),
            edge("B", "C"),
            edge("A", "E"),
        ],
    };
    let pins = HashMap::from([("B".to_owned(), Point { x: 220.0, y: 60.0 })]);
    let laid = layout_pinned(&graph, &pins).expect("a layout");
    let place = |id: &str| {
        let node = laid.nodes.iter().find(|node| node.id == id).expect(id);
        (node.x, node.y)
    };
    assert_eq!(place("one"), (0.0, 0.0));
    assert_eq!(place("B"), (280.0, 120.0));
}

#[test]
fn no_pins_is_the_plain_layout() {
    assert_eq!(
        layout_pinned(&graph(), &HashMap::new()).expect("a layout"),
        layout(&graph()).expect("a layout")
    );
}
