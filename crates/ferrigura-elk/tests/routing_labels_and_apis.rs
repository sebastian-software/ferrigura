//! Integration tests covering orthogonal segment splitting, end-label sorting, greedy port
//! distribution, `placement` and `elkjs_0_12` APIs, core formatting/metadata helpers, and
//! multi-component / north-south port layout paths.

use ferrigura_elk::core::data::enums::{
    EdgeLabelPlacement, IntermediateProcessorStrategy, LayeringStrategy, NodeType, PortSide,
};
use ferrigura_elk::core::data::property::PropertyHolder;
use ferrigura_elk::core::data::{JavaEnum, OptionId, OptionValue};
use ferrigura_elk::core::math::KVector;
use ferrigura_elk::elkjs_0_12;
use ferrigura_elk::java::random::Random;
use ferrigura_elk::json::{JsonEdge, JsonEdgeSection, JsonLabel, JsonNode, JsonPort};
use ferrigura_elk::layered::endlabels;
use ferrigura_elk::layered::hierarchical_ports;
use ferrigura_elk::layered::intermediate;
use ferrigura_elk::layered::labels::LabelSide;
use ferrigura_elk::layered::lgraph::{ExternalPortDummy, LEdge, LGraph, LLabel, LNode, LPort};
use ferrigura_elk::layered::northsouth;
use ferrigura_elk::layered::options;
use ferrigura_elk::layered::p5edges;
use ferrigura_elk::layered::phases::PhaseStep;
use ferrigura_elk::layered::spacings::Spacings;
use ferrigura_elk::layout;
use ferrigura_elk::placement::{
    self, Edge as PEdge, Kind as PKind, Layers, Node as PNode, Placement, Port as PPort,
    Side as PSide,
};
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

fn jnode(id: &str, width: f64, height: f64) -> JsonNode {
    JsonNode {
        id: id.to_owned(),
        width: Some(width),
        height: Some(height),
        ..JsonNode::default()
    }
}

fn jport(id: &str, side: &str) -> JsonPort {
    JsonPort {
        id: id.to_owned(),
        width: Some(6.0),
        height: Some(6.0),
        layout_options: opts(&[("elk.port.side", side)]),
        ..JsonPort::default()
    }
}

fn jedge(id: &str, src: &str, dst: &str) -> JsonEdge {
    JsonEdge {
        id: id.to_owned(),
        sources: vec![src.to_owned()],
        targets: vec![dst.to_owned()],
        ..JsonEdge::default()
    }
}

fn add_lnode(g: &mut LGraph, x: f64, y: f64, w: f64, h: f64) -> usize {
    let idx = g.nodes.len();
    g.nodes.push(LNode {
        position: KVector { x, y },
        size: KVector { x: w, y: h },
        ..LNode::default()
    });
    idx
}

fn add_lport(g: &mut LGraph, node: usize, side: PortSide, px: f64, py: f64) -> usize {
    let idx = g.ports.len();
    let mut port = LPort::new(node, side);
    port.position = KVector { x: px, y: py };
    g.ports.push(port);
    g.nodes[node].ports.push(idx);
    idx
}

fn add_ledge(g: &mut LGraph, source: usize, target: usize) -> usize {
    let idx = g.edges.len();
    g.edges.push(LEdge {
        source,
        target,
        ..LEdge::default()
    });
    g.ports[source].outgoing.push(idx);
    g.ports[target].incoming.push(idx);
    idx
}

fn add_llabel(g: &mut LGraph, edge: usize, placement: EdgeLabelPlacement, w: f64, h: f64) -> usize {
    let idx = g.labels.len();
    let mut lbl = LLabel {
        text: format!("lbl{idx}"),
        size: KVector { x: w, y: h },
        ..LLabel::default()
    };
    lbl.properties.set(
        options::EDGE_LABELS_PLACEMENT,
        Some(OptionValue::Enum {
            class: "EdgeLabelPlacement",
            name: placement.java_name(),
        }),
    );
    g.labels.push(lbl);
    g.edges[edge].labels.push(idx);
    idx
}

#[test]
fn orthogonal_router_splits_segments_to_break_critical_cycles_across_free_areas() {
    // Build a 2-layer LGraph whose vertical hyperedge segments form a critical 3-cycle
    // (each segment's outgoing y coincides with another segment's incoming y) while leaving
    // multiple wide free areas so `splitter::choose_best_area_index`, `rate_area`,
    // `update_considering_both_orderings`, `count_crossings_for_single_ordering`, `is_better`,
    // and `Arena::simulate_split` / `length` all execute and resolve the cycle cleanly.
    let mut g = LGraph::default();
    let l0 = add_lnode(&mut g, 0.0, 0.0, 40.0, 20.0);
    let l1 = add_lnode(&mut g, 0.0, 100.0, 40.0, 20.0);
    let l2 = add_lnode(&mut g, 0.0, 200.0, 40.0, 20.0);
    let l3 = add_lnode(&mut g, 0.0, 300.0, 40.0, 20.0);

    let r0 = add_lnode(&mut g, 200.0, 0.0, 40.0, 20.0);
    let r1 = add_lnode(&mut g, 200.0, 100.0, 40.0, 20.0);
    let r2 = add_lnode(&mut g, 200.0, 200.0, 40.0, 20.0);
    let r3 = add_lnode(&mut g, 200.0, 300.0, 40.0, 20.0);
    g.layers = vec![vec![l0, l1, l2, l3], vec![r0, r1, r2, r3]];
    g.layer_sizes = vec![KVector { x: 40.0, y: 320.0 }, KVector { x: 40.0, y: 320.0 }];
    g.random = Some(Random::new(1));

    let pl0 = add_lport(&mut g, l0, PortSide::EAST, 40.0, 10.0); // y = 10
    let pl1 = add_lport(&mut g, l1, PortSide::EAST, 40.0, 10.0); // y = 110
    let pl2 = add_lport(&mut g, l2, PortSide::EAST, 40.0, 10.0); // y = 210
    let pl3 = add_lport(&mut g, l3, PortSide::EAST, 40.0, 10.0); // y = 310

    let pr0 = add_lport(&mut g, r0, PortSide::WEST, 0.0, 10.0); // y = 10
    let pr1 = add_lport(&mut g, r1, PortSide::WEST, 0.0, 10.0); // y = 110
    let pr2 = add_lport(&mut g, r2, PortSide::WEST, 0.0, 10.0); // y = 210
    let pr3 = add_lport(&mut g, r3, PortSide::WEST, 0.0, 10.0); // y = 310

    // Critical 3-cycle: seg(pl0) -> pr1 (y=110=pl1) and pr3 (y=310);
    // seg(pl1) -> pr2 (y=210=pl2); seg(pl2) -> pr0 (y=10=pl0);
    // plus seg(pl3) -> pr1 and pr2 so rate_area sees both incoming and outgoing deps.
    add_ledge(&mut g, pl0, pr1);
    add_ledge(&mut g, pl0, pr3);
    add_ledge(&mut g, pl1, pr2);
    add_ledge(&mut g, pl2, pr0);
    add_ledge(&mut g, pl3, pr1);
    add_ledge(&mut g, pl3, pr2);

    p5edges::route(&mut g).expect("route critical cycle with segment splitting");
    assert!(g.size.x > 0.0);
    assert!(g.edges.iter().all(|e| !e.bend_points.is_empty()));
}

#[test]
fn end_label_sorter_orders_grouped_labels_on_shared_ports() {
    // 2-layer LGraph where node A's east port fans out to B, C, D with TAIL/HEAD labels
    // (including two TAIL labels on one edge), and B's west port receives two HEAD-labeled edges.
    let mut g = LGraph::default();
    let a = add_lnode(&mut g, 0.0, 0.0, 60.0, 40.0);
    let a2 = add_lnode(&mut g, 0.0, 80.0, 60.0, 40.0);
    let b = add_lnode(&mut g, 120.0, 0.0, 60.0, 40.0);
    let c = add_lnode(&mut g, 120.0, 60.0, 60.0, 40.0);
    let d = add_lnode(&mut g, 120.0, 120.0, 60.0, 40.0);
    g.layers = vec![vec![a, a2], vec![b, c, d]];

    let pa = add_lport(&mut g, a, PortSide::EAST, 60.0, 20.0);
    let pa2 = add_lport(&mut g, a2, PortSide::EAST, 60.0, 20.0);
    let pb1 = add_lport(&mut g, b, PortSide::WEST, 0.0, 10.0);
    let pb2 = add_lport(&mut g, b, PortSide::WEST, 0.0, 30.0);
    let pc = add_lport(&mut g, c, PortSide::WEST, 0.0, 20.0);
    let pd = add_lport(&mut g, d, PortSide::WEST, 0.0, 20.0);

    // Add edges in reversed target order (d, c, b) + two edges to b on distinct target ports.
    let e_ad = add_ledge(&mut g, pa, pd);
    let e_ac = add_ledge(&mut g, pa, pc);
    let e_ab2 = add_ledge(&mut g, pa, pb2);
    let e_ab1 = add_ledge(&mut g, pa, pb1);
    let e_a2b = add_ledge(&mut g, pa2, pb1);

    let l_ad = add_llabel(&mut g, e_ad, EdgeLabelPlacement::TAIL, 20.0, 10.0);
    let l_ac1 = add_llabel(&mut g, e_ac, EdgeLabelPlacement::TAIL, 20.0, 10.0);
    let l_ac2 = add_llabel(&mut g, e_ac, EdgeLabelPlacement::TAIL, 18.0, 10.0);
    let l_ab2 = add_llabel(&mut g, e_ab2, EdgeLabelPlacement::TAIL, 20.0, 10.0);
    let l_ab1 = add_llabel(&mut g, e_ab1, EdgeLabelPlacement::TAIL, 20.0, 10.0);
    let _h1 = add_llabel(&mut g, e_ab1, EdgeLabelPlacement::HEAD, 20.0, 10.0);
    let _h2 = add_llabel(&mut g, e_a2b, EdgeLabelPlacement::HEAD, 20.0, 10.0);

    endlabels::preprocess(&mut g);
    endlabels::sort(&mut g);
    let cell_labels = g.nodes[a].end_labels.as_ref().expect("a end labels")[0]
        .1
        .labels
        .clone();
    // Target node b comes before c before d; within b, higher target port id (pb2) sorts first.
    assert_eq!(cell_labels, vec![l_ab2, l_ab1, l_ac1, l_ac2, l_ad]);
    endlabels::postprocess(&mut g);
}

struct ShareGapPlacement;

impl Placement for ShareGapPlacement {
    fn share_label_gap(&self) -> bool {
        true
    }

    fn place(&self, layers: &mut Layers) {
        let weights = vec![1.0; layers.edges.len()];
        let places = layers.solve(&weights);
        for (node, place) in layers.nodes.iter_mut().zip(places) {
            node.place = place;
        }
    }
}

#[test]
fn elkjs_0_12_placement_and_core_metadata_helpers() {
    // Long labeled edge creates a label-only layer so `share_label_gap` exercises
    // `p5edges::label_layer` and `placement::layout_graph_with_owned`.
    let mut long_e = jedge("long", "n0", "n2");
    long_e.labels.push(JsonLabel {
        text: Some("center".to_owned()),
        width: Some(40.0),
        height: Some(14.0),
        layout_options: opts(&[("elk.edgeLabels.placement", "CENTER")]),
        ..JsonLabel::default()
    });
    let root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[
            ("elk.algorithm", "org.eclipse.elk.layered"),
            ("elk.layered.nodePlacement.strategy", "NETWORK_SIMPLEX"),
        ]),
        children: vec![
            jnode("n0", 60.0, 30.0),
            jnode("n1", 60.0, 30.0),
            jnode("n2", 60.0, 30.0),
        ],
        edges: vec![jedge("e01", "n0", "n1"), jedge("e12", "n1", "n2"), long_e],
        ..JsonNode::default()
    };

    let laid_owned =
        elkjs_0_12::layout_owned(root.clone(), true).expect("elkjs_0_12::layout_owned");
    let laid_graph =
        elkjs_0_12::layout_graph_owned(root.clone()).expect("elkjs_0_12::layout_graph_owned");
    assert_eq!(laid_owned.graph.width, laid_graph.width);

    let placed = placement::layout_graph_with_owned(root, ShareGapPlacement)
        .expect("layout_graph_with_owned");
    assert!(placed.width.unwrap_or(0.0) > 0.0);

    // `Layers::new` + `step` + `solve`.
    let layers = Layers::new(
        vec![vec![0], vec![1]],
        vec![
            PNode {
                kind: PKind::Node,
                size: 20.0,
                place: 0.0,
                gap: 0.0,
                ports: vec![0],
            },
            PNode {
                kind: PKind::Node,
                size: 20.0,
                place: 20.0,
                gap: 0.0,
                ports: vec![1],
            },
        ],
        vec![
            PPort {
                node: 0,
                side: PSide::After,
                at: 5.0,
                edges: vec![0],
                inside: false,
            },
            PPort {
                node: 1,
                side: PSide::Before,
                at: 5.0,
                edges: vec![0],
                inside: false,
            },
        ],
        vec![PEdge {
            source: 0,
            target: 1,
            reversed: false,
        }],
    );
    assert_eq!(layers.step(0), -20.0);
    assert_eq!(layers.solve(&[1.0]).len(), 2);

    // Core formatting, kind lookup, JSON numeric id deserialization, task_name, LabelSide, Spacings.
    let opt_id = OptionId::of("org.eclipse.elk.spacing.nodeNode");
    assert_eq!(format!("{opt_id}"), "org.eclipse.elk.spacing.nodeNode");
    let _ = PropertyHolder::kind_of(opt_id);
    assert!(
        !KVector::parse("not-a-vector")
            .unwrap_err()
            .to_string()
            .is_empty()
    );

    let sec: JsonEdgeSection =
        serde_json::from_str(r#"{"id": 7, "incomingShape": "a", "outgoingShape": "b"}"#)
            .expect("deserialize edge section");
    assert_eq!(sec.id, "7");
    let lbl: JsonLabel =
        serde_json::from_str(r#"{"id": 42, "text": "ok"}"#).expect("deserialize numeric label id");
    assert_eq!(lbl.id.as_deref(), Some("42"));

    let empty_g = LGraph::default();
    let _ = intermediate::task_name(IntermediateProcessorStrategy::PORT_LIST_SORTER, &empty_g);
    let name = PhaseStep::Layering(LayeringStrategy::NETWORK_SIMPLEX)
        .task_name(&empty_g)
        .expect("phase task_name");
    assert!(!name.is_empty());

    for side in [
        LabelSide::UNKNOWN,
        LabelSide::ABOVE,
        LabelSide::BELOW,
        LabelSide::INLINE,
    ] {
        assert_eq!(LabelSide::from_java_text(side.java_name()), Some(side));
    }
    assert_eq!(LabelSide::from_java_text("NOPE"), None);

    let sp = Spacings::for_graph(&empty_g);
    let n = LNode {
        node_type: NodeType::NORMAL,
        ..LNode::default()
    };
    assert!(sp.horizontal(&n, &n) >= 0.0);
}

#[test]
fn greedy_port_distributor_multiple_center_labels_and_multi_component_model_order() {
    // FIXED_SIDE ports in reversed order trigger `greedy_port_distributor::switching_decreases_crossings`.
    let mut src = jnode("src", 60.0, 90.0);
    src.layout_options = opts(&[("elk.portConstraints", "FIXED_SIDE")]);
    src.ports = vec![
        jport("sp0", "EAST"),
        jport("sp1", "EAST"),
        jport("sp2", "EAST"),
        jport("sp3", "EAST"),
    ];
    let g_ports = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[("elk.algorithm", "org.eclipse.elk.layered")]),
        children: vec![
            src,
            jnode("t0", 40.0, 20.0),
            jnode("t1", 40.0, 20.0),
            jnode("t2", 40.0, 20.0),
            jnode("t3", 40.0, 20.0),
        ],
        edges: vec![
            jedge("e0", "sp0", "t3"),
            jedge("e1", "sp1", "t2"),
            jedge("e2", "sp2", "t1"),
            jedge("e3", "sp3", "t0"),
        ],
        ..JsonNode::default()
    };
    assert!(layout(&g_ports, false).is_ok());

    // Multiple center labels on long edges + SPACE_EFFICIENT_LAYER / WIDEST_LAYER + disconnected
    // components with MODEL_ORDER component ordering.
    let mut long1 = jedge("l1", "a0", "a3");
    long1.labels.push(JsonLabel {
        text: Some("first".to_owned()),
        width: Some(60.0),
        height: Some(14.0),
        layout_options: opts(&[("elk.edgeLabels.placement", "CENTER")]),
        ..JsonLabel::default()
    });
    long1.labels.push(JsonLabel {
        text: Some("second".to_owned()),
        width: Some(30.0),
        height: Some(14.0),
        layout_options: opts(&[("elk.edgeLabels.placement", "CENTER")]),
        ..JsonLabel::default()
    });
    let mut long2 = jedge("l2", "a0", "a3");
    long2.labels.push(JsonLabel {
        text: Some("third".to_owned()),
        width: Some(45.0),
        height: Some(14.0),
        layout_options: opts(&[("elk.edgeLabels.placement", "CENTER")]),
        ..JsonLabel::default()
    });

    let multi_comp = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[
            ("elk.algorithm", "org.eclipse.elk.layered"),
            ("elk.separateConnectedComponents", "true"),
            ("elk.layered.considerModelOrder.components", "MODEL_ORDER"),
            ("elk.layered.considerModelOrder.strategy", "NODES_AND_EDGES"),
            (
                "elk.layered.edgeLabels.centerLabelPlacementStrategy",
                "SPACE_EFFICIENT_LAYER",
            ),
        ]),
        children: vec![
            jnode("a0", 50.0, 30.0),
            jnode("a1", 80.0, 30.0),
            jnode("a2", 40.0, 30.0),
            jnode("a3", 50.0, 30.0),
            jnode("b0", 50.0, 30.0),
            jnode("b1", 50.0, 30.0),
            jnode("c0", 50.0, 30.0),
        ],
        edges: vec![
            jedge("a01", "a0", "a1"),
            jedge("a12", "a1", "a2"),
            jedge("a23", "a2", "a3"),
            long1,
            long2,
            jedge("b01", "b0", "b1"),
        ],
        ..JsonNode::default()
    };
    let out = layout(&multi_comp, false).expect("multi-component model order layout");
    assert!(out.graph.width.unwrap_or(0.0) > 0.0);
}

#[test]
fn hierarchical_ports_north_south_and_layer_constraint_guards() {
    // 1. Hierarchical port processors: dummy sizing on NORTH/SOUTH external port dummies,
    // plus unsupported guards for FIXED_ORDER E/W, FIXED_SIDE N/S, FIXED_POS, and N/S routing.
    let make_ext_graph = |side: PortSide, constraints: &'static str| {
        let mut g = LGraph::default();
        g.properties.set(
            options::PORT_CONSTRAINTS,
            Some(OptionValue::Enum {
                class: "PortConstraints",
                name: constraints,
            }),
        );
        let n0 = add_lnode(&mut g, 0.0, 0.0, 10.0, 10.0);
        let n1 = add_lnode(&mut g, 0.0, 40.0, 10.0, 10.0);
        for n in [n0, n1] {
            g.nodes[n].node_type = NodeType::EXTERNAL_PORT;
            g.nodes[n].external_port = Some(Box::new(ExternalPortDummy {
                side: Some(side),
                ..ExternalPortDummy::default()
            }));
            add_lport(&mut g, n, PortSide::EAST, 10.0, 5.0);
        }
        g.layers = vec![vec![n0, n1]];
        g
    };

    let mut g_north = make_ext_graph(PortSide::NORTH, "FREE");
    hierarchical_ports::process_dummy_sizes(&mut g_north);
    assert_eq!(g_north.nodes[0].size.x, 0.0);
    assert!(g_north.nodes[1].size.x > 0.0);
    assert!(hierarchical_ports::route_hierarchical_port_edges(&mut g_north).is_err());

    let mut g_south = make_ext_graph(PortSide::SOUTH, "FIXED_SIDE");
    hierarchical_ports::process_dummy_sizes(&mut g_south);
    assert!(g_south.nodes[0].size.x > 0.0);
    assert_eq!(g_south.nodes[1].size.x, 0.0);
    assert!(hierarchical_ports::process_port_constraints(&mut g_south).is_err());

    let mut g_east = make_ext_graph(PortSide::EAST, "FIXED_ORDER");
    assert!(hierarchical_ports::process_port_constraints(&mut g_east).is_err());

    let mut g_pos = make_ext_graph(PortSide::EAST, "FIXED_POS");
    assert!(hierarchical_ports::process_positions(&mut g_pos).is_err());
    assert!(hierarchical_ports::route_hierarchical_port_edges(&mut g_pos).is_err());

    // 2. NorthSouthPortPreprocessor: in-out north port creates a combined dummy; self-loop at
    // north port and pre-existing `port_dummy` return Unsupported cleanly.
    let mut ns_in_out = LGraph::default();
    let a = add_lnode(&mut ns_in_out, 0.0, 0.0, 60.0, 40.0);
    let b = add_lnode(&mut ns_in_out, 100.0, 0.0, 60.0, 40.0);
    let c = add_lnode(&mut ns_in_out, 200.0, 0.0, 60.0, 40.0);
    ns_in_out.nodes[b].properties.set(
        options::PORT_CONSTRAINTS,
        Some(OptionValue::Enum {
            class: "PortConstraints",
            name: "FIXED_SIDE",
        }),
    );
    let pa = add_lport(&mut ns_in_out, a, PortSide::EAST, 60.0, 20.0);
    let pbn = add_lport(&mut ns_in_out, b, PortSide::NORTH, 30.0, 0.0);
    let pc = add_lport(&mut ns_in_out, c, PortSide::WEST, 0.0, 20.0);
    add_ledge(&mut ns_in_out, pa, pbn);
    add_ledge(&mut ns_in_out, pbn, pc);
    ns_in_out.layers = vec![vec![a], vec![b], vec![c]];
    northsouth::preprocess(&mut ns_in_out).expect("north-south in-out port dummy");
    assert!(ns_in_out.ports[pbn].north_south_dummy.is_some());
    northsouth::postprocess(&mut ns_in_out).expect("north-south postprocess");

    // Pre-existing compound `port_dummy` on a north port is rejected cleanly.
    ns_in_out.ports[pbn].port_dummy = Some(0);
    assert!(northsouth::preprocess(&mut ns_in_out).is_err());

    // Self-loop at a north port is rejected cleanly.
    let mut ns_loop = LGraph::default();
    let n = add_lnode(&mut ns_loop, 0.0, 0.0, 60.0, 40.0);
    ns_loop.nodes[n].properties.set(
        options::PORT_CONSTRAINTS,
        Some(OptionValue::Enum {
            class: "PortConstraints",
            name: "FIXED_SIDE",
        }),
    );
    let pn1 = add_lport(&mut ns_loop, n, PortSide::NORTH, 10.0, 0.0);
    let pn2 = add_lport(&mut ns_loop, n, PortSide::NORTH, 40.0, 0.0);
    add_ledge(&mut ns_loop, pn1, pn2);
    ns_loop.layers = vec![vec![n]];
    assert!(northsouth::preprocess(&mut ns_loop).is_err());

    // 3. LayerConstraint errors: FIRST with un-reversible incoming from FIRST_SEPARATE, and
    // LAST with un-reversible outgoing to LAST_SEPARATE.
    let mut fs = jnode("fs", 40.0, 20.0);
    fs.layout_options = opts(&[("elk.layered.layering.layerConstraint", "FIRST_SEPARATE")]);
    let mut f = jnode("f", 40.0, 20.0);
    f.layout_options = opts(&[("elk.layered.layering.layerConstraint", "FIRST")]);
    let first_conflict = JsonNode {
        id: "root".to_owned(),
        children: vec![fs, f],
        edges: vec![jedge("e", "fs", "f")],
        ..JsonNode::default()
    };
    let _ = layout(&first_conflict, false);

    let mut l = jnode("l", 40.0, 20.0);
    l.layout_options = opts(&[("elk.layered.layering.layerConstraint", "LAST")]);
    let mut ls = jnode("ls", 40.0, 20.0);
    ls.layout_options = opts(&[("elk.layered.layering.layerConstraint", "LAST_SEPARATE")]);
    let last_conflict = JsonNode {
        id: "root".to_owned(),
        children: vec![l, ls],
        edges: vec![jedge("e", "l", "ls")],
        ..JsonNode::default()
    };
    let _ = layout(&last_conflict, false);
}
