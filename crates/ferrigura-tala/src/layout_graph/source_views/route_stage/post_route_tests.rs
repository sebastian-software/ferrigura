// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/post_route_atomicity_test.go.

use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
};

use super::*;
use crate::Point;
use crate::layout_graph::{
    Arrangement,
    source_views::{ClusterId, ClusterView, RoutingCosts, tests::arena},
};
use crate::limits::CancelReason;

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
                *arena.view_mut(root).routing_costs_mut() = RoutingCosts {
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
    assert_eq!(arena.view(root).routing_costs(), RoutingCosts::default());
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

#[derive(Clone, Copy, Debug)]
enum Stage {
    Simplify,
    Balance,
    Branch,
    Swap,
}

const STAGES: [Stage; 4] = [Stage::Simplify, Stage::Balance, Stage::Branch, Stage::Swap];

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Simplify => simplify::STAGE,
            Self::Balance => balance_segments::STAGE,
            Self::Branch => cluster_branching::STAGE,
            Self::Swap => swap_ports::STAGE,
        }
    }

    fn arena(self) -> GraphArena {
        match self {
            Self::Simplify => simplification_graph(),
            Self::Balance => balance_graph(),
            Self::Branch => branching_graph(),
            Self::Swap => swap_graph(),
        }
    }

    fn kernel(self, arena: &mut GraphArena, guard: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
        let root = arena.root();
        match self {
            Self::Simplify => arena.simplify_live_routes(root, guard),
            Self::Balance => arena.balance_live_edge_segments(root, guard),
            Self::Branch => arena.fix_live_cluster_branches(root, guard),
            Self::Swap => arena.swap_live_edge_ports(root, guard),
        }
    }
}

fn observe_boundary(kind: &str, stage: Stage, value: u64) {
    if std::env::var_os("TALA_SOURCE_POST_ROUTE_ATOMICITY").is_none() {
        return;
    }
    let name = match (kind, stage) {
        ("hostile-work", Stage::Simplify) => "simplify hostile segments",
        ("hostile-work", Stage::Balance) => "balance hostile segments",
        ("hostile-work", Stage::Branch) => "cluster hostile candidates",
        ("hostile-work", Stage::Swap) => "swap hostile pairs",
        (_, Stage::Simplify) => "simplify",
        (_, Stage::Balance) => "balance",
        (_, Stage::Branch) => "cluster branching",
        (_, Stage::Swap) => "swap ports",
    };
    println!("TALA_SOURCE_POST_ROUTE_ATOMICITY {kind} {value} {name}");
}

fn set_bodies(arena: &mut GraphArena, geometry: &[[f64; 4]]) {
    for (slot, &[x, y, width, height]) in geometry.iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point { x, y });
        let body = &mut arena.ordered_graph.nodes[slot];
        (body.width, body.height) = (width, height);
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
}

fn balance_graph() -> GraphArena {
    let mut arena = arena(2, &[[0, 1]]);
    set_bodies(
        &mut arena,
        &[
            [0.0, 0.0, 1_000.0, 1_000.0],
            [0.0, 2_000.0, 1_000.0, 1_000.0],
        ],
    );
    arena.edge_routes.insert(
        0,
        route_with_spare_capacity([[1.0, 1_000.0], [1.0, 2_000.0]]),
    );
    arena
}

fn branching_graph() -> GraphArena {
    let mut arena = arena(4, &[[0, 1], [0, 2]]);
    let root = arena.root();
    set_bodies(
        &mut arena,
        &[
            [10_000.0, 10_000.0, 10.0, 10.0],
            [11_000.0, 11_000.0, 10.0, 10.0],
            [12_000.0, 12_000.0, 10.0, 10.0],
            [11_000.0, 11_000.0, 10.0, 10.0],
        ],
    );
    arena.view_mut(root).nodes.truncate(3);
    arena
        .containers_mut(root)
        .get_mut(&None)
        .unwrap()
        .truncate(3);
    let cluster = ClusterId(0);
    arena.cluster_records.push(ClusterView {
        owner: Some(root),
        vessel: Some(3),
        nodes: vec![1, 2].into(),
        arrangement: Some(Arrangement::Row),
        desired_arrangement: Some(Arrangement::Row),
        ..ClusterView::default()
    });
    arena.clusters_mut(root).insert(3, cluster);
    arena.node_state[1].cluster = Some(cluster);
    arena.node_state[2].cluster = Some(cluster);
    arena.node_state[3].is_cluster_vessel = true;
    arena.edge_routes.insert(
        0,
        route_with_spare_capacity([[0.0, 0.0], [0.0, -10.0], [-100.0, -10.0], [-100.0, 100.0]]),
    );
    arena.edge_routes.insert(
        1,
        route_with_spare_capacity([[0.0, 0.0], [0.0, 10.0], [100.0, 10.0], [100.0, -5.0]]),
    );
    arena
}

fn swap_graph() -> GraphArena {
    let mut arena = arena(3, &[[2, 1], [1, 2]]);
    let root = arena.root();
    set_bodies(
        &mut arena,
        &[
            [0.0, 150.0, 200.0, 100.0],
            [200.0, 0.0, 50.0, 50.0],
            [100.0, 175.0, 50.0, 50.0],
        ],
    );
    arena.node_state[0].is_container = true;
    arena.ordered_graph.nodes[0].children.push(2);
    arena.ordered_graph.nodes[2].parent = Some(0);
    arena.containers_mut(root).insert(None, vec![0, 1]);
    arena.containers_mut(root).insert(Some(0), vec![2]);
    arena.edge_routes.insert(
        0,
        route_with_spare_capacity([[138.0, 175.0], [138.0, 25.0], [200.0, 25.0]]),
    );
    arena.edge_routes.insert(
        1,
        route_with_spare_capacity([[225.0, 50.0], [225.0, 75.0], [112.0, 75.0], [112.0, 175.0]]),
    );
    arena
}

fn hostile_segments(vertical: bool) -> GraphArena {
    let mut arena = arena(2, &[[0, 1]]);
    set_bodies(
        &mut arena,
        &[
            [10_000.0, 10_000.0, 10.0, 10.0],
            [20_000.0, 20_000.0, 10.0, 10.0],
        ],
    );
    let points = std::array::from_fn::<_, 129, _>(|index| {
        let index = f64::from(u32::try_from(index).unwrap());
        if vertical { [0.0, index] } else { [index, 0.0] }
    });
    arena
        .edge_routes
        .insert(0, route_with_spare_capacity(points));
    arena
}

#[test]
fn source_post_route_kernels_charge_the_injected_work_limit() {
    for stage in STAGES {
        let mut arena = match stage {
            Stage::Simplify => hostile_segments(false),
            Stage::Balance => hostile_segments(true),
            _ => stage.arena(),
        };
        let root = arena.root();
        let mut guard = SourceRouteGuard::new(Cancellation::None, 64).unwrap();
        let result = match stage {
            Stage::Simplify => arena.simplify_points(root, 0, &mut guard).map(|_| ()),
            Stage::Swap => {
                let nodes = arena.view(root).nodes.clone();
                nodes
                    .iter()
                    .try_for_each(|&node| arena.swap_ports_at(node, &mut guard).map(|_| ()))
            }
            _ => stage.kernel(&mut arena, &mut guard),
        };
        assert_eq!(result, Err(Error::WorkLimit), "{stage:?}");
        assert_eq!(guard.used(), 64, "{stage:?}");
        observe_boundary("hostile-work", stage, guard.used());
    }
}

#[derive(Debug, PartialEq)]
struct RouteImage {
    points: Vec<Point>,
    address: *const Point,
    capacity: usize,
}

impl RouteImage {
    fn capture(arena: &GraphArena) -> Vec<Self> {
        arena
            .view(arena.root())
            .edges
            .iter()
            .map(|&edge| {
                let points = &arena.edge_routes[&edge];
                Self {
                    points: points.to_vec(),
                    address: points.as_ptr(),
                    capacity: points.capacity(),
                }
            })
            .collect()
    }
}

struct StageTrial {
    outcome: Result<(), Error>,
    polls: usize,
    observed: bool,
}

fn observe_route_mutation(stage: Stage, limit: u64, stop_on_write: bool) -> StageTrial {
    let mut arena = stage.arena();
    let root = arena.root();
    let before = RouteImage::capture(&arena);
    let written = Cell::new(false);
    let observed = Cell::new(false);
    let polls = Cell::new(0);
    let register_write = |edge| {
        if edge == 0 {
            written.set(true);
        }
    };
    let poll = || {
        polls.set(polls.get() + 1);
        if written.get() {
            observed.set(true);
        }
        (written.get() && stop_on_write).then_some(CancelReason::Cancelled)
    };
    let outcome = arena.run_source_route_stage_with_limit(
        root,
        &[],
        stage.name(),
        limit,
        Cancellation::Poll(&poll),
        |arena, guard| {
            guard.route_write = Some(&register_write);
            stage.kernel(arena, guard)
        },
    );
    if outcome.is_err() {
        assert_eq!(RouteImage::capture(&arena), before, "{stage:?}");
    }
    StageTrial {
        outcome,
        polls: polls.get(),
        observed: observed.get(),
    }
}

#[test]
fn source_post_route_stages_cancel_after_a_real_tentative_write() {
    for (stage, expected_polls) in STAGES.into_iter().zip([11, 11, 15, 13]) {
        let trial = observe_route_mutation(stage, MAX_ROUTE_STAGE_WORK, true);
        assert_eq!(trial.outcome, Err(Error::Cancelled), "{stage:?}");
        assert!(trial.observed, "{stage:?}");
        assert_eq!(trial.polls, expected_polls, "{stage:?}");
        observe_boundary("late-cancel", stage, trial.polls as u64);
    }
}

#[test]
fn source_post_route_stage_limits_restore_routes_after_a_real_write() {
    for (stage, expected_cap) in STAGES.into_iter().zip([35, 55, 58, 64]) {
        let mut found = None;
        for cap in 1..=10_000 {
            let trial = observe_route_mutation(stage, cap, false);
            if trial.outcome.is_ok() {
                break;
            }
            assert_eq!(trial.outcome, Err(Error::WorkLimit), "{stage:?} cap={cap}");
            if trial.observed {
                found = Some(cap);
                break;
            }
        }
        assert_eq!(found, Some(expected_cap), "{stage:?}");
        observe_boundary("late-limit", stage, found.unwrap());
    }
}
