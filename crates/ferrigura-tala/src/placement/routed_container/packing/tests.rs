// SPDX-License-Identifier: MPL-2.0
// Positioned fixtures captured by running Pack against pinned D2 TALA.

use super::*;
use crate::limits::CancelReason;
use std::cell::Cell;

fn packing_work() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap()
}
use crate::placement::routed_inventory::tests::positioned;

#[test]
fn keeps_the_routed_child_attached_to_the_frame() {
    let (graph, mut layout) = positioned(
        &[
            ("container", None, [0.0, 0.0, 300.0, 300.0]),
            ("attached", Some("container"), [220.0, 140.0, 20.0, 20.0]),
            ("movable", Some("container"), [70.0, 70.0, 20.0, 20.0]),
        ],
        &[("container", "attached", &[[300.0, 150.0], [240.0, 150.0]])],
    );
    let before = layout.edges[0].clone();
    let backing = layout.edges[0].points.as_ptr();
    pack_frame(&graph, &mut layout);
    assert_eq!(layout.edges[0], before);
    assert_eq!(layout.edges[0].points.as_ptr(), backing);
    assert_eq!(
        boxes(&layout),
        [
            [0.0, 0.0, 300.0, 300.0],
            [220.0, 140.0, 20.0, 20.0],
            [220.0, 180.0, 20.0, 20.0],
        ]
    );
}

#[test]
fn keeps_the_complete_attached_side_when_the_children_move() {
    let (graph, mut layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
            ("external", None, [190.0, -100.0, 20.0, 20.0]),
        ],
        &[("container", "external", &[[200.0, 30.0], [200.0, -80.0]])],
    );
    let before = layout.edges[0].clone();
    pack_frame(&graph, &mut layout);
    assert_eq!(layout.edges[0], before);
    assert_eq!(
        boxes(&layout),
        [
            [20.0, 30.0, 700.0, 600.0],
            [80.0, 90.0, 20.0, 20.0],
            [120.0, 90.0, 20.0, 20.0],
            [190.0, -100.0, 20.0, 20.0],
        ]
    );
}

#[test]
fn keeps_the_box_of_a_routed_curved_or_modified_container() {
    for (shape, is_3d, is_multiple, height) in [
        (Shape::Square, false, false, 140.0),
        (Shape::Oval, false, false, 600.0),
        (Shape::Square, true, false, 600.0),
        (Shape::Square, false, true, 600.0),
    ] {
        let (mut graph, mut layout) = positioned(
            &[
                ("container", None, [20.0, 30.0, 700.0, 600.0]),
                ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
                ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
                ("external", None, [360.0, -100.0, 20.0, 20.0]),
            ],
            &[("container", "external", &[[370.0, 30.0], [370.0, -80.0]])],
        );
        let root = &mut graph.nodes[0];
        root.shape = shape;
        root.desired_width = Some(700.0);
        root.packing_decoration.is_3d = is_3d;
        root.packing_decoration.is_multiple = is_multiple;
        let route = layout.edges[0].clone();
        let backing = layout.edges[0].points.as_ptr();
        pack_frame(&graph, &mut layout);
        assert_eq!(boxes(&layout)[0], [20.0, 30.0, 700.0, height]);
        assert_eq!(layout.edges[0], route);
        assert_eq!(layout.edges[0].points.as_ptr(), backing);
    }
}

#[test]
fn moves_a_routed_component_as_one_and_wraps_the_frame() {
    let (graph, mut layout) = routed_component();
    pack_compounds(&graph, &mut layout).unwrap();
    assert_eq!(
        boxes(&layout),
        [
            [0.0, 0.0, 280.0, 220.0],
            [60.0, 60.0, 40.0, 40.0],
            [60.0, 120.0, 40.0, 40.0],
            [180.0, 120.0, 40.0, 40.0],
        ]
    );
    assert_eq!(
        layout.edges[0].points,
        [Point { x: 100.0, y: 140.0 }, Point { x: 180.0, y: 140.0 },]
    );
}

#[test]
fn leaves_the_scope_unchanged_if_a_moved_leaf_blocks_an_external_route() {
    let (graph, mut layout) = positioned(
        &[
            ("container", None, [0.0, 0.0, 600.0, 420.0]),
            ("alone", Some("container"), [380.0, 260.0, 40.0, 40.0]),
            ("first", Some("container"), [40.0, 80.0, 40.0, 40.0]),
            ("second", Some("container"), [160.0, 80.0, 40.0, 40.0]),
            ("left", None, [-300.0, 65.0, 40.0, 40.0]),
            ("right", None, [800.0, 65.0, 40.0, 40.0]),
        ],
        &[
            ("first", "second", &[[80.0, 100.0], [160.0, 100.0]]),
            ("left", "right", &[[-260.0, 85.0], [800.0, 85.0]]),
        ],
    );
    let before = serde_json::to_vec(&layout).unwrap();
    pack_frame(&graph, &mut layout);
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
}

fn pack_frame(graph: &LayoutGraph, layout: &mut Layout) {
    let mut work = packing_work();
    let pass = Pass::new(graph, &mut work).unwrap();
    pass.pack_scope(Some(0), layout, &mut work).unwrap();
}

fn boxes(layout: &Layout) -> Vec<[f64; 4]> {
    layout
        .nodes
        .iter()
        .map(|node| [node.x, node.y, node.width, node.height])
        .collect()
}

#[test]
fn exhausted_work_cannot_publish_a_partially_packed_layout() {
    let (graph, mut baseline) = routed_component();
    let before = serde_json::to_vec(&baseline).unwrap();
    let mut work = packing_work();
    pack_with_work(&graph, &mut baseline, &mut work).unwrap();
    let used = work.used();
    work = packing_work();
    work.set_limit(used - 1);
    assert_ne!(serde_json::to_vec(&baseline).unwrap(), before);
    let (_, mut layout) = routed_component();
    let points = layout.edges[0].points.as_ptr();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
    assert_eq!(layout.edges[0].points.as_ptr(), points);
}

fn routed_component() -> (LayoutGraph, Layout) {
    positioned(
        &[
            ("container", None, [0.0, 0.0, 600.0, 420.0]),
            ("alone", Some("container"), [380.0, 260.0, 40.0, 40.0]),
            ("first", Some("container"), [40.0, 80.0, 40.0, 40.0]),
            ("second", Some("container"), [160.0, 80.0, 40.0, 40.0]),
        ],
        &[("first", "second", &[[80.0, 100.0], [160.0, 100.0]])],
    )
}

#[test]
fn compacts_only_the_side_opposite_the_fixed_top_attachment() {
    let (graph, mut layout) = positioned(
        &[
            ("container", None, [0.0, 0.0, 300.0, 300.0]),
            ("left", Some("container"), [60.0, 60.0, 20.0, 20.0]),
            ("right", Some("container"), [220.0, 60.0, 20.0, 20.0]),
            ("movable", Some("container"), [100.0, 220.0, 20.0, 20.0]),
            ("outside", None, [140.0, -120.0, 20.0, 20.0]),
        ],
        &[
            ("container", "outside", &[[150.0, 0.0], [150.0, -100.0]]),
            (
                "left",
                "outside",
                &[[70.0, 60.0], [70.0, -100.0], [140.0, -100.0]],
            ),
            (
                "right",
                "outside",
                &[[230.0, 60.0], [230.0, -100.0], [160.0, -100.0]],
            ),
        ],
    );
    let routes = layout.edges.clone();
    pack_frame(&graph, &mut layout);
    assert_eq!(layout.edges, routes);
    assert_eq!(
        boxes(&layout),
        [
            [0.0, 0.0, 300.0, 140.0],
            [60.0, 60.0, 20.0, 20.0],
            [220.0, 60.0, 20.0, 20.0],
            [100.0, 60.0, 20.0, 20.0],
            [140.0, -120.0, 20.0, 20.0],
        ]
    );
}

#[test]
fn compacts_an_authored_width_without_moving_the_attached_side() {
    let (mut graph, mut layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [80.0, 90.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
            ("external", None, [80.0, -100.0, 20.0, 20.0]),
        ],
        &[
            ("container", "external", &[[50.0, 30.0], [50.0, -80.0]]),
            ("first", "external", &[[90.0, 90.0], [90.0, -80.0]]),
        ],
    );
    graph.nodes[0].desired_width = Some(700.0);
    let routes = layout.edges.clone();
    let storage: Vec<_> = layout
        .edges
        .iter()
        .map(|route| route.points.as_ptr())
        .collect();
    pack_frame(&graph, &mut layout);
    assert_eq!(
        boxes(&layout),
        [
            [20.0, 30.0, 700.0, 140.0],
            [80.0, 90.0, 20.0, 20.0],
            [120.0, 90.0, 20.0, 20.0],
            [80.0, -100.0, 20.0, 20.0],
        ]
    );
    assert_eq!(layout.edges, routes);
    for (route, backing) in layout.edges.iter().zip(storage) {
        assert_eq!(route.points.as_ptr(), backing);
    }
}

#[test]
fn keeps_the_fixed_routed_frame_origin() {
    for (fixed, expected) in [
        (false, [0.0, 40.0, 300.0, 260.0]),
        (true, [0.0, 0.0, 300.0, 300.0]),
    ] {
        let (mut graph, mut layout) = positioned(
            &[
                ("container", None, [0.0, 0.0, 300.0, 300.0]),
                ("anchor", Some("container"), [100.0, 220.0, 20.0, 20.0]),
                ("moving", Some("container"), [100.0, 140.0, 20.0, 20.0]),
                ("external", None, [90.0, 400.0, 20.0, 20.0]),
            ],
            &[("container", "external", &[[100.0, 300.0], [100.0, 400.0]])],
        );
        graph.nodes[0].desired_width = Some(300.0);
        graph.nodes[0].fixed_top_left = fixed.then_some(Point { x: 0.0, y: 0.0 });
        graph.nodes[1].fixed_top_left = Some(Point { x: 40.0, y: 120.0 });
        let routes = layout.edges.clone();
        pack_frame(&graph, &mut layout);
        assert_eq!(boxes(&layout)[0], expected, "fixed={fixed}");
        assert_eq!(boxes(&layout)[1], [100.0, 220.0, 20.0, 20.0]);
        assert_eq!(layout.edges, routes);
    }
}

fn routed_paint() -> (LayoutGraph, Layout) {
    let long_route: Vec<_> = (0..300)
        .map(|index| [90.0, 90.0 - f64::from(index)])
        .collect();
    let (mut graph, mut layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [80.0, 90.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
            ("external", None, [80.0, -240.0, 20.0, 20.0]),
        ],
        &[
            ("first", "external", &long_route),
            ("container", "external", &[[50.0, 30.0], [50.0, -230.0]]),
        ],
    );
    graph.nodes[0].desired_width = Some(700.0);
    for route in &mut layout.edges {
        route.points.reserve_exact(4);
    }
    (graph, layout)
}

#[test]
fn routed_packing_preserves_the_painted_shape_of_descendant_edges() {
    // Pinned Pack retains the box for rounded corners or a curve and uses the
    // shrink for the same coordinates when the route has square corners.
    for (radius, curved, height) in [
        (None, false, 600.0),
        (Some("0"), false, 140.0),
        (Some("0"), true, 600.0),
    ] {
        let (mut graph, mut layout) = routed_paint();
        graph.edges[0].border_radius = radius.map(str::to_owned);
        graph.edges[0].is_curve = curved;
        let edges = layout.edges.clone();
        pack_with_work(&graph, &mut layout, &mut packing_work()).unwrap();
        assert_eq!(
            boxes(&layout),
            [
                [20.0, 30.0, 700.0, height],
                [80.0, 90.0, 20.0, 20.0],
                [120.0, 90.0, 20.0, 20.0],
                [80.0, -240.0, 20.0, 20.0],
            ]
        );
        assert_eq!(layout.edges, edges);
    }
}

#[test]
fn routed_descendant_loop_that_leaves_the_candidate_keeps_the_frame() {
    let (mut graph, mut layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
            ("external", None, [40.0, -100.0, 20.0, 20.0]),
        ],
        &[
            (
                "moving",
                "moving",
                &[[45.0, 150.0], [45.0, 550.0], [55.0, 550.0], [55.0, 150.0]],
            ),
            ("container", "external", &[[50.0, 30.0], [50.0, -80.0]]),
        ],
    );
    graph.nodes[0].desired_width = Some(700.0);
    let exterior = layout.edges[1].clone();
    pack_frame(&graph, &mut layout);
    assert_eq!(
        boxes(&layout),
        [
            [20.0, 30.0, 700.0, 600.0],
            [80.0, 90.0, 20.0, 20.0],
            [120.0, 90.0, 20.0, 20.0],
            [40.0, -100.0, 20.0, 20.0],
        ]
    );
    assert_eq!(layout.edges[1], exterior);
}

#[test]
fn routed_self_loop_owned_by_the_frame_keeps_its_box() {
    let (mut graph, mut layout) = positioned(
        &[
            ("container", None, [20.0, 30.0, 700.0, 600.0]),
            ("first", Some("container"), [40.0, 50.0, 20.0, 20.0]),
            ("moving", Some("container"), [40.0, 130.0, 20.0, 20.0]),
        ],
        &[(
            "container",
            "container",
            &[[50.0, 30.0], [50.0, -20.0], [100.0, -20.0], [100.0, 30.0]],
        )],
    );
    graph.nodes[0].desired_width = Some(700.0);
    let exterior = layout.edges[0].clone();
    pack_frame(&graph, &mut layout);
    assert_eq!(
        boxes(&layout),
        [
            [20.0, 30.0, 700.0, 600.0],
            [80.0, 90.0, 20.0, 20.0],
            [120.0, 90.0, 20.0, 20.0],
        ]
    );
    assert_eq!(layout.edges[0], exterior);
}

fn root_routed_candidate() -> (LayoutGraph, Layout) {
    let (graph, mut layout) = positioned(
        &[
            ("from", None, [0.0, 0.0, 10.0, 10.0]),
            ("to", None, [500.0, 500.0, 10.0, 10.0]),
            ("isolate", None, [1000.0, 1000.0, 10.0, 10.0]),
        ],
        &[(
            "from",
            "to",
            &[[10.0, 5.0], [250.0, 5.0], [250.0, 505.0], [500.0, 505.0]],
        )],
    );
    layout.edges[0].points.reserve_exact(4);
    (graph, layout)
}

#[test]
fn work_limit_during_candidate_search_keeps_the_routed_layout() {
    let (graph, mut layout) = root_routed_candidate();
    let snapshot = serde_json::to_vec(&layout).unwrap();
    let nodes = layout.nodes.as_ptr();
    let route = &layout.edges[0].points;
    let storage = (route.as_ptr(), route.capacity());
    // Packing temporarily translates the unanchored node before the body
    // bounds are scanned at work unit 66 on this fixture.
    let mut work = WorkGuard::new(Cancellation::None, "BinPack", 75).unwrap();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::WorkLimit)
    );
    assert!(work.used() > 75);
    assert_eq!(serde_json::to_vec(&layout).unwrap(), snapshot);
    assert_eq!(layout.nodes.as_ptr(), nodes);
    let route = &layout.edges[0].points;
    assert_eq!((route.as_ptr(), route.capacity()), storage);
}

#[test]
fn cancellation_inside_candidate_discovery_keeps_the_routed_layout() {
    let (graph, mut layout) = root_routed_candidate();
    let (_, mut control) = root_routed_candidate();
    pack_with_work(&graph, &mut control, &mut packing_work()).unwrap();
    assert_eq!(boxes(&control)[2], [0.0, 30.0, 10.0, 10.0]);

    let before = serde_json::to_vec(&layout).unwrap();
    let nodes = layout.nodes.as_ptr();
    let route = &layout.edges[0].points;
    let storage = (route.as_ptr(), route.capacity());
    let polls = Cell::new(0);
    let cancel = || {
        let poll = polls.get() + 1;
        polls.set(poll);
        // This poll completes the body-bounds scan in placement candidate
        // discovery, after the isolated node has moved in the private trial.
        (poll == 6).then_some(CancelReason::Cancelled)
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&cancel),
        "BinPack",
        MAX_BIN_PACK_WORK_UNITS,
    )
    .unwrap();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::Cancelled)
    );
    assert_eq!(work.used(), 68);
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
    assert_eq!(layout.nodes.as_ptr(), nodes);
    let route = &layout.edges[0].points;
    assert_eq!((route.as_ptr(), route.capacity()), storage);
}

#[test]
fn cancellation_during_routed_container_clipping_preserves_layout_storage() {
    let (mut graph, mut layout) = routed_paint();
    graph.edges[0].border_radius = Some("0".into());
    let before = serde_json::to_vec(&layout).unwrap();
    let nodes = layout.nodes.as_ptr();
    let route_storage: Vec<_> = layout
        .edges
        .iter()
        .map(|edge| (edge.points.as_ptr(), edge.points.capacity()))
        .collect();
    let polls = Cell::new(0);
    let cancel = || {
        let poll = polls.get() + 1;
        polls.set(poll);
        // The first poll after validating the long edge's points and corner
        // controls is inside its segment scan, after trial placement has moved.
        (poll == 74).then_some(CancelReason::Cancelled)
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&cancel),
        "BinPack",
        MAX_BIN_PACK_WORK_UNITS,
    )
    .unwrap();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::Cancelled)
    );
    assert_eq!(work.used(), 6912);
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
    assert_eq!(layout.nodes.as_ptr(), nodes);
    for (edge, (backing, capacity)) in layout.edges.iter().zip(route_storage) {
        assert_eq!(edge.points.as_ptr(), backing);
        assert_eq!(edge.points.capacity(), capacity);
    }
}

#[test]
fn cancellation_during_route_inventory_keeps_all_geometry_and_route_storage() {
    let names: Vec<_> = (0..100).map(|index| index.to_string()).collect();
    let bodies: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, id)| {
            (
                id.as_str(),
                None,
                [
                    f64::from(u32::try_from(index).unwrap()) * 20.0,
                    0.0,
                    10.0,
                    10.0,
                ],
            )
        })
        .collect();
    let (graph, mut layout) = positioned(
        &bodies,
        &[(&names[0], &names[99], &[[10.0, 5.0], [1980.0, 5.0]])],
    );
    layout.edges[0].points.reserve(4);
    let before = serde_json::to_vec(&layout).unwrap();
    let node_backing = layout.nodes.as_ptr();
    let route_backing = layout.edges[0].points.as_ptr();
    let capacity = layout.edges[0].points.capacity();
    let calls = Cell::new(0);
    let cancellation = || {
        let call = calls.get() + 1;
        calls.set(call);
        (call == 3).then_some(CancelReason::Cancelled)
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&cancellation),
        "BinPack",
        MAX_BIN_PACK_WORK_UNITS,
    )
    .unwrap();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::Cancelled)
    );
    // The initial and snapshot polls pass. Work 128 is inside the ordered
    // node scan, before the inventory has reached any edge or solver mutation.
    assert_eq!(work.used(), 128);
    assert_eq!(calls.get(), 3);
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
    assert_eq!(layout.nodes.as_ptr(), node_backing);
    assert_eq!(layout.edges[0].points.as_ptr(), route_backing);
    assert_eq!(layout.edges[0].points.capacity(), capacity);
}

#[test]
fn cancellation_before_publication_rolls_back_the_entire_routed_layout() {
    let (graph, mut baseline) = routed_component();
    let started = Cell::new(0);
    let observe = || {
        started.set(started.get() + 1);
        None
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&observe),
        "BinPack",
        MAX_BIN_PACK_WORK_UNITS,
    )
    .unwrap();
    pack_with_work(&graph, &mut baseline, &mut work).unwrap();

    let (_, mut layout) = routed_component();
    let before = serde_json::to_vec(&layout).unwrap();
    assert_ne!(serde_json::to_vec(&baseline).unwrap(), before);
    let calls = Cell::new(0);
    let cancellation = || {
        let call = calls.get() + 1;
        calls.set(call);
        (call == started.get()).then_some(CancelReason::Cancelled)
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&cancellation),
        "BinPack",
        MAX_BIN_PACK_WORK_UNITS,
    )
    .unwrap();
    assert_eq!(
        pack_with_work(&graph, &mut layout, &mut work),
        Err(Error::Cancelled)
    );
    assert_eq!(serde_json::to_vec(&layout).unwrap(), before);
}
