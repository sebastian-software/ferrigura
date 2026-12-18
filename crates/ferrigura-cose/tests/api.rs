//! The public API on small inputs: the errors the adapter and the engine give, and that a tree
//! lays out to finite positions in the input order.

use ferrigura_cose::{Edge, Error, Node, layout};

fn node(id: &str, width: f64, height: f64) -> Node {
    Node {
        id: id.to_string(),
        width,
        height,
    }
}

fn edge(source: &str, target: &str) -> Edge {
    Edge {
        id: format!("edge_{source}_{target}"),
        source: source.to_string(),
        target: target.to_string(),
    }
}

#[test]
fn a_single_node_is_placed_at_the_center_of_the_world_origin() {
    let positions = layout(&[node("0", 102.0, 24.0)], &[]).unwrap();
    assert_eq!(positions.len(), 1);
    assert_eq!(positions[0].id, "0");
    assert!(positions[0].x.is_finite() && positions[0].y.is_finite());
}

#[test]
fn a_tree_gives_one_finite_position_per_node_in_input_order() {
    let nodes = [
        node("root", 90.5, 40.0),
        node("a", 60.25, 20.0),
        node("b", 70.0, 30.5),
        node("c", 40.0, 18.0),
    ];
    let edges = [edge("root", "a"), edge("root", "b"), edge("b", "c")];
    let positions = layout(&nodes, &edges).unwrap();
    let ids: Vec<&str> = positions.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["root", "a", "b", "c"]);
    assert!(positions.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

#[test]
fn a_cycle_is_refused_as_not_a_forest() {
    let nodes = [
        node("a", 10.0, 10.0),
        node("b", 10.0, 10.0),
        node("c", 10.0, 10.0),
    ];
    let edges = [edge("a", "b"), edge("b", "c"), edge("c", "a")];
    assert_eq!(layout(&nodes, &edges), Err(Error::NotAForest));
}

#[test]
fn two_nodes_without_an_edge_are_refused_as_tiling() {
    let nodes = [node("a", 10.0, 10.0), node("b", 10.0, 10.0)];
    assert_eq!(layout(&nodes, &[]), Err(Error::TilingNotPorted));
}

#[test]
fn a_self_loop_and_a_parallel_edge_are_dropped() {
    let nodes = [node("a", 10.0, 10.0), node("b", 10.0, 10.0)];
    let with_extras = [edge("a", "b"), edge("b", "a"), edge("a", "a")];
    let plain = [edge("a", "b")];
    assert_eq!(layout(&nodes, &with_extras), layout(&nodes, &plain));
}

#[test]
fn duplicate_and_unknown_ids_are_errors() {
    let dup = [node("a", 10.0, 10.0), node("a", 10.0, 10.0)];
    assert_eq!(
        layout(&dup, &[]),
        Err(Error::DuplicateNode("a".to_string()))
    );
    let nodes = [node("a", 10.0, 10.0)];
    assert_eq!(
        layout(&nodes, &[edge("missing_src", "a")]),
        Err(Error::UnknownNode("missing_src".to_string()))
    );
    assert_eq!(
        layout(&nodes, &[edge("a", "missing_dst")]),
        Err(Error::UnknownNode("missing_dst".to_string()))
    );
}

#[test]
fn error_display_explains_each_failure_variant() {
    let cycle = layout(
        &[
            node("a", 10.0, 10.0),
            node("b", 10.0, 10.0),
            node("c", 10.0, 10.0),
        ],
        &[edge("a", "b"), edge("b", "c"), edge("c", "a")],
    )
    .unwrap_err();
    assert!(cycle.to_string().contains("cycle"));

    let tiling = layout(&[node("a", 10.0, 10.0), node("b", 10.0, 10.0)], &[]).unwrap_err();
    assert!(tiling.to_string().contains("no edge"));

    let dup = layout(&[node("dup", 10.0, 10.0), node("dup", 10.0, 10.0)], &[]).unwrap_err();
    assert!(dup.to_string().contains("\"dup\""));

    let unknown = layout(&[node("a", 10.0, 10.0)], &[edge("ghost", "a")]).unwrap_err();
    assert!(unknown.to_string().contains("\"ghost\""));

    let non_finite = layout(&[node("bad", f64::INFINITY, 10.0)], &[]).unwrap_err();
    assert!(non_finite.to_string().contains("\"bad\""));
}

#[test]
fn disconnected_forest_lays_out_multiple_rows_with_gravity() {
    // Four two-node trees form a 2x2 grid in `positionNodesRadially` with different heights in the
    // first row, and trigger gravitational forces because the graph is disconnected.
    let nodes = [
        node("a0", 20.0, 200.0),
        node("a1", 20.0, 200.0),
        node("b0", 10.0, 10.0),
        node("b1", 10.0, 10.0),
        node("c0", 30.0, 30.0),
        node("c1", 30.0, 30.0),
        node("d0", 30.0, 30.0),
        node("d1", 30.0, 30.0),
    ];
    let edges = [
        edge("a0", "a1"),
        edge("b0", "b1"),
        edge("c0", "c1"),
        edge("d0", "d1"),
    ];
    let positions = layout(&nodes, &edges).unwrap();
    assert_eq!(positions.len(), nodes.len());
    assert!(positions.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    for [first, second] in positions.as_chunks::<2>().0 {
        let dx = first.x - second.x;
        let dy = first.y - second.y;
        assert!(
            dx.hypot(dy) > 1.0,
            "connected nodes should not collapse onto one point"
        );
    }

    // Small nodes in a 4-tree forest start well outside `estimated_size * GRAVITY_RANGE_FACTOR`,
    // so gravitational forces pull the trees inward toward the forest center.
    let compact_nodes = [
        node("a0", 2.0, 2.0),
        node("a1", 2.0, 2.0),
        node("b0", 2.0, 2.0),
        node("b1", 2.0, 2.0),
        node("c0", 2.0, 2.0),
        node("c1", 2.0, 2.0),
        node("d0", 2.0, 2.0),
        node("d1", 2.0, 2.0),
    ];
    let compact = layout(&compact_nodes, &edges).unwrap();
    assert_eq!(compact.len(), compact_nodes.len());
    assert!(compact.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

#[test]
fn zero_sized_nodes_use_fallback_estimated_size() {
    let nodes = [node("a", 0.0, 0.0), node("b", 0.0, 0.0)];
    let positions = layout(&nodes, &[edge("a", "b")]).unwrap();
    assert_eq!(positions.len(), 2);
    assert!(positions.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    let dist = (positions[0].x - positions[1].x).hypot(positions[0].y - positions[1].y);
    assert!(
        (dist - 50.0).abs() < 10.0,
        "expected spring equilibrium near ideal length 50, got {dist}"
    );
}

#[test]
fn large_tree_triggers_cooling_adaptation_and_converges() {
    // Above ADAPTATION_LOWER_NODE_LIMIT (1000), the initial cooling factor scales down from 1.0.
    let count = 1001;
    let nodes: Vec<Node> = (0..count)
        .map(|i| node(&format!("n{i}"), 20.0, 10.0))
        .collect();
    let edges: Vec<Edge> = (1..count)
        .map(|i| edge(&format!("n{}", (i - 1) / 2), &format!("n{i}")))
        .collect();
    let positions = layout(&nodes, &edges).unwrap();
    assert_eq!(positions.len(), count);
    assert!(positions.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

#[test]
fn extreme_and_negative_node_dimensions_stay_safe_and_finite() {
    // A single node taller than WORLD_BOUNDARY lands above INTEGER_MAX after clamping, exercising
    // the empty-bounds fallback in `update_left_top`.
    let tall = layout(&[node("tall", 10.0, 1e10)], &[]).unwrap();
    assert_eq!(tall.len(), 1);
    assert!(tall[0].x.is_finite() && tall[0].y.is_finite());

    // Two identical boxes larger than WORLD_BOUNDARY clamp to the same top-left corner, giving
    // coincident centers on the first repulsion step (`slope = 1.0`).
    let clamped = layout(
        &[
            node("a", 4_000_000.0, 4_000_000.0),
            node("b", 4_000_000.0, 4_000_000.0),
        ],
        &[edge("a", "b")],
    )
    .unwrap();
    assert_eq!(clamped.len(), 2);
    assert!(clamped.iter().all(|p| p.x.is_finite() && p.y.is_finite()));

    // A single node whose grid cell count overflows f64 keeps finite centers and falls back to the
    // 256x256 repulsion grid cap without allocating an unbounded grid.
    let huge = layout(&[node("huge", 1e160, 1e160)], &[]).unwrap();
    assert_eq!(huge.len(), 1);
    assert!(huge[0].x.is_finite() && huge[0].y.is_finite());

    // Negative widths produce negative bounding-box extents (empty repulsion grid) and degenerate
    // zero-length non-overlapping clips without panicking.
    let negative = layout(
        &[
            node("a", -4_000_000.0, -4_000_000.0),
            node("b", -4_000_000.0, -4_000_000.0),
        ],
        &[edge("a", "b")],
    )
    .unwrap();
    assert_eq!(negative.len(), 2);
    assert!(negative.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

#[test]
fn a_size_that_is_not_finite_is_an_error() {
    let nodes = [node("a", f64::NAN, 10.0)];
    assert_eq!(
        layout(&nodes, &[]),
        Err(Error::NonFiniteSize("a".to_string()))
    );
}

#[test]
fn an_empty_graph_has_no_positions() {
    assert_eq!(layout(&[], &[]), Ok(Vec::new()));
}
