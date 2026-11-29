// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/post_route_atomicity_test.go.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::Point;
use crate::layout_graph::source_views::{RoutingCosts, tests::arena};

fn route_with_spare_capacity<const N: usize>(points: [[f64; 2]; N]) -> Vec<Point> {
    let mut route = Vec::with_capacity(N + 3);
    route.extend(points.map(|[x, y]| Point { x, y }));
    route
}

fn simplification_graph() -> GraphArena {
    let mut arena = arena(2, &[[0, 1]]);
    arena.node_state[0].top_left = Some(Point {
        x: 1_000.0,
        y: 1_000.0,
    });
    arena.node_state[1].top_left = Some(Point {
        x: 2_000.0,
        y: 2_000.0,
    });
    arena.ordered_graph.edges[0].target_arrow = false;
    arena.edge_routes.insert(
        0,
        route_with_spare_capacity([
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [20.0, 10.0],
            [20.0, 0.0],
        ]),
    );
    arena
}

#[test]
fn source_route_stage_validates_extra_limits_before_capturing_routes() {
    let mut arena = arena(2, &[[0, 1]]);
    let root = arena.root();
    arena.view_mut(root).nodes.clear();
    arena.view_mut(root).edges.clear();
    arena.containers_mut(root).clear();
    for node in &mut arena.node_state {
        node.graph = None;
    }
    arena
        .edge_routes
        .insert(0, Vec::with_capacity(MAX_POSITIONED_ROUTE_POINTS + 1));
    let address = arena.edge_routes[&0].as_ptr();
    let unexpected = |_: &mut GraphArena, _: &mut SourceRouteGuard<'_>| -> Result<(), Error> {
        panic!("invalid extra edges reached the mutation callback")
    };
    assert_eq!(
        arena.run_source_route_stage(
            root,
            &vec![0; super::super::preflight::REFERENCE_LIMIT + 1],
            "extra references",
            Cancellation::None,
            unexpected,
        ),
        Err(Error::WorkLimit),
    );
    assert_eq!(
        arena.run_source_route_stage(root, &[0], "extra capacity", Cancellation::None, unexpected),
        Err(Error::WorkLimit),
    );
    assert_eq!(arena.edge_routes[&0].as_ptr(), address);
    arena.edge_routes.insert(
        0,
        vec![Point { x: 0.0, y: 0.0 }, Point { x: 100.0, y: 0.0 }],
    );
    let address = arena.edge_routes[&0].as_ptr();
    assert_eq!(
        arena.run_source_route_stage_with_limit(
            root,
            &[0; 20],
            "extra duplicates",
            10,
            Cancellation::None,
            unexpected
        ),
        Err(Error::WorkLimit),
    );
    assert_eq!(arena.edge_routes[&0].as_ptr(), address);
}

#[test]
fn source_route_stage_panic_restores_graph_coefficients_and_node_position() {
    let mut arena = simplification_graph();
    let root = arena.root();
    arena.view_mut(root).cell_size = 17.0;
    let original_position = arena.node_state[0].top_left;
    let position_address = arena.node_state[0]
        .top_left
        .as_ref()
        .map(std::ptr::from_ref);
    let position_id = arena.node_state[0].position_identity;
    let route = arena.edge_routes[&0].as_ptr();
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.run_source_route_stage(
            root,
            &[],
            "cache rollback",
            Cancellation::None,
            |arena, guard| -> Result<(), Error> {
                arena.view_mut(root).cell_size = 99.0;
                arena.view_mut(root).routing_costs = RoutingCosts {
                    crossing: 101.0,
                    turn: 102.0,
                    non_center_port: 103.0,
                };
                let node = &mut arena.node_state[0];
                node.top_left = Some(Point { x: 123.0, y: 456.0 });
                node.position_identity = node.position_identity.wrapping_add(1);
                guard.step()?;
                panic!("route graph mutation probe");
            },
        )
    }));
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"route graph mutation probe")
    );
    assert_eq!(arena.view(root).cell_size, 17.0);
    assert_eq!(arena.view(root).routing_costs, RoutingCosts::default());
    assert_eq!(arena.node_state[0].top_left, original_position);
    assert_eq!(
        arena.node_state[0]
            .top_left
            .as_ref()
            .map(std::ptr::from_ref),
        position_address
    );
    assert_eq!(arena.node_state[0].position_identity, position_id);
    assert_eq!(arena.edge_routes[&0].as_ptr(), route);
}

#[test]
fn source_route_work_guard_rejects_addition_past_the_integer_limit() {
    let mut guard = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    guard.used = u64::MAX - 1;
    assert_eq!(guard.add(1), Ok(()));
    assert_eq!(guard.used(), u64::MAX);
    assert_eq!(guard.add(1), Err(Error::WorkLimit));
    assert_eq!(guard.used(), u64::MAX);
    assert!(guard.limit_refused());
}
