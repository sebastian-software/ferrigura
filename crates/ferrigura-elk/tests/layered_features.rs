//! Integration tests exercising ELK Layered layout features: multi-side self-loops, orthogonal
//! routing, all four directions, end/center edge labels, layer constraints, model-order
//! preservation, layout strategies, compound graphs, and hierarchical/north-south ports.

use ferrigura_elk::json::{JsonEdge, JsonLabel, JsonNode, JsonPort};
use ferrigura_elk::layout;
use indexmap::IndexMap;
use serde_json::Value;

fn opts(pairs: &[(&str, &str)]) -> Option<IndexMap<String, Value>> {
    Some(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::String((*v).to_owned())))
            .collect(),
    )
}

fn node(id: &str, width: f64, height: f64) -> JsonNode {
    JsonNode {
        id: id.to_owned(),
        width: Some(width),
        height: Some(height),
        ..JsonNode::default()
    }
}

fn port(id: &str, side: &str) -> JsonPort {
    JsonPort {
        id: id.to_owned(),
        width: Some(6.0),
        height: Some(6.0),
        layout_options: opts(&[("elk.port.side", side)]),
        ..JsonPort::default()
    }
}

fn edge(id: &str, src: &str, dst: &str) -> JsonEdge {
    JsonEdge {
        id: id.to_owned(),
        sources: vec![src.to_owned()],
        targets: vec![dst.to_owned()],
        ..JsonEdge::default()
    }
}

fn label(text: &str, width: f64, height: f64, placement: &str) -> JsonLabel {
    JsonLabel {
        text: Some(text.to_owned()),
        width: Some(width),
        height: Some(height),
        layout_options: opts(&[("elk.edgeLabels.placement", placement)]),
        ..JsonLabel::default()
    }
}

#[test]
fn self_loops_cover_adjacent_opposite_one_side_distributions_orderings_and_labels() {
    // Distinct-port self-loops covering one-side (N-N, E-E, S-S, W-W), adjacent two-side
    // (N-E, E-S, S-W, W-N), and opposite two-side (N-S, E-W) with external edges and labels.
    let pairs: &[(&str, &str)] = &[
        ("NORTH", "NORTH"),
        ("EAST", "EAST"),
        ("SOUTH", "SOUTH"),
        ("WEST", "WEST"),
        ("NORTH", "EAST"),
        ("EAST", "SOUTH"),
        ("SOUTH", "WEST"),
        ("WEST", "NORTH"),
        ("NORTH", "SOUTH"),
        ("EAST", "WEST"),
    ];
    let mut hub = node("hub", 140.0, 100.0);
    hub.layout_options = opts(&[("elk.portConstraints", "FIXED_ORDER")]);
    hub.ports.push(port("ext_in", "WEST"));
    hub.ports.push(port("ext_out", "EAST"));
    let mut edges = vec![
        edge("in_e", "left", "ext_in"),
        edge("out_e", "ext_out", "right"),
    ];
    for (idx, &(s1, s2)) in pairs.iter().enumerate() {
        let p1 = format!("p{idx}a");
        let p2 = format!("p{idx}b");
        hub.ports.push(port(&p1, s1));
        hub.ports.push(port(&p2, s2));
        let mut e = edge(&format!("sl_{idx}"), &p1, &p2);
        e.labels
            .push(label(&format!("L{idx}"), 24.0, 12.0, "CENTER"));
        edges.push(e);
    }
    let root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[
            ("elk.algorithm", "org.eclipse.elk.layered"),
            ("elk.layered.edgeRouting.selfLoopDistribution", "EQUALLY"),
            ("elk.layered.edgeRouting.selfLoopOrdering", "STACKED"),
        ]),
        children: vec![node("left", 50.0, 30.0), hub, node("right", 50.0, 30.0)],
        edges,
        ..JsonNode::default()
    };
    let out = layout(&root, false).expect("multi-side distinct-port self-loop layout");
    assert!(out.graph.width.unwrap_or(0.0) > 0.0);
    assert!(out.graph.edges.iter().all(|e| !e.sections.is_empty()));

    // Hyper-loop (sharing a port across two self-loops) returns Unsupported cleanly.
    let mut hyper = node("h", 80.0, 60.0);
    hyper.layout_options = opts(&[("elk.portConstraints", "FIXED_ORDER")]);
    hyper.ports = vec![
        port("hp0", "NORTH"),
        port("hp1", "EAST"),
        port("hp2", "SOUTH"),
    ];
    let hyper_root = JsonNode {
        id: "root".to_owned(),
        children: vec![hyper],
        edges: vec![edge("he1", "hp0", "hp1"), edge("he2", "hp1", "hp2")],
        ..JsonNode::default()
    };
    assert!(layout(&hyper_root, false).is_err());

    // Exercise SelfLoopDistribution (NORTH, NORTH_SOUTH, EQUALLY) and SelfLoopOrdering
    // (STACKED, SEQUENCED, REVERSE_STACKED) with multiple labeled self-loops on a FREE-port node.
    for dist in ["NORTH", "NORTH_SOUTH", "EQUALLY"] {
        for ord in ["STACKED", "SEQUENCED", "REVERSE_STACKED"] {
            let mut n = node("n", 80.0, 50.0);
            n.layout_options = opts(&[
                ("elk.layered.edgeRouting.selfLoopDistribution", dist),
                ("elk.layered.edgeRouting.selfLoopOrdering", ord),
            ]);
            let mut edges = Vec::new();
            for k in 0..4 {
                let mut e = edge(&format!("l{k}"), "n", "n");
                e.labels.push(label(&format!("L{k}"), 28.0, 12.0, "CENTER"));
                edges.push(e);
            }
            let root = JsonNode {
                id: "root".to_owned(),
                layout_options: opts(&[("elk.algorithm", "org.eclipse.elk.layered")]),
                children: vec![n],
                edges,
                ..JsonNode::default()
            };
            let out = layout(&root, false).expect("self-loop dist/ord layout");
            assert!(out.graph.width.unwrap_or(0.0) > 0.0);
        }
    }
}

#[test]
fn all_four_directions_and_end_center_edge_labels() {
    // Rich graph with north/south/east/west ports, HEAD/TAIL/CENTER edge labels, and a self-loop,
    // run in all 4 directions (RIGHT, LEFT, DOWN, UP).
    for dir in ["RIGHT", "LEFT", "DOWN", "UP"] {
        let mut a = node("a", 80.0, 50.0);
        a.layout_options = opts(&[
            ("elk.portConstraints", "FIXED_ORDER"),
            ("elk.alignment", "LEFT"),
            ("elk.nodeSize.minimum", "(90, 45)"),
            ("elk.nodeLabels.placement", "INSIDE V_TOP H_LEFT"),
        ]);
        a.ports = vec![
            port("a_e1", "EAST"),
            port("a_e2", "EAST"),
            port("a_n1", "NORTH"),
            port("a_s1", "SOUTH"),
        ];
        a.labels.push(JsonLabel {
            text: Some("A".to_owned()),
            width: Some(16.0),
            height: Some(12.0),
            layout_options: opts(&[("elk.nodeLabels.placement", "INSIDE V_BOTTOM H_RIGHT")]),
            ..JsonLabel::default()
        });

        let mut b = node("b", 80.0, 50.0);
        b.layout_options = opts(&[
            ("elk.portConstraints", "FIXED_ORDER"),
            ("elk.alignment", "BOTTOM"),
        ]);
        b.ports = vec![
            port("b_w1", "WEST"),
            port("b_w2", "WEST"),
            port("b_n1", "NORTH"),
            port("b_s1", "SOUTH"),
            port("b_e1", "EAST"),
            port("b_e2", "EAST"),
        ];

        let mut c = node("c", 80.0, 50.0);
        c.layout_options = opts(&[("elk.portConstraints", "FIXED_ORDER")]);
        c.ports = vec![port("c_w1", "WEST"), port("c_n1", "NORTH")];

        let mut e1 = edge("e1", "a_e1", "b_w1");
        e1.labels.push(label("t1", 20.0, 10.0, "TAIL"));
        e1.labels.push(label("c1", 24.0, 10.0, "CENTER"));
        e1.labels.push(label("h1", 20.0, 10.0, "HEAD"));

        let mut e2 = edge("e2", "a_e2", "c_w1");
        e2.labels.push(label("t2", 20.0, 10.0, "TAIL"));
        e2.labels.push(label("c2", 24.0, 10.0, "CENTER"));
        e2.labels.push(label("h2", 20.0, 10.0, "HEAD"));

        let mut e3 = edge("e3", "a_n1", "b_w2");
        e3.labels.push(label("h3", 20.0, 10.0, "HEAD"));

        let e4 = edge("e4", "a_s1", "b_s1");
        let e5 = edge("e5", "b_n1", "c_n1");
        let e_loop = edge("e_loop", "b_e1", "b_e2");

        let root = JsonNode {
            id: "root".to_owned(),
            layout_options: opts(&[
                ("elk.algorithm", "org.eclipse.elk.layered"),
                ("elk.direction", dir),
                ("elk.layered.spacing.baseValue", "25"),
            ]),
            children: vec![a, b, c],
            edges: vec![e1, e2, e3, e4, e5, e_loop],
            ..JsonNode::default()
        };
        let out = layout(&root, false).expect("directional layout");
        assert!(out.graph.width.unwrap_or(0.0) > 0.0);
        assert!(out.graph.height.unwrap_or(0.0) > 0.0);
    }

    // Multiple HEAD/TAIL labeled edges on plain nodes with `mergeEdges` so multiple edges share a
    // port and trigger `EndLabelSorter`.
    let mut me1 = edge("me1", "a", "b");
    me1.labels.push(label("tail1", 20.0, 10.0, "TAIL"));
    me1.labels.push(label("head1", 20.0, 10.0, "HEAD"));
    let mut me2 = edge("me2", "a", "c");
    me2.labels.push(label("tail2", 20.0, 10.0, "TAIL"));
    me2.labels.push(label("head2", 20.0, 10.0, "HEAD"));
    let mut me3 = edge("me3", "d", "b");
    me3.labels.push(label("head3", 20.0, 10.0, "HEAD"));
    let merged_root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[
            ("elk.algorithm", "org.eclipse.elk.layered"),
            ("elk.layered.mergeEdges", "true"),
        ]),
        children: vec![
            node("a", 60.0, 30.0),
            node("b", 60.0, 30.0),
            node("c", 60.0, 30.0),
            node("d", 60.0, 30.0),
        ],
        edges: vec![me1, me2, me3],
        ..JsonNode::default()
    };
    let merged_out = layout(&merged_root, false).expect("merged end labels layout");
    assert!(merged_out.graph.width.unwrap_or(0.0) > 0.0);

    // Exercise CenterEdgeLabelPlacementStrategy and EdgeLabelSideSelection variants on a long edge.
    for placement in [
        "MEDIAN_LAYER",
        "TAIL_LAYER",
        "HEAD_LAYER",
        "SPACE_EFFICIENT_LAYER",
        "WIDEST_LAYER",
        "CENTER_LAYER",
    ] {
        for side_sel in [
            "ALWAYS_UP",
            "ALWAYS_DOWN",
            "DIRECTION_UP",
            "DIRECTION_DOWN",
            "SMART_UP",
            "SMART_DOWN",
        ] {
            let mut long_e = edge("long", "n0", "n3");
            long_e
                .labels
                .push(label("long label", 50.0, 14.0, "CENTER"));
            let root = JsonNode {
                id: "root".to_owned(),
                layout_options: opts(&[
                    ("elk.algorithm", "org.eclipse.elk.layered"),
                    (
                        "elk.layered.edgeLabels.centerLabelPlacementStrategy",
                        placement,
                    ),
                    ("elk.layered.edgeLabels.sideSelection", side_sel),
                ]),
                children: vec![
                    node("n0", 60.0, 30.0),
                    node("n1", 90.0, 30.0),
                    node("n2", 40.0, 30.0),
                    node("n3", 60.0, 30.0),
                ],
                edges: vec![
                    edge("e01", "n0", "n1"),
                    edge("e12", "n1", "n2"),
                    edge("e23", "n2", "n3"),
                    long_e,
                ],
                ..JsonNode::default()
            };
            let out = layout(&root, false).expect("center label strategy layout");
            assert!(out.graph.width.unwrap_or(0.0) > 0.0);
        }
    }
}

#[test]
fn layer_constraints_model_order_strategies_and_orthogonal_routing() {
    // Layer constraints: FIRST_SEPARATE, FIRST, LAST, LAST_SEPARATE with incoming edges into
    // FIRST and outgoing edges from LAST (requiring edge reversal and label preservation).
    let mut first_sep = node("fs", 50.0, 30.0);
    first_sep.layout_options = opts(&[("elk.layered.layering.layerConstraint", "FIRST_SEPARATE")]);
    let mut first = node("f", 50.0, 30.0);
    first.layout_options = opts(&[("elk.layered.layering.layerConstraint", "FIRST")]);
    let mid = node("m", 50.0, 30.0);
    let mut last = node("l", 50.0, 30.0);
    last.layout_options = opts(&[("elk.layered.layering.layerConstraint", "LAST")]);
    let mut last_sep = node("ls", 50.0, 30.0);
    last_sep.layout_options = opts(&[("elk.layered.layering.layerConstraint", "LAST_SEPARATE")]);

    let mut e_into_first = edge("e_mf", "m", "f");
    e_into_first
        .labels
        .push(label("rev1", 20.0, 12.0, "CENTER"));
    let mut e_from_last = edge("e_lm", "l", "m");
    e_from_last.labels.push(label("rev2", 20.0, 12.0, "CENTER"));

    let lc_root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[("elk.algorithm", "org.eclipse.elk.layered")]),
        children: vec![first_sep, first, mid, last, last_sep],
        edges: vec![
            edge("e1", "fs", "f"),
            edge("e2", "f", "m"),
            edge("e3", "m", "l"),
            edge("e4", "l", "ls"),
            e_into_first,
            e_from_last,
            edge("e_fl", "l", "f"),
        ],
        ..JsonNode::default()
    };
    let lc_out = layout(&lc_root, false).expect("layer constraints layout");
    let x_of = |id: &str| {
        lc_out
            .graph
            .children
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.x)
            .unwrap()
    };
    assert!(x_of("fs") <= x_of("f"));
    assert!(x_of("f") <= x_of("l"));
    assert!(x_of("l") <= x_of("ls"));

    // Supported strategies across model-order preservation, cycle breaking, layering,
    // node placement, and greedy switch on a cyclic crossing graph.
    let base_children = vec![
        node("n0", 60.0, 30.0),
        node("n1", 60.0, 30.0),
        node("n2", 60.0, 30.0),
        node("n3", 60.0, 30.0),
        node("n4", 60.0, 30.0),
        node("n5", 60.0, 30.0),
    ];
    let base_edges = vec![
        edge("e0", "n0", "n3"),
        edge("e1", "n0", "n4"),
        edge("e2", "n1", "n2"),
        edge("e3", "n1", "n5"),
        edge("e4", "n2", "n4"),
        edge("e5", "n3", "n5"),
        edge("e6", "n4", "n1"),
        edge("e7", "n5", "n0"),
    ];
    for (k, v) in [
        ("elk.layered.considerModelOrder.strategy", "NODES_AND_EDGES"),
        ("elk.layered.considerModelOrder.strategy", "PREFER_EDGES"),
        ("elk.layered.considerModelOrder.strategy", "PREFER_NODES"),
        ("elk.layered.cycleBreaking.strategy", "DEPTH_FIRST"),
        ("elk.layered.nodePlacement.strategy", "BRANDES_KOEPF"),
        ("elk.layered.nodePlacement.strategy", "NETWORK_SIMPLEX"),
        ("elk.layered.crossingMinimization.greedySwitch.type", "OFF"),
    ] {
        let g = JsonNode {
            id: "root".to_owned(),
            layout_options: opts(&[("elk.algorithm", "org.eclipse.elk.layered"), (k, v)]),
            children: base_children.clone(),
            edges: base_edges.clone(),
            ..JsonNode::default()
        };
        let out = layout(&g, false).unwrap_or_else(|e| panic!("failed for {k}={v}: {e}"));
        assert!(out.graph.width.unwrap_or(0.0) > 0.0);
    }

    // Orthogonal routing segment splitting: crossing merged edges between 3 source nodes and
    // 3 target nodes create vertical dependency cycles that trigger `splitter.rs`.
    let split_root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[
            ("elk.algorithm", "org.eclipse.elk.layered"),
            ("elk.layered.mergeEdges", "true"),
            ("elk.layered.considerModelOrder.strategy", "NODES_AND_EDGES"),
            ("elk.layered.crossingMinimization.greedySwitch.type", "OFF"),
        ]),
        children: vec![
            node("s0", 60.0, 50.0),
            node("s1", 60.0, 50.0),
            node("s2", 60.0, 50.0),
            node("t0", 60.0, 50.0),
            node("t1", 60.0, 50.0),
            node("t2", 60.0, 50.0),
        ],
        edges: vec![
            edge("h1", "s0", "t0"),
            edge("h2", "s0", "t2"),
            edge("h3", "s1", "t1"),
            edge("h4", "s1", "t0"),
            edge("h5", "s2", "t2"),
            edge("h6", "s2", "t1"),
            edge("h7", "s0", "t1"),
            edge("h8", "s2", "t0"),
        ],
        ..JsonNode::default()
    };
    let split_out = layout(&split_root, false).expect("orthogonal splitter layout");
    assert!(split_out.graph.edges.iter().all(|e| !e.sections.is_empty()));
}

#[test]
fn compound_hierarchy_handling_and_hierarchical_ports() {
    // Compound graph with INCLUDE_CHILDREN, nested groups, internal nodes, and cross-hierarchy
    // edges (both forward and backward), exercising compound.rs, hierarchical_ports.rs, and
    // p3order/hierarchy.rs across multiple directions.
    for dir in ["RIGHT", "DOWN", "LEFT", "UP"] {
        let mut g1 = JsonNode {
            id: "g1".to_owned(),
            children: vec![node("g1a", 50.0, 30.0), node("g1b", 50.0, 30.0)],
            edges: vec![edge("g1_mid", "g1a", "g1b")],
            ..JsonNode::default()
        };
        g1.labels.push(JsonLabel {
            text: Some("Group 1".to_owned()),
            width: Some(50.0),
            height: Some(14.0),
            ..JsonLabel::default()
        });

        let g2 = JsonNode {
            id: "g2".to_owned(),
            children: vec![node("g2a", 50.0, 30.0), node("g2b", 50.0, 30.0)],
            edges: vec![edge("g2_mid", "g2a", "g2b")],
            ..JsonNode::default()
        };

        let mut c_cross = edge("c_cross", "g1a", "g2b");
        c_cross.labels.push(label("cross", 30.0, 12.0, "CENTER"));

        let root = JsonNode {
            id: "root".to_owned(),
            layout_options: opts(&[
                ("elk.algorithm", "org.eclipse.elk.layered"),
                ("elk.direction", dir),
                ("elk.hierarchyHandling", "INCLUDE_CHILDREN"),
                ("elk.layered.considerModelOrder.strategy", "NODES_AND_EDGES"),
            ]),
            children: vec![
                node("start", 40.0, 25.0),
                g1,
                g2,
                node("finish", 40.0, 25.0),
            ],
            edges: vec![
                edge("c0", "start", "g1a"),
                edge("c1", "g1b", "g2a"),
                edge("c2", "g2b", "finish"),
                c_cross,
                edge("c_back", "g2b", "g1a"),
            ],
            ..JsonNode::default()
        };
        let out = layout(&root, dir == "RIGHT").expect("compound hierarchy layout");
        assert!(out.graph.width.unwrap_or(0.0) > 0.0);
        assert!(out.graph.edges.iter().all(|e| !e.sections.is_empty()));
    }
}
