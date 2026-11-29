// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/standalone_router_test.go.

use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
};

use super::*;
use crate::layout_graph::source_views::{
    RoutingCosts, route_stage::MAX_ROUTE_STAGE_WORK, tests::arena,
};
use crate::limits::CancelReason;

fn positioned_pair() -> GraphArena {
    let mut arena = arena(2, &[[0, 1]]);
    arena.node_state[1].top_left = Some(Point { x: 100.0, y: 0.0 });
    arena.ordered_graph.edges[0].target_arrow = false;
    arena.edge_routes.insert(0, Vec::with_capacity(3));
    arena
}

#[derive(Debug, PartialEq)]
struct Image {
    points: Vec<Point>,
    original: *const Point,
    route_capacity: usize,
    cell: f64,
    costs: RoutingCosts,
}

impl Image {
    fn capture(arena: &GraphArena) -> Self {
        let root = arena.view(arena.root());
        let points = &arena.edge_routes[&0];
        Self {
            points: points.to_vec(),
            original: points.as_ptr(),
            route_capacity: points.capacity(),
            cell: root.cell_size,
            costs: root.routing_costs(),
        }
    }
}

fn record_route(arena: &GraphArena, observed: &Cell<bool>) {
    assert_eq!(
        arena.port_path(0),
        [Point { x: 10.0, y: 5.0 }, Point { x: 100.0, y: 5.0 }]
    );
    observed.set(true);
}

#[test]
fn source_positioned_routing_cancellation_restores_the_tentative_route() {
    let mut arena = positioned_pair();
    let old = Image::capture(&arena);
    let tentative = Cell::new(false);
    let canceled = Cell::new(false);
    let cancel = || {
        tentative.get().then(|| {
            canceled.set(true);
            CancelReason::Cancelled
        })
    };
    assert_eq!(
        arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), MAX_ROUTE_STAGE_WORK),
            Cancellation::Poll(&cancel),
            |arena| record_route(arena, &tentative),
            trace_d2_shape_border,
        ),
        Err(Error::Cancelled),
    );
    assert!(canceled.get());
    assert_eq!(Image::capture(&arena), old);
}

#[test]
fn source_positioned_routing_panic_restores_the_tentative_route() {
    let mut arena = positioned_pair();
    let old = Image::capture(&arena);
    let tentative = Cell::new(false);
    let panic_when_ready = || {
        assert!(!tentative.get(), "standalone route mutation probe");
        None
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), MAX_ROUTE_STAGE_WORK),
            Cancellation::Poll(&panic_when_ready),
            |arena| record_route(arena, &tentative),
            trace_d2_shape_border,
        )
    }));
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"standalone route mutation probe")
    );
    assert_eq!(Image::capture(&arena), old);
}

#[test]
fn source_positioned_routing_work_limit_restores_the_tentative_route() {
    for limit in 1..=10_000 {
        let mut arena = positioned_pair();
        let old = Image::capture(&arena);
        let tentative = Cell::new(false);
        let observed = Cell::new(false);
        let check_route = || {
            if tentative.get() {
                observed.set(true);
            }
            None
        };
        let result = arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), limit),
            Cancellation::Poll(&check_route),
            |arena| record_route(arena, &tentative),
            trace_d2_shape_border,
        );
        if result.is_ok() {
            break;
        }
        if result == Err(Error::WorkLimit) && observed.get() {
            assert_eq!(Image::capture(&arena), old);
            // Pinned Go's original limit sweep first sees publication here.
            assert_eq!(limit, 21);
            return;
        }
    }
    panic!("no aggregate limit was observed after tentative route publication");
}

#[test]
fn source_positioned_routing_panic_at_shifted_shape_preserves_original_position_identity() {
    let mut arena = positioned_pair();
    for body in &mut arena.ordered_graph.nodes {
        (body.width, body.height) = (40.0, 40.0);
    }
    arena.node_state[1].top_left.as_mut().unwrap().x = 200.0;
    arena.node_state[0].source_shape = Some(D2ShapeKind::Circle);
    arena.ordered_graph.nodes[0].packing_decoration.is_multiple = true;
    let mut stale = Vec::with_capacity(5);
    stale.extend([Point { x: 17.0, y: 19.0 }, Point { x: 18.0, y: 19.0 }]);
    arena.edge_routes.insert(0, stale);
    let node = &arena.node_state[0];
    let top_left = node.top_left;
    let position_address = node.top_left.as_ref().map(std::ptr::from_ref);
    let position_identity = node.position_identity;
    let old = Image::capture(&arena);
    let tentative = Cell::new(false);
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), MAX_ROUTE_STAGE_WORK),
            Cancellation::None,
            |arena| {
                let points = arena.port_path(0);
                assert!(points.len() >= 2);
                assert_ne!(points, old.points);
                tentative.set(true);
            },
            |shape, bounds, port, adjacent| {
                if tentative.get() && shape == D2ShapeKind::Circle && bounds.x != 0.0 {
                    assert_eq!((bounds.x, bounds.y), (10.0, 0.0));
                    panic!("shifted shape trace observed");
                }
                trace_d2_shape_border(shape, bounds, port, adjacent)
            },
        )
    }));
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"shifted shape trace observed")
    );
    let node = &arena.node_state[0];
    assert_eq!(node.top_left, top_left);
    assert_eq!(
        node.top_left.as_ref().map(std::ptr::from_ref),
        position_address
    );
    assert_eq!(node.position_identity, position_identity);
    assert_eq!(Image::capture(&arena), old);
}

fn route(arena: &mut GraphArena, selected: &[usize]) -> Result<(), Error> {
    arena.route_source_positioned_edges_with_limits(
        arena.root(),
        selected,
        OvgBuildLimits::default(),
        MAX_ROUTE_STAGE_WORK,
        Cancellation::None,
    )
}

#[test]
fn source_positioned_routing_caps_selection_before_preflight_allocation() {
    let mut arena = arena(0, &[]);
    let requested = vec![usize::MAX; super::super::super::preflight::REFERENCE_LIMIT + 1];
    let allocation = allocation_counter::measure(|| {
        assert_eq!(route(&mut arena, &requested), Err(Error::WorkLimit));
    });
    assert_eq!(allocation.count_total, 0);
}

#[test]
fn source_positioned_routing_checks_selection_length_before_building_inventory() {
    let mut arena = positioned_pair();
    let root = arena.root();
    // Both sides must start with the same reusable preflight buffers.
    arena
        .validate_source_view(root, Cancellation::None, "RouteEdges")
        .unwrap();
    let budget = allocation_counter::measure(|| {
        assert!(
            arena
                .validate_source_view(root, Cancellation::None, "RouteEdges")
                .is_ok()
        );
    });
    let old = Image::capture(&arena);
    let allocation = allocation_counter::measure(|| {
        assert_eq!(route(&mut arena, &[0, 0]), Err(Error::InvalidGraph));
    });
    assert_eq!(allocation.count_total, budget.count_total);
    assert_eq!(Image::capture(&arena), old);
}

#[test]
fn source_positioned_routing_rejects_each_malformed_internal_graph() {
    assert_eq!(route(&mut arena(0, &[]), &[7]), Err(Error::InvalidGraph));
    let mut invalid_slot = positioned_pair();
    let root = invalid_slot.root();
    invalid_slot.view_mut(root).edges.push(usize::MAX);
    assert_eq!(route(&mut invalid_slot, &[0]), Err(Error::InvalidGraph));
    for (edge_slot, outside) in [(0, 0), (0, 1)] {
        let mut arena = positioned_pair();
        let root = arena.root();
        arena.view_mut(root).nodes.retain(|&node| node != outside);
        arena
            .containers_mut(root)
            .get_mut(&None)
            .unwrap()
            .retain(|&node| node != outside);
        assert_eq!(route(&mut arena, &[edge_slot]), Err(Error::InvalidGraph));
    }
    let mut missing = positioned_pair();
    missing.ordered_graph.edges[0].to = usize::MAX;
    assert_eq!(route(&mut missing, &[0]), Err(Error::InvalidGraph));
}

#[test]
fn source_positioned_routing_rejects_absent_graph_and_accepts_empty_selection() {
    // The input boundary rejects the absent graph before it can become
    // an arena receiver.
    assert!(serde_json::from_str::<crate::source_engine::AuthoredPositionedGraph>("null").is_err());
    assert_eq!(route(&mut arena(0, &[]), &[]), Ok(()));
    let mut arena = positioned_pair();
    let old = Image::capture(&arena);
    assert_eq!(route(&mut arena, &[]), Ok(()));
    assert_eq!(Image::capture(&arena), old);
}

mod table;
