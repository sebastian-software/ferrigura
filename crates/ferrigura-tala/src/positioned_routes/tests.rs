// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{adapter,transaction,reroute_label_geometry}_test.go.

use super::*;
use crate::Node;
use crate::route_output::LAYOUT_STROKE_WIDTH;

#[test]
fn selected_routing_bounds_and_validates_requested_edges_before_translation() {
    let (graph, mut layout) = fixture();
    let foreign = edge("existing", false, "");
    // Make any attempt at positioned translation fail before routing.
    layout.nodes.clear();
    let before = layout.clone();
    assert_eq!(
        route_edges(
            &graph,
            &mut layout,
            &[&graph.edges[0], &graph.edges[0]],
            Cancellation::None,
        ),
        Err(Error::InvalidGraph)
    );
    assert_eq!(
        route_edges(
            &graph,
            &mut layout,
            &vec![&graph.edges[0]; MAX_INPUT_EDGES + 1],
            Cancellation::None,
        ),
        Err(Error::WorkLimit)
    );
    assert_eq!(
        route_edges(&graph, &mut layout, &[&foreign], Cancellation::None),
        Err(Error::InvalidGraph)
    );
    assert_eq!(layout, before);
}

#[test]
fn selected_routing_requires_every_measured_object_to_be_positioned() {
    let (graph, mut layout) = fixture();
    layout.nodes.remove(0);
    let before = layout.clone();
    assert_eq!(
        route_edges(&graph, &mut layout, &[&graph.edges[0]], Cancellation::None),
        Err(Error::InvalidGraph)
    );
    assert_eq!(layout, before);
}

#[test]
fn rerouting_a_selected_edge_preserves_the_other_curve_and_saved_caption_in_place() {
    let (mut graph, mut layout) = fixture();
    graph.edges[0] = edge("existing", false, "existing label");
    graph.edges[0].label_width = 80.0;
    layout.edges[0].is_curve = true;
    layout.edges[0]
        .points
        .insert(1, Point { x: 180.0, y: 10.0 });
    layout.edges[0].label = Some(PositionedRouteLabel {
        anchor: Anchor::OutsideTopCenter,
        percentage: Some(0.5),
    });
    add_selection(&mut graph, &mut layout, "");
    let original = layout.clone();
    let retained_points = layout.edges[0].points.as_ptr();
    route_edges(&graph, &mut layout, &[&graph.edges[1]], Cancellation::None).unwrap();
    assert_eq!(layout.nodes, original.nodes);
    assert_eq!(layout.edges[0], original.edges[0]);
    assert_eq!(layout.edges[0].points.as_ptr(), retained_points);
    assert_eq!(
        layout.edges[1].points,
        [Point { x: 110.0, y: 50.0 }, Point { x: 250.0, y: 50.0 }]
    );
    assert!(!layout.edges[1].is_curve);
}

#[test]
fn selected_routing_reserves_the_original_label_for_forward_and_reversed_edges() {
    for reverse in [false, true] {
        for percentage in [0.35, 0.5, 0.65] {
            let (mut graph, mut layout) = fixture();
            for (node, position) in graph.nodes.iter_mut().zip(&mut layout.nodes) {
                (node.width, node.height) = (40.0, 40.0);
                (position.width, position.height, position.y) = (40.0, 40.0, 0.0);
            }
            layout.nodes[0].x = 0.0;
            layout.nodes[1].x = 600.0;
            graph.edges[0] = edge("existing", reverse, "existing label");
            layout.edges[0].points = vec![Point { x: 40.0, y: 20.0 }, Point { x: 600.0, y: 20.0 }];
            layout.edges[0].label = Some(PositionedRouteLabel {
                anchor: Anchor::UnlockedTop,
                percentage: Some(percentage),
            });
            add_selection(&mut graph, &mut layout, "new label");
            let original = layout.edges[0].clone();
            let retained_points = layout.edges[0].points.as_ptr();
            let original_box = rendered_label_box(&original);
            route_edges(&graph, &mut layout, &[&graph.edges[1]], Cancellation::None).unwrap();
            assert_eq!(layout.edges[0], original);
            assert_eq!(layout.edges[0].points.as_ptr(), retained_points);
            let selected = &layout.edges[1];
            assert_eq!(
                selected.points,
                [Point { x: 40.0, y: 10.0 }, Point { x: 600.0, y: 10.0 }]
            );
            let anchor = if percentage == 0.35 {
                Anchor::OutsideTopRight
            } else {
                Anchor::OutsideTopLeft
            };
            assert_eq!(
                selected.label,
                Some(PositionedRouteLabel {
                    anchor,
                    percentage: Some(0.0)
                })
            );
            assert!(!selected.is_curve);
            let new_box = rendered_label_box(selected);
            assert!(
                original_box[0].x >= new_box[1].x
                    || new_box[0].x >= original_box[1].x
                    || original_box[0].y >= new_box[1].y
                    || new_box[0].y >= original_box[1].y,
                "reverse={reverse}, percentage={percentage}, old={original_box:?}, new={new_box:?}",
            );
        }
    }
}

#[test]
fn selecting_a_foreign_same_id_edge_preserves_all_authored_and_positioned_state() {
    let (mut graph, mut layout) = fixture();
    let mut lifeline = edge("lifeline", false, "");
    lifeline.target = "a-source-lifeline".to_owned();
    graph.edges.push(lifeline);
    layout.edges.push(PositionedRoute {
        id: "lifeline".to_owned(),
        points: vec![Point { x: 60.0, y: 80.0 }, Point { x: 60.0, y: 180.0 }],
        label: None,
        is_curve: false,
    });
    let (foreign, _) = fixture();
    assert_eq!(foreign.edges[0].id, graph.edges[0].id);
    let before = layout.clone();
    let retained = layout.edges[0].points.as_ptr();
    let destination = graph.edges[1].target.as_ptr();
    assert_eq!(
        route_edges(
            &graph,
            &mut layout,
            &[&foreign.edges[0]],
            Cancellation::None
        ),
        Err(Error::InvalidGraph)
    );
    assert_eq!(layout, before);
    assert_eq!(layout.edges[0].points.as_ptr(), retained);
    assert_eq!(graph.edges[1].target.as_ptr(), destination);
    assert_eq!(graph.edges[1].target, "a-source-lifeline");
}

#[test]
fn selected_routing_requires_complete_routes_for_every_unselected_edge() {
    let (mut graph, mut layout) = three_nodes([[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]], 10.0);
    graph.edges[1].source = "b".to_owned();
    let before = layout.clone();
    assert_eq!(
        route_edges(&graph, &mut layout, &[&graph.edges[0]], Cancellation::None),
        Err(Error::InvalidGraph)
    );
    assert_eq!(layout, before);
}

#[test]
fn selected_routing_keeps_every_vertex_on_an_authoritative_bent_route() {
    let (graph, mut layout) = three_nodes([[0.0, 0.0], [200.0, 0.0], [100.0, 120.0]], 40.0);
    layout.edges[1].points = vec![
        Point { x: 40.0, y: 20.0 },
        Point { x: 70.0, y: 20.0 },
        Point { x: 70.0, y: 140.0 },
        Point { x: 100.0, y: 140.0 },
    ];
    let before = layout.edges[1].clone();
    let retained_points = layout.edges[1].points.as_ptr();
    route_edges(&graph, &mut layout, &[&graph.edges[0]], Cancellation::None).unwrap();
    assert_eq!(layout.edges[1], before);
    assert_eq!(layout.edges[1].points.as_ptr(), retained_points);
}

#[test]
fn empty_route_selection_keeps_the_unrouted_graph() {
    let mut layout = PositionedLayout {
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let mut graph = Graph {
        direction: None,
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    for (id, [x, y, width, height]) in [
        ("a", [4.0, 4.0, 8.0, 8.0]),
        ("b", [16.0, 16.0, 8.0, 8.0]),
        ("c", [2.0, 18.0, 8.0, 8.0]),
        ("d", [20.0, 6.0, 12.0, 8.0]),
        ("e", [26.0, 16.0, 4.0, 16.0]),
    ] {
        graph.nodes.push(rectangle(id, width, height));
        layout.nodes.push(NodeGeometry {
            id: id.to_owned(),
            x,
            y,
            width,
            height,
        });
    }
    for (source, target) in [
        ("a", "b"),
        ("a", "c"),
        ("a", "d"),
        ("b", "c"),
        ("b", "e"),
        ("a", "e"),
    ] {
        let id = format!("{source}-{target}");
        graph.edges.push(Edge {
            source: source.to_owned(),
            target: target.to_owned(),
            target_arrow: false,
            ..edge(&id, false, "")
        });
        layout.edges.push(PositionedRoute {
            id,
            points: Vec::new(),
            label: None,
            is_curve: false,
        });
    }
    let before = layout.clone();
    route_edges(&graph, &mut layout, &[], Cancellation::None).unwrap();
    assert_eq!(layout, before);
}

#[test]
fn cancellation_at_publication_preserves_selected_and_retained_route_state() {
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let (mut graph, mut layout) = fixture();
    add_selection(&mut graph, &mut layout, "new label");
    let requested = [&graph.edges[1]];
    let initial = layout.clone();
    let retained_points = layout.edges[0].points.as_ptr();
    let completed_polls = Cell::new(0);
    let record = || {
        completed_polls.set(completed_polls.get() + 1);
        None
    };
    let mut successful = initial.clone();
    route_edges(
        &graph,
        &mut successful,
        &requested,
        Cancellation::Poll(&record),
    )
    .unwrap();
    assert_ne!(successful.edges[1], initial.edges[1]);

    let polls = Cell::new(0);
    let cancel_before_publish = || {
        polls.set(polls.get() + 1);
        (polls.get() == completed_polls.get()).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        route_edges(
            &graph,
            &mut layout,
            &requested,
            Cancellation::Poll(&cancel_before_publish),
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(layout, initial);
    assert_eq!(layout.edges[0].points.as_ptr(), retained_points);
}

fn three_nodes(coordinates: [[f64; 2]; 3], size: f64) -> (Graph, PositionedLayout) {
    let (mut graph, mut layout) = fixture();
    graph.nodes = ["a", "b", "c"].map(|id| rectangle(id, size, size)).into();
    layout.nodes = graph
        .nodes
        .iter()
        .zip(coordinates)
        .map(|(node, [x, y])| NodeGeometry {
            id: node.id.clone(),
            x,
            y,
            width: size,
            height: size,
        })
        .collect();
    layout.edges[0].points.clear();
    add_selection(&mut graph, &mut layout, "");
    graph.edges[1].target = "c".to_owned();
    for edge in &mut graph.edges {
        edge.target_arrow = false;
    }
    (graph, layout)
}

fn rendered_label_box(route: &PositionedRoute) -> [Point; 2] {
    let saved = route.label.unwrap();
    let label = RoutedLabel {
        anchor: saved.anchor,
        percentage: saved.percentage.unwrap_or_default(),
        width: 100.0,
        height: 20.0,
    };
    let origin = label.top_left(&route.points, LAYOUT_STROKE_WIDTH).unwrap();
    [
        origin,
        Point {
            x: origin.x + label.width,
            y: origin.y + label.height,
        },
    ]
}

fn add_selection(graph: &mut Graph, layout: &mut PositionedLayout, label: &str) {
    graph.edges.push(edge("selected", false, label));
    layout.edges.push(PositionedRoute {
        id: "selected".to_owned(),
        points: Vec::new(),
        label: None,
        is_curve: false,
    });
}

fn fixture() -> (Graph, PositionedLayout) {
    let nodes = ["a", "b"].map(|id| rectangle(id, 100.0, 60.0));
    let bodies = nodes
        .iter()
        .zip([10.0, 250.0])
        .map(|(node, x)| NodeGeometry {
            id: node.id.clone(),
            x,
            y: 20.0,
            width: node.width,
            height: node.height,
        })
        .collect();
    (
        Graph {
            direction: None,
            nodes: nodes.into(),
            edges: vec![edge("existing", false, "")],
        },
        PositionedLayout {
            nodes: bodies,
            edges: vec![PositionedRoute {
                id: "existing".to_owned(),
                points: vec![Point { x: 110.0, y: 50.0 }, Point { x: 250.0, y: 50.0 }],
                label: None,
                is_curve: false,
            }],
        },
    )
}

fn rectangle(id: &str, width: f64, height: f64) -> Node {
    Node {
        id: id.to_owned(),
        parent_id: None,
        direction: None,
        is_group: false,
        shape: "rectangle".to_owned(),
        width,
        height,
        label: String::new(),
        label_width: 0.0,
        label_height: 0.0,
    }
}

fn edge(id: &str, reverse: bool, label: &str) -> Edge {
    Edge {
        id: id.to_owned(),
        source: "a".to_owned(),
        target: "b".to_owned(),
        source_arrow: reverse,
        target_arrow: !reverse,
        label: label.to_owned(),
        label_width: if label.is_empty() { 0.0 } else { 100.0 },
        label_height: if label.is_empty() { 0.0 } else { 20.0 },
    }
}

#[test]
fn selected_loops_nest_around_a_retained_curve_and_its_caption() {
    let (mut graph, mut layout) = fixture();
    layout.nodes[0].x = 100.0;
    layout.nodes[0].y = 100.0;
    layout.nodes[1].x = 350.0;
    layout.nodes[1].y = 110.0;
    graph.edges.clear();
    layout.edges.clear();
    for (id, target, source_arrow, target_arrow, [width, height]) in [
        ("frozen", "a", false, true, [60.0, 20.0]),
        ("large", "a", false, true, [65.0, 22.0]),
        ("small", "a", false, true, [20.0, 10.0]),
        ("both", "a", true, true, [0.0, 0.0]),
        ("reversed", "a", true, false, [40.0, 15.0]),
        ("plain", "a", false, false, [35.0, 18.0]),
        ("ordinary", "b", false, true, [55.0, 19.0]),
    ] {
        graph.edges.push(Edge {
            target: target.to_owned(),
            source_arrow,
            target_arrow,
            label_width: width,
            label_height: height,
            ..edge(id, false, if width > 0.0 { id } else { "" })
        });
        layout.edges.push(PositionedRoute {
            id: id.to_owned(),
            points: Vec::new(),
            label: None,
            is_curve: false,
        });
    }
    layout.edges[0].points = route_points(&[
        [100.0, 115.0],
        [25.0, 115.0],
        [25.0, 65.0],
        [125.0, 65.0],
        [125.0, 100.0],
    ]);
    layout.edges[0].label = Some(positioned_label(Anchor::OutsideTopCenter, 0.5));
    layout.edges[0].is_curve = true;
    layout.edges[1].label = Some(positioned_label(Anchor::UnlockedBottom, 0.37));

    let before = layout.clone();
    let retained_points = layout.edges[0].points.as_ptr();
    let requested = [6, 1, 3, 4, 5, 2].map(|index| &graph.edges[index]);
    route_edges(&graph, &mut layout, &requested, Cancellation::None).unwrap();
    assert_eq!(layout.nodes, before.nodes);
    assert_eq!(layout.edges[0], before.edges[0]);
    assert_eq!(layout.edges[0].points.as_ptr(), retained_points);
    let expected: [(&[[f64; 2]], Option<PositionedRouteLabel>); 6] = [
        (
            &[
                [100.0, 115.0],
                [-150.0, 115.0],
                [-150.0, -76.0],
                [125.0, -76.0],
                [125.0, 100.0],
            ],
            Some(positioned_label(Anchor::OutsideTopCenter, 0.37)),
        ),
        (
            &[
                [100.0, 115.0],
                [-30.0, 115.0],
                [-30.0, 9.0],
                [125.0, 9.0],
                [125.0, 100.0],
            ],
            Some(positioned_label(Anchor::OutsideTopCenter, 0.0)),
        ),
        (
            &[
                [175.0, 100.0],
                [175.0, 70.0],
                [230.0, 70.0],
                [230.0, 115.0],
                [200.0, 115.0],
            ],
            None,
        ),
        (
            &[
                [125.0, 100.0],
                [125.0, -31.0],
                [-80.0, -31.0],
                [-80.0, 115.0],
                [100.0, 115.0],
            ],
            Some(positioned_label(Anchor::OutsideBottomCenter, 1.0)),
        ),
        (
            &[
                [125.0, 160.0],
                [125.0, 190.0],
                [70.0, 190.0],
                [70.0, 145.0],
                [100.0, 145.0],
            ],
            Some(positioned_label(Anchor::OutsideTopCenter, 0.0)),
        ),
        (
            &[[200.0, 137.0], [350.0, 137.0]],
            Some(positioned_label(Anchor::OutsideTopCenter, 0.0)),
        ),
    ];
    for (selected, (points, label)) in layout.edges.iter().skip(1).zip(expected) {
        assert_eq!(selected.points, route_points(points), "{}", selected.id);
        assert_eq!(selected.label, label, "{}", selected.id);
        assert!(!selected.is_curve, "{}", selected.id);
    }

    // Rerouting a smaller subset must reserve all its now-authoritative peers,
    // including the selected loops created by the previous call.
    let before = layout.clone();
    let route_allocations = layout
        .edges
        .iter()
        .map(|route| route.points.as_ptr())
        .collect::<Vec<_>>();
    let requested = [6, 2].map(|index| &graph.edges[index]);
    route_edges(&graph, &mut layout, &requested, Cancellation::None).unwrap();
    assert_eq!(layout.nodes, before.nodes);
    for index in [0, 1, 3, 4, 5] {
        assert_eq!(layout.edges[index], before.edges[index]);
        assert_eq!(
            layout.edges[index].points.as_ptr(),
            route_allocations[index]
        );
    }
    assert_eq!(
        layout.edges[2].points,
        route_points(&[
            [100.0, 115.0],
            [-208.0, 115.0],
            [-208.0, -135.0],
            [125.0, -135.0],
            [125.0, 100.0]
        ])
    );
    assert_eq!(layout.edges[2].label, before.edges[2].label);
    assert_eq!(layout.edges[6], before.edges[6]);
}

fn route_points(points: &[[f64; 2]]) -> Vec<Point> {
    points.iter().map(|&[x, y]| Point { x, y }).collect()
}

fn positioned_label(anchor: Anchor, percentage: f64) -> PositionedRouteLabel {
    PositionedRouteLabel {
        anchor,
        percentage: Some(percentage),
    }
}

#[test]
fn selected_ordinary_edges_reconsider_saved_standard_label_anchors() {
    let (mut graph, mut layout) = fixture();
    graph.edges[0].label = "ordinary".to_owned();
    graph.edges[0].label_width = 50.0;
    graph.edges[0].label_height = 20.0;
    layout.edges[0].label = Some(positioned_label(Anchor::OutsideBottomLeft, 0.6));
    let before = layout.clone();

    route_edges(&graph, &mut layout, &[&graph.edges[0]], Cancellation::None).unwrap();

    assert_eq!(layout.nodes, before.nodes);
    assert_eq!(layout.edges[0].points, before.edges[0].points);
    assert_eq!(
        layout.edges[0].label,
        Some(positioned_label(Anchor::OutsideTopCenter, 0.6))
    );
}
