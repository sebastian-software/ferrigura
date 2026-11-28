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
