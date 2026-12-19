//! Standalone public integration tests for `ferrigura-tala` covering public API contracts,
//! error formatting, compact cycle layouts, cluster label placement, shaped self-loops,
//! `route_edges`, nested container hierarchies, sequences, detached trees, and component packing.

use ferrigura_tala::limits::Cancellation;
use ferrigura_tala::route_output::Anchor;
use ferrigura_tala::{
    Edge, Error, Graph, Node, NodeGeometry, Options, PlanError, PositionedLayout, PositionedRoute,
    PositionedRouteLabel, default_options, layout, layout_compact_cycle, layout_with_options,
    layout_with_presentation, route_edges,
};
use serde_json::json;

fn node(id: &str, shape: &str, width: f64, height: f64) -> Node {
    Node {
        id: id.to_owned(),
        parent_id: None,
        direction: None,
        is_group: false,
        shape: shape.to_owned(),
        width,
        height,
        label: id.to_owned(),
        label_width: width * 0.6,
        label_height: 16.0,
    }
}

fn child_node(id: &str, parent: &str, shape: &str, width: f64, height: f64) -> Node {
    Node {
        parent_id: Some(parent.to_owned()),
        ..node(id, shape, width, height)
    }
}

fn group_node(id: &str, parent: Option<&str>, direction: Option<&str>) -> Node {
    Node {
        id: id.to_owned(),
        parent_id: parent.map(str::to_owned),
        direction: direction.map(str::to_owned),
        is_group: true,
        shape: "squareRect".to_owned(),
        width: 120.0,
        height: 80.0,
        label: id.to_owned(),
        label_width: 48.0,
        label_height: 16.0,
    }
}

fn edge(id: &str, source: &str, target: &str) -> Edge {
    Edge {
        id: id.to_owned(),
        source: source.to_owned(),
        target: target.to_owned(),
        source_arrow: false,
        target_arrow: true,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn labeled_edge(id: &str, source: &str, target: &str, label: &str, lw: f64, lh: f64) -> Edge {
    Edge {
        label: label.to_owned(),
        label_width: lw,
        label_height: lh,
        ..edge(id, source, target)
    }
}

fn assert_complete_layout(graph: &Graph, out: &ferrigura_tala::Layout) {
    assert_eq!(out.nodes.len(), graph.nodes.len());
    assert_eq!(out.edges.len(), graph.edges.len());
    for n in &out.nodes {
        assert!(n.x.is_finite() && n.y.is_finite());
        assert!(n.width > 0.0 && n.height > 0.0);
    }
    for e in &out.edges {
        assert!(e.points.len() >= 2, "edge {} has fewer than 2 points", e.id);
        for p in &e.points {
            assert!(p.x.is_finite() && p.y.is_finite());
        }
    }
}

#[test]
fn public_api_errors_options_cancellation_and_compact_cycle() {
    // Error::Display formatting for all public variants.
    let variants = [
        Error::UnsupportedGraph,
        Error::InvalidGraph,
        Error::InvalidOptions(PlanError::EmptySeeds),
        Error::WorkLimit,
        Error::Cancelled,
        Error::InternalInvariant("layout"),
    ];
    for err in variants {
        assert!(!err.to_string().is_empty());
    }

    // Default options sanity.
    let defaults = default_options();
    assert_eq!(defaults.seeds, Some(vec![1, 2, 3]));
    assert!(defaults.max_concurrency >= 1);

    // Valid 4-node unlabeled squareRect cycle through layout_compact_cycle.
    let mut cycle4 = Graph {
        direction: Some("LR".to_owned()),
        nodes: vec![
            node("A", "squareRect", 80.0, 40.0),
            node("B", "squareRect", 80.0, 40.0),
            node("C", "squareRect", 80.0, 40.0),
            node("D", "squareRect", 80.0, 40.0),
        ],
        edges: vec![
            edge("e1", "A", "B"),
            edge("e2", "B", "C"),
            edge("e3", "C", "D"),
            edge("e4", "D", "A"),
        ],
    };
    let compact = layout_compact_cycle(&mut cycle4).expect("compact 4-cycle");
    assert_eq!(compact.nodes.len(), 4);
    assert_eq!(compact.edges.len(), 4);
    // Original input node dimensions must be restored after compact cycle scaling.
    for n in &cycle4.nodes {
        assert_eq!(n.width, 80.0);
        assert_eq!(n.height, 40.0);
    }

    // Rejection branches in layout_compact_cycle.
    let mut too_small = Graph {
        direction: None,
        nodes: vec![
            node("A", "squareRect", 60.0, 40.0),
            node("B", "squareRect", 60.0, 40.0),
        ],
        edges: vec![edge("e1", "A", "B")],
    };
    assert_eq!(
        layout_compact_cycle(&mut too_small).unwrap_err(),
        Error::UnsupportedGraph
    );

    let mut non_rect = Graph {
        direction: None,
        nodes: vec![
            node("A", "diamond", 60.0, 40.0),
            node("B", "squareRect", 60.0, 40.0),
            node("C", "squareRect", 60.0, 40.0),
            node("D", "squareRect", 60.0, 40.0),
        ],
        edges: vec![
            edge("e1", "A", "B"),
            edge("e2", "B", "C"),
            edge("e3", "C", "D"),
            edge("e4", "D", "A"),
        ],
    };
    assert_eq!(
        layout_compact_cycle(&mut non_rect).unwrap_err(),
        Error::UnsupportedGraph
    );

    let mut labeled_cycle = Graph {
        direction: None,
        nodes: vec![
            node("A", "squareRect", 60.0, 40.0),
            node("B", "squareRect", 60.0, 40.0),
            node("C", "squareRect", 60.0, 40.0),
            node("D", "squareRect", 60.0, 40.0),
        ],
        edges: vec![
            labeled_edge("e1", "A", "B", "step", 30.0, 14.0),
            edge("e2", "B", "C"),
            edge("e3", "C", "D"),
            edge("e4", "D", "A"),
        ],
    };
    assert_eq!(
        layout_compact_cycle(&mut labeled_cycle).unwrap_err(),
        Error::UnsupportedGraph
    );

    // layout_with_options: cancellation, graph_seeds (ints & decimal strings), invalid options.
    assert_eq!(
        layout_with_options(&cycle4, None, &defaults, || true).unwrap_err(),
        Error::Cancelled
    );
    let graph_seeds = json!([1, "2"]);
    let custom_opts = Options {
        seeds: Some(vec![7]),
        max_concurrency: 1,
    };
    let out = layout_with_options(&cycle4, Some(&graph_seeds), &custom_opts, || false)
        .expect("layout_with_options");
    assert_complete_layout(&cycle4, &out);

    let bad_opts = Options {
        seeds: Some(Vec::new()),
        max_concurrency: 1,
    };
    assert!(matches!(
        layout_with_options(&cycle4, None, &bad_opts, || false),
        Err(Error::InvalidOptions(_))
    ));

    let pres = layout_with_presentation(&cycle4).expect("layout_with_presentation");
    assert_eq!(pres.nodes.len(), 4);
}

#[test]
fn cluster_labeled_edges_all_directions_and_shared_paths() {
    // 5 identical-neighbor nodes between Hub and Sink form a routing cluster.
    // Labeled edges to/from Hub and Sink exercise cluster_search, cluster_path_shared,
    // cluster_preference (Top/Middle/Bottom across odd cluster), cluster_label_bounds,
    // and cluster_boundary across all four reading directions.
    for dir in ["TB", "LR", "RL", "BT"] {
        let graph = Graph {
            direction: Some(dir.to_owned()),
            nodes: vec![
                node("Hub", "squareRect", 90.0, 44.0),
                node("C0", "squareRect", 80.0, 40.0),
                node("C1", "diamond", 84.0, 48.0),
                node("C2", "hexagon", 90.0, 44.0),
                node("C3", "stadium", 88.0, 40.0),
                node("C4", "circle", 56.0, 56.0),
                node("Sink", "squareRect", 90.0, 44.0),
            ],
            edges: vec![
                labeled_edge("h0", "Hub", "C0", "req 0", 38.0, 16.0),
                labeled_edge("h1", "Hub", "C1", "req 1", 38.0, 16.0),
                labeled_edge("h2", "Hub", "C2", "req 2", 38.0, 16.0),
                labeled_edge("h3", "Hub", "C3", "req 3", 38.0, 16.0),
                labeled_edge("h4", "Hub", "C4", "req 4", 38.0, 16.0),
                labeled_edge("s0", "C0", "Sink", "ack 0", 38.0, 16.0),
                labeled_edge("s1", "C1", "Sink", "ack 1", 38.0, 16.0),
                labeled_edge("s2", "C2", "Sink", "ack 2", 38.0, 16.0),
                labeled_edge("s3", "C3", "Sink", "ack 3", 38.0, 16.0),
                labeled_edge("s4", "C4", "Sink", "ack 4", 38.0, 16.0),
            ],
        };
        let opts = Options {
            seeds: Some(vec![1]),
            max_concurrency: 1,
        };
        let out = layout_with_options(&graph, None, &opts, || false).expect("cluster layout");
        assert_complete_layout(&graph, &out);
        for e in &out.edges {
            assert!(e.label.is_some(), "expected label for edge {}", e.id);
        }
    }
}

#[test]
fn shaped_self_loops_and_route_edges_rerouting() {
    // Non-square shapes with multiple self-loops covering all four arrowhead combinations
    // exercise `routing::shaped_loops::corner_shape_loop` and `closest_ports`.
    let shapes = ["diamond", "circle", "stadium", "hexagon", "cylinder"];
    for shape in shapes {
        let mut e0 = labeled_edge("l0", "N", "N", "none", 32.0, 14.0);
        e0.source_arrow = false;
        e0.target_arrow = false;
        let mut e1 = labeled_edge("l1", "N", "N", "fwd", 28.0, 14.0);
        e1.source_arrow = false;
        e1.target_arrow = true;
        let mut e2 = labeled_edge("l2", "N", "N", "rev", 28.0, 14.0);
        e2.source_arrow = true;
        e2.target_arrow = false;
        let mut e3 = labeled_edge("l3", "N", "N", "both", 32.0, 14.0);
        e3.source_arrow = true;
        e3.target_arrow = true;

        let graph = Graph {
            direction: Some("TB".to_owned()),
            nodes: vec![
                node("N", shape, 100.0, 60.0),
                node("Peer", "squareRect", 90.0, 44.0),
            ],
            edges: vec![e0, e1, e2, e3, edge("np", "N", "Peer")],
        };
        let opts = Options {
            seeds: Some(vec![1]),
            max_concurrency: 1,
        };
        let out = layout_with_options(&graph, None, &opts, || false).expect("shaped loop layout");
        assert_complete_layout(&graph, &out);

        // Reroute a subset of edges via `route_edges` on the positioned geometry.
        let mut positioned = PositionedLayout {
            nodes: out.nodes.clone(),
            edges: out
                .edges
                .iter()
                .map(|e| PositionedRoute {
                    id: e.id.clone(),
                    points: e.points.clone(),
                    label: None,
                    is_curve: false,
                })
                .collect(),
        };
        route_edges(
            &graph,
            &mut positioned,
            &[&graph.edges[0], &graph.edges[4]],
            Cancellation::None,
        )
        .expect("route_edges on shaped loops");
        assert!(positioned.edges[0].points.len() >= 2);
        assert!(positioned.edges[4].points.len() >= 2);
    }

    // Error paths in `route_edges`: empty selection succeeds; foreign edge fails; cancelled fails.
    let graph = Graph {
        direction: Some("LR".to_owned()),
        nodes: vec![
            node("A", "squareRect", 80.0, 40.0),
            node("B", "squareRect", 80.0, 40.0),
        ],
        edges: vec![edge("e1", "A", "B")],
    };
    let out = layout(&graph).expect("base layout");
    let mut positioned = PositionedLayout {
        nodes: out.nodes,
        edges: out
            .edges
            .into_iter()
            .map(|e| PositionedRoute {
                id: e.id,
                points: e.points,
                label: None,
                is_curve: false,
            })
            .collect(),
    };
    route_edges(&graph, &mut positioned, &[], Cancellation::None).expect("empty route_edges");

    let foreign = edge("e1", "A", "B");
    assert!(route_edges(&graph, &mut positioned, &[&foreign], Cancellation::None).is_err());

    let cancel = || Some(ferrigura_tala::limits::CancelReason::Cancelled);
    assert_eq!(
        route_edges(
            &graph,
            &mut positioned,
            &[&graph.edges[0]],
            Cancellation::Poll(&cancel),
        )
        .unwrap_err(),
        Error::Cancelled
    );

    // Missing node geometry fails cleanly.
    let mut incomplete = PositionedLayout {
        nodes: vec![NodeGeometry {
            id: "A".to_owned(),
            x: 0.0,
            y: 0.0,
            width: 80.0,
            height: 40.0,
        }],
        edges: positioned.edges,
    };
    assert!(
        route_edges(
            &graph,
            &mut incomplete,
            &[&graph.edges[0]],
            Cancellation::None
        )
        .is_err()
    );
}

#[test]
fn containers_sequences_trees_and_disconnected_packing() {
    // Combines:
    // - Nested containers (Outer -> Inner) with cross-container edges and sibling container
    // - Disconnected linear sequence (S1 -> S2 -> S3 -> S4) triggering sequence packing
    // - Disconnected wide-caption detached tree (Root -> T1..T4) triggering tree_caption_tile
    let graph = Graph {
        direction: Some("TB".to_owned()),
        nodes: vec![
            // Nested container hierarchy
            group_node("Outer", None, Some("LR")),
            group_node("Inner", Some("Outer"), Some("TB")),
            child_node("I1", "Inner", "squareRect", 84.0, 40.0),
            child_node("I2", "Inner", "diamond", 80.0, 50.0),
            child_node("O1", "Outer", "squareRect", 84.0, 40.0),
            // Sibling container
            group_node("Side", None, Some("TB")),
            child_node("K1", "Side", "stadium", 90.0, 40.0),
            child_node("K2", "Side", "cylinder", 80.0, 50.0),
            // Disconnected linear sequence
            node("S1", "squareRect", 72.0, 38.0),
            node("S2", "squareRect", 72.0, 38.0),
            node("S3", "squareRect", 72.0, 38.0),
            node("S4", "squareRect", 72.0, 38.0),
            // Disconnected tree with wide edge captions
            node("Root", "squareRect", 88.0, 42.0),
            node("T1", "squareRect", 70.0, 36.0),
            node("T2", "squareRect", 70.0, 36.0),
            node("T3", "squareRect", 70.0, 36.0),
            node("T4", "squareRect", 70.0, 36.0),
        ],
        edges: vec![
            labeled_edge("e_i", "I1", "I2", "inner", 36.0, 14.0),
            labeled_edge("e_o", "I2", "O1", "out", 28.0, 14.0),
            labeled_edge("e_cross", "O1", "K1", "handoff", 52.0, 16.0),
            edge("e_k", "K1", "K2"),
            edge("s12", "S1", "S2"),
            edge("s23", "S2", "S3"),
            edge("s34", "S3", "S4"),
            labeled_edge("t1", "Root", "T1", "very wide left caption", 140.0, 18.0),
            labeled_edge("t2", "Root", "T2", "wide middle-left caption", 145.0, 18.0),
            labeled_edge("t3", "Root", "T3", "wide middle-right caption", 145.0, 18.0),
            labeled_edge("t4", "Root", "T4", "very wide right caption", 140.0, 18.0),
        ],
    };
    let opts = Options {
        seeds: Some(vec![1]),
        max_concurrency: 1,
    };
    let out = layout_with_options(&graph, None, &opts, || false).expect("complex hierarchy layout");
    assert_complete_layout(&graph, &out);
}

#[test]
fn uniform_clusters_container_clusters_and_cross_container_edges() {
    // 1. Uniform squareRect diamond fan (Hub -> M0..M4 -> Sink, plus Hub -> Sink so it is not
    // detached as a tree) with labeled edges forms a true 5-node cluster and exercises
    // cluster_search, cluster_path_shared, cluster_preference (Top/Middle/Bottom),
    // cluster_label_bounds, and cluster_boundary across all four reading directions.
    for dir in ["TB", "LR", "RL", "BT"] {
        let graph = Graph {
            direction: Some(dir.to_owned()),
            nodes: vec![
                node("Hub", "squareRect", 90.0, 44.0),
                node("M0", "squareRect", 80.0, 40.0),
                node("M1", "squareRect", 80.0, 40.0),
                node("M2", "squareRect", 80.0, 40.0),
                node("M3", "squareRect", 80.0, 40.0),
                node("M4", "squareRect", 80.0, 40.0),
                node("Sink", "squareRect", 90.0, 44.0),
            ],
            edges: vec![
                labeled_edge("e0", "Hub", "M0", "alpha", 40.0, 16.0),
                labeled_edge("e1", "Hub", "M1", "beta", 36.0, 16.0),
                labeled_edge("e2", "Hub", "M2", "gamma", 44.0, 16.0),
                labeled_edge("e3", "Hub", "M3", "delta", 40.0, 16.0),
                labeled_edge("e4", "Hub", "M4", "epsilon", 52.0, 16.0),
                labeled_edge("s0", "M0", "Sink", "out 0", 38.0, 16.0),
                labeled_edge("s1", "M1", "Sink", "out 1", 38.0, 16.0),
                labeled_edge("s2", "M2", "Sink", "out 2", 38.0, 16.0),
                labeled_edge("s3", "M3", "Sink", "out 3", 38.0, 16.0),
                labeled_edge("s4", "M4", "Sink", "out 4", 38.0, 16.0),
                edge("direct", "Hub", "Sink"),
            ],
        };
        let opts = Options {
            seeds: Some(vec![1]),
            max_concurrency: 1,
        };
        let out = layout_with_options(&graph, None, &opts, || false).expect("uniform cluster");
        assert_complete_layout(&graph, &out);
    }

    // 2. Sibling container cluster + container-to-container edges + container self-loop +
    // empty container + sequence inside a container.
    let container_graph = Graph {
        direction: Some("TB".to_owned()),
        nodes: vec![
            node("Entry", "squareRect", 88.0, 42.0),
            group_node("G1", None, Some("TB")),
            child_node("G1A", "G1", "squareRect", 72.0, 36.0),
            child_node("G1B", "G1", "squareRect", 72.0, 36.0),
            child_node("G1C", "G1", "squareRect", 72.0, 36.0),
            group_node("G2", None, Some("TB")),
            child_node("G2A", "G2", "squareRect", 72.0, 36.0),
            group_node("G3", None, Some("TB")),
            child_node("G3A", "G3", "squareRect", 72.0, 36.0),
            group_node("Empty", None, None),
        ],
        edges: vec![
            labeled_edge("eg1", "Entry", "G1", "to G1", 36.0, 14.0),
            labeled_edge("eg2", "Entry", "G2", "to G2", 36.0, 14.0),
            labeled_edge("eg3", "Entry", "G3", "to G3", 36.0, 14.0),
            edge("seq1", "G1A", "G1B"),
            edge("seq2", "G1B", "G1C"),
            labeled_edge("g12", "G1", "G2", "sync", 34.0, 14.0),
            labeled_edge("g2loop", "G2", "G2", "retry", 36.0, 14.0),
            edge("g3e", "G3A", "Empty"),
        ],
    };
    let opts = Options {
        seeds: Some(vec![1]),
        max_concurrency: 1,
    };
    let out = layout_with_options(&container_graph, None, &opts, || false)
        .expect("container cluster layout");
    assert_complete_layout(&container_graph, &out);
}

#[test]
fn dense_mixed_size_mesh_validation_and_saved_caption_rerouting() {
    // 1. Dense 12-node cyclic mesh with mixed sizes, parallel edges, bidirectional edges,
    // and multiple seeds exercises spatial_index, neighbors, refinement swaps, and pooling.
    let mut bi = labeled_edge("bi", "N2", "N5", "duplex", 48.0, 16.0);
    bi.source_arrow = true;
    bi.target_arrow = true;
    let mesh = Graph {
        direction: Some("LR".to_owned()),
        nodes: vec![
            node("N0", "squareRect", 200.0, 90.0),
            node("N1", "squareRect", 40.0, 32.0),
            node("N2", "diamond", 96.0, 64.0),
            node("N3", "stadium", 120.0, 44.0),
            node("N4", "squareRect", 180.0, 70.0),
            node("N5", "hexagon", 104.0, 52.0),
            node("N6", "cylinder", 84.0, 60.0),
            node("N7", "circle", 52.0, 52.0),
            node("N8", "squareRect", 90.0, 40.0),
            node("N9", "squareRect", 90.0, 40.0),
            node("N10", "squareRect", 90.0, 40.0),
            node("N11", "squareRect", 90.0, 40.0),
        ],
        edges: vec![
            labeled_edge("e01", "N0", "N1", "first", 36.0, 14.0),
            labeled_edge("e01b", "N0", "N1", "parallel", 52.0, 14.0),
            edge("e02", "N0", "N2"),
            edge("e13", "N1", "N3"),
            labeled_edge("e24", "N2", "N4", "branch", 46.0, 14.0),
            bi,
            edge("e36", "N3", "N6"),
            edge("e47", "N4", "N7"),
            edge("e58", "N5", "N8"),
            edge("e69", "N6", "N9"),
            edge("e710", "N7", "N10"),
            edge("e811", "N8", "N11"),
            edge("e90", "N9", "N0"),
            edge("e102", "N10", "N2"),
            edge("e114", "N11", "N4"),
        ],
    };
    let opts = Options {
        seeds: Some(vec![1, 2]),
        max_concurrency: 2,
    };
    let out = layout_with_options(&mesh, None, &opts, || false).expect("dense mesh layout");
    assert_complete_layout(&mesh, &out);

    // Reroute one edge while another edge keeps a saved PositionedRouteLabel obstacle.
    let mut positioned = PositionedLayout {
        nodes: out.nodes,
        edges: out
            .edges
            .into_iter()
            .enumerate()
            .map(|(i, e)| PositionedRoute {
                id: e.id,
                points: e.points,
                label: (i == 0).then_some(PositionedRouteLabel {
                    anchor: Anchor::UnlockedMiddle,
                    percentage: Some(0.5),
                }),
                is_curve: false,
            })
            .collect(),
    };
    route_edges(
        &mesh,
        &mut positioned,
        &[&mesh.edges[1]],
        Cancellation::None,
    )
    .expect("reroute with saved label obstacle");

    // 2. Invalid graph inputs reject cleanly.
    let dup_node = Graph {
        direction: None,
        nodes: vec![
            node("A", "squareRect", 60.0, 40.0),
            node("A", "squareRect", 60.0, 40.0),
        ],
        edges: vec![],
    };
    assert!(layout(&dup_node).is_err());

    let bad_dim = Graph {
        direction: None,
        nodes: vec![node("A", "squareRect", -5.0, 40.0)],
        edges: vec![],
    };
    assert!(layout(&bad_dim).is_err());

    let bad_edge = Graph {
        direction: None,
        nodes: vec![node("A", "squareRect", 60.0, 40.0)],
        edges: vec![edge("e1", "A", "Missing")],
    };
    assert!(layout(&bad_edge).is_err());

    let parent_cycle = Graph {
        direction: None,
        nodes: vec![
            group_node("P1", Some("P2"), None),
            group_node("P2", Some("P1"), None),
        ],
        edges: vec![],
    };
    assert!(layout(&parent_cycle).is_err());
}
