// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{atomicity,cancellation}_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::super::tests::arena;
use super::*;
use crate::Point;
use crate::layout_graph::source_views::edge_routes::EdgeRoute;
use crate::limits::{CancelReason, Cancellation};

thread_local! {
    static WATCH: Cell<Option<(usize, Point)>> = const { Cell::new(None) };
}

pub(super) fn position_translated(slot: usize, position: Option<Point>) {
    WATCH.with(|watch| {
        if let Some((target, _)) = watch.get()
            && target == slot
            && let Some(position) = position
        {
            watch.set(Some((target, position)));
        }
    });
}

fn position(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn set_positions(graph: &mut GraphArena, points: &[Point]) {
    for (node, point) in graph.node_state.iter_mut().zip(points) {
        node.top_left = Some(*point);
        // Preserve the identity of the original source position slot too.
        node.position_identity = 21;
    }
}

fn body_positions(graph: &GraphArena) -> Vec<(Option<Point>, u64)> {
    graph
        .node_state
        .iter()
        .map(|node| (node.top_left, node.position_identity))
        .collect()
}

fn routed_rollback(panic_mode: bool) {
    let points = [
        position(0., 0.),
        position(500., 500.),
        position(1000., 1000.),
    ];
    let mut graph = arena(3, &[[0, 1]]);
    set_positions(&mut graph, &points);
    graph.ordered_graph.edges[0].target_arrow = false;
    // The original fixture's initial CellSize is Go's graph constructor value.
    graph.view_mut(graph.root()).cell_size = 0.;
    let before_nodes = body_positions(&graph);
    let before_points = [
        position(10., 5.),
        position(250., 5.),
        position(250., 505.),
        position(500., 505.),
    ];
    let route = exact_route_fixture(before_points);
    let backing = (route.as_ptr(), route.capacity());
    let expected_backing = route.initialized_backing().to_vec();
    graph.edge_routes.insert(0, route);

    let calls = Cell::new(0);
    let observed = Cell::new(None);
    let cancellation = || {
        calls.set(calls.get() + 1);
        WATCH.with(|watch| {
            let (_, live) = watch.get().unwrap();
            if live == points[2] {
                None
            } else {
                observed.set(Some(live));
                assert!(!panic_mode, "packing mutation probe");
                Some(CancelReason::Cancelled)
            }
        })
    };
    WATCH.set(Some((2, points[2])));
    let cancellation = Cancellation::Poll(&cancellation);
    let view = graph.root();
    let mut work = WorkGuard::new(cancellation, "BinPack", i64::MAX).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| {
        graph.source_bin_pack_atomic(view, None, cancellation, &mut work)
    }));
    WATCH.set(None);

    let mode = if panic_mode { "panic" } else { "cancel" };
    if panic_mode {
        let error = result.expect_err("probe must unwind after the real packing translation");
        assert_eq!(
            error.downcast_ref::<&str>(),
            Some(&"packing mutation probe")
        );
    } else {
        assert_eq!(result.unwrap(), Err(Error::Cancelled));
    }
    let live = observed
        .get()
        .expect("probe must observe a real node mutation");
    assert_eq!(live, position(101_000., 101_000.));
    assert_eq!((calls.get(), work.used()), (14, 105));
    assert_eq!(body_positions(&graph), before_nodes);
    let route = &graph.edge_routes[&0];
    assert_eq!((route.as_ptr(), route.capacity()), backing);
    assert_eq!(route, &before_points);
    assert_eq!(route.initialized_backing(), expected_backing);
    emit_route_backing(mode, route);
    println!(
        "TALA_SOURCE_BIN_PACK_ROLLBACK {mode} x={} y={} polls={} work={} restored=true",
        live.x,
        live.y,
        calls.get(),
        work.used()
    );
}

pub(super) fn exact_route_fixture<const N: usize>(points: [Point; N]) -> EdgeRoute {
    let mut backing = Vec::with_capacity(N + 3);
    backing.extend(points);
    for index in N..N + 3 {
        backing.push(position(10_000.0 + index as f64, 20_000.0 + index as f64));
    }
    EdgeRoute::from_initialized_backing(backing, N)
}

pub(super) fn emit_route_backing(name: &str, route: &EdgeRoute) {
    let values = route
        .initialized_backing()
        .iter()
        .map(|point| format!("{:016x}:{:016x}", point.x.to_bits(), point.y.to_bits()))
        .collect::<Vec<_>>()
        .join(",");
    println!(
        "TALA_SOURCE_BIN_PACK_BACKING {name} {} {} {values}",
        route.len(),
        route.capacity()
    );
}

#[test]
fn source_bin_pack_post_mutation_cancel_restores_original_nodes_and_routes() {
    routed_rollback(false);
}

#[test]
fn source_bin_pack_post_mutation_panic_restores_original_nodes_and_routes() {
    routed_rollback(true);
}

#[test]
fn source_bin_pack_already_cancelled_stops_before_empty_pack() {
    let mut graph = arena(0, &[]);
    assert_eq!(
        graph.source_bin_pack(
            graph.root(),
            Cancellation::Signal(&|| Some(CancelReason::Cancelled))
        ),
        Err(Error::Cancelled)
    );
}

#[test]
fn source_bin_pack_restores_original_positions_after_unrouted_translation() {
    let points = [position(0., 0.), position(100., 100.)];
    let mut graph = arena(2, &[]);
    set_positions(&mut graph, &points);
    graph.compute_cell_size(graph.root());
    let before = body_positions(&graph);
    let observed = Cell::new(None);
    let cancellation = || {
        WATCH.with(|watch| {
            let (_, live) = watch.get().unwrap();
            if live.x >= 100_000. || live.y >= 100_000. {
                observed.set(Some(live));
                Some(CancelReason::Cancelled)
            } else {
                None
            }
        })
    };
    WATCH.set(Some((1, points[1])));
    let result = graph.source_bin_pack(graph.root(), Cancellation::Poll(&cancellation));
    WATCH.set(None);
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(body_positions(&graph), before);
    let live = observed.get().expect("unrouted component translated");
    assert_eq!(live, position(100_100., 100_100.));
    println!(
        "TALA_SOURCE_BIN_PACK_UNROUTED x={} y={} restored=true",
        live.x, live.y
    );
}
