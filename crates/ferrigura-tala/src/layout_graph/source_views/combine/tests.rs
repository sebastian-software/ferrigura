// SPDX-License-Identifier: MPL-2.0
// Source cases: D2 b463ea5, internal/packing/combine_test.go.

use std::cell::Cell;

use super::{CombineJournal, CombinePlacement, GraphArena, ViewId, combine_guard};
use crate::geometry::Box;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Point};

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn active(
    arena: &mut GraphArena,
    nodes: Vec<usize>,
    edges: Vec<usize>,
    independent: bool,
) -> ViewId {
    let view = arena.new_view();
    if !independent {
        arena.copy_entities_from(view, arena.root());
    }
    for &slot in &nodes {
        arena.node_state[slot].graph = Some(view);
    }
    arena.view_mut(view).nodes = nodes;
    arena.view_mut(view).edges = edges;
    view
}

#[test]
fn source_empty_graph_area_and_non_center_port_cost_are_finite() {
    let mut arena = arena(0, &[]);
    let root = arena.root();
    let area = arena.source_graph_area(root).unwrap();
    let cost = arena.source_non_center_port_cost(root);
    assert_eq!(area, 0.0);
    assert!(cost.is_finite());
    println!(
        "TALA_SOURCE_COMBINE_ENTITIES [\"empty graph costs\",\"{:016x}\",\"{:016x}\"]",
        area.to_bits(),
        cost.to_bits()
    );
}

#[test]
fn validates_node_owned_topology_across_shared_empty_maps() {
    let mut arena = arena(2, &[]);
    let root = arena.root();
    arena.view_mut(root).nodes.clear();
    arena.containers_mut(root).clear();
    let first = active(&mut arena, vec![0], Vec::new(), false);
    let second = active(&mut arena, vec![1], Vec::new(), false);
    arena.node_state[1].nears.insert(usize::MAX);
    let view_count = arena.views.len();

    assert!(matches!(
        arena.combine_subgraphs(root, &[first, second], &[], Cancellation::None),
        Err(Error::InvalidGraph)
    ));
    assert_eq!(arena.views.len(), view_count);
    assert_eq!(arena.node_state[0].graph, Some(first));
    assert_eq!(arena.node_state[1].graph, Some(second));
}

#[test]
fn combine_near_respects_fixed_and_ancestor_obstacles() {
    let mut arena = arena(4, &[]);
    let root = arena.root();
    arena.view_mut(root).nodes.clear();
    arena.containers_mut(root).clear();
    let leading = active(&mut arena, vec![0, 1, 2], Vec::new(), true);
    let later = active(&mut arena, vec![3], Vec::new(), true);
    let start = [
        point(200.0, 200.0),
        point(260.0, 200.0),
        point(200.0, 260.0),
        point(0.0, 0.0),
    ];
    for (slot, pos) in start.into_iter().enumerate() {
        let node = &mut arena.ordered_graph.nodes[slot];
        node.width = 40.0;
        node.height = 40.0;
        if slot < 3 {
            node.fixed_top_left = Some(pos);
        }
        arena.node_state[slot].top_left = Some(pos);
    }
    arena.node_state[0].nears.insert(3);
    arena.node_state[3].nears.insert(0);
    let obstacle = Box {
        x: 200.0,
        y: 140.0,
        width: 40.0,
        height: 40.0,
    };

    let combined = arena
        .combine_subgraphs(root, &[leading, later], &[obstacle], Cancellation::None)
        .unwrap();
    assert_eq!(arena.node_state[3].top_left, Some(point(140.0, 200.0)));
    for (state, original) in arena.node_state.iter().zip(&start[..3]) {
        assert_eq!(state.top_left, Some(*original));
    }
    assert_eq!(arena.view(combined).nodes, [0, 1, 2, 3]);
    assert_eq!(arena.view(combined).entities, arena.view(root).entities);
}

#[test]
fn mid_loop_cancellation_restores_exact_geometry_and_route_storage() {
    let mut arena = arena(81, &[[0, 0]]);
    let root = arena.root();
    arena.view_mut(root).nodes.clear();
    arena.view_mut(root).edges.clear();
    arena.containers_mut(root).clear();
    let first = active(&mut arena, vec![0], vec![0], true);
    let second = active(&mut arena, (1..=80).collect(), Vec::new(), true);
    for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        [node.width, node.height] = [if slot == 0 { 1000.0 } else { 1.0 }; 2];
        arena.node_state[slot].top_left = Some(if slot == 0 {
            point(100.0, 100.0)
        } else {
            point(0.0, 0.0)
        });
    }
    let mut edges = Vec::with_capacity(9);
    edges.extend([point(100.0, 100.0), point(150.0, 175.0)]);
    arena.edge_routes.insert(0, edges);
    let route = &arena.edge_routes[&0];
    let original_route = route.clone();
    let pointer = route.as_ptr();
    let capacity = route.capacity();
    let original_position = arena.node_state[0].top_left;
    let view_count = arena.views.len();

    let count = Cell::new(0);
    let poll = || {
        count.set(count.get() + 1);
        (count.get() == 4).then_some(CancelReason::Cancelled)
    };
    let mut work = combine_guard(Cancellation::Poll(&poll)).unwrap();
    let mut snapshot = None;
    let journal = CombineJournal::capture(
        &mut arena,
        root,
        &[first, second],
        Cancellation::None,
        &mut work,
        &mut snapshot,
    )
    .unwrap();
    let mut placement = CombinePlacement::new(root, journal.combined, &[]);
    assert!(matches!(
        placement.pack(journal.arena, &[first, second], false, &mut work),
        Err(Error::Cancelled)
    ));
    assert_ne!(journal.arena.node_state[0].top_left, original_position);
    assert_ne!(journal.arena.edge_routes[&0], original_route);
    assert_eq!(journal.arena.node_state[0].graph, Some(journal.combined));
    drop(journal);

    let restored_route = &arena.edge_routes[&0];
    assert_eq!(*restored_route, original_route);
    assert_eq!(restored_route.as_ptr(), pointer);
    assert_eq!(restored_route.capacity(), capacity);
    assert_eq!(arena.node_state[0].top_left, original_position);
    assert_eq!(arena.node_state[0].graph, Some(first));
    assert!(
        arena.node_state[1..]
            .iter()
            .all(|node| node.graph == Some(second))
    );
    assert_eq!(arena.views.len(), view_count);
}

#[test]
fn arrowhead_label_top_left_truncates_measured_dimensions() {
    assert_eq!(
        crate::label_geometry::route::endpoint_label_top_left(
            &[point(0.0, 0.0), point(100.0, 0.0)],
            0,
            ["triangle", "none"],
            2.0,
            [30.9, 12.9],
        )
        .unwrap(),
        point(5.0, -20.0)
    );
}

#[test]
fn arrowhead_labels_match_pinned_renderer_geometry() {
    let horizontal = [point(0.0, 0.0), point(100.0, 0.0)];
    let vertical = [point(0.0, 0.0), point(0.0, 100.0)];
    let bend = [point(0.0, 0.0), point(45.0, 0.0), point(45.0, 70.0)];
    for (route, endpoint, heads, size, expected) in [
        (
            &horizontal[..],
            0,
            ["triangle", "none"],
            [30.9, 12.9],
            point(5.0, -20.0),
        ),
        (
            &horizontal[..],
            1,
            ["none", "diamond"],
            [40.0, 14.0],
            point(55.0, -25.0),
        ),
        (
            &vertical[..],
            1,
            ["circle", "triangle"],
            [21.25, 11.75],
            point(8.0, 84.0),
        ),
        (
            &bend[..],
            1,
            ["none", "cf-many-required"],
            [33.8, 15.2],
            point(56.0, 50.0),
        ),
    ] {
        assert_eq!(
            crate::label_geometry::route::endpoint_label_top_left(
                route, endpoint, heads, 2.0, size
            )
            .unwrap(),
            expected
        );
    }
}

#[test]
fn edge_box_measures_empty_route_points_and_ordinary_caption() {
    use crate::layout_graph::{Label, source_views::EdgeLabelState};
    use crate::route_output::Anchor;

    let mut arena = arena(2, &[[0, 1]]);
    assert_eq!(
        arena.source_route_bounds(0).unwrap(),
        [
            point(f64::INFINITY, f64::INFINITY),
            point(f64::NEG_INFINITY, f64::NEG_INFINITY)
        ]
    );
    arena.edge_routes.insert(
        0,
        vec![
            point(1.0, 5.0),
            point(10.0, 5.0),
            point(10.0, 50.0),
            point(1.0, 50.0),
        ],
    );
    assert_eq!(
        arena.source_route_bounds(0).unwrap(),
        [point(1.0, 5.0), point(10.0, 50.0)]
    );
    arena.ordered_graph.edges[0].label = Some(Label {
        text: String::new(),
        width: 100.0,
        height: 100.0,
    });
    arena.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(Anchor::OutsideBottomRight),
            ..Default::default()
        },
    );
    assert_eq!(
        arena.source_route_bounds(0).unwrap(),
        [point(-97.0, -7.0), point(10.0, 93.0)]
    );
}

#[test]
fn edge_box_includes_both_renderer_endpoint_labels() {
    use crate::layout_graph::source_views::EdgeEndpointLabels;

    let mut arena = arena(2, &[[0, 1]]);
    arena
        .edge_routes
        .insert(0, vec![point(0.0, 0.0), point(100.0, 0.0)]);
    arena
        .edge_arrowheads
        .insert(0, ["triangle".into(), "triangle".into()]);
    arena.edge_endpoint_labels.insert(
        0,
        EdgeEndpointLabels {
            size: [Some([30.0, 12.0]), Some([40.0, 14.0])],
            text_bytes: [0; 2],
            stroke_width: None,
        },
    );
    assert_eq!(
        arena.source_route_bounds(0).unwrap(),
        [point(0.0, -22.0), point(100.0, 0.0)]
    );
}
