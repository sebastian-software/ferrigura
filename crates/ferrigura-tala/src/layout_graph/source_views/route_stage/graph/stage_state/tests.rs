// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/edge_routing_stage_atomicity_test.go.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use super::super::{MAX_EDGE_ROUTING_WORK, SourceGraphRoute};
use super::*;
use crate::Point;
use crate::layout_graph::source_views::{
    route_stage::route_component::RoutedComponent, tests::arena,
};
use crate::limits::{CancelReason, Cancellation};

type Stage = RouteStageState<Arc<usize>>;
type SnapshotCapture =
    fn(&GraphArena, ViewId, RoutedComponent) -> Result<Option<Arc<usize>>, Error>;

fn mutation_graph() -> GraphArena {
    let mut graph = arena(2, &[[0, 1]]);
    let root = graph.root();
    graph.node_state[1].top_left = Some(Point { x: 100.0, y: 0.0 });
    graph.ordered_graph.edges[0].target_arrow = false;
    graph.edge_routes.insert(0, Vec::with_capacity(3));
    graph.view_mut(root).cell_size = 17.0;
    graph
}

fn stored_snapshot() -> Stage {
    let stage = Stage::default();
    let mut snapshots = Vec::with_capacity(3);
    snapshots.push(Arc::new(7));
    *stage.snapshots.borrow_mut() = Some(snapshots);
    stage
}

fn route_stage(
    arena: &mut GraphArena,
    stage: &Stage,
    limit: u64,
    cancellation: Cancellation<'_>,
    mut show_route: impl FnMut(&GraphArena),
    mut show_split: impl FnMut(&GraphArena),
) -> Result<(), Error> {
    let root = arena.root();
    stage.run(None::<SnapshotCapture>, |mut observers| {
        let route_observer = observers.subgraph_routed.take().unwrap();
        let mut subgraph_routed = |arena: &GraphArena, view, selected| {
            show_route(arena);
            route_observer.routed(arena, view, selected)
        };
        let mut routing_completed = || {
            if let Some(observer) = &mut observers.routing_completed {
                observer();
            }
        };
        arena.route_source_graph_components_with_limit(
            root,
            SourceGraphRoute {
                force_reroute: false,
                previously_completed: stage.completed(),
            },
            cancellation,
            limit,
            GraphRouteObservers {
                subgraph_routed: Some(&mut subgraph_routed),
                routing_completed: Some(&mut routing_completed),
                split_owner_changed: Some(&mut show_split),
            },
        )
    })
}

#[derive(Clone, Debug, PartialEq)]
struct StageImage {
    points: Vec<Point>,
    route_backing: *const Point,
    route_capacity: usize,
    cell_size: f64,
    owners: Vec<Option<ViewId>>,
    view_count: usize,
    completed: bool,
    snapshots: Option<(*const Arc<usize>, usize, Vec<*const usize>)>,
}

impl StageImage {
    fn capture(arena: &GraphArena, stage: &Stage) -> Self {
        let points = &arena.edge_routes[&0];
        Self {
            points: points.to_vec(),
            route_backing: points.as_ptr(),
            route_capacity: points.capacity(),
            cell_size: arena.view(arena.root()).cell_size,
            owners: arena.node_state.iter().map(|node| node.graph).collect(),
            view_count: arena.views.len(),
            completed: stage.completed(),
            snapshots: stage.snapshots.borrow().as_ref().map(|rows| {
                (
                    rows.as_ptr(),
                    rows.capacity(),
                    rows.iter().map(Arc::as_ptr).collect(),
                )
            }),
        }
    }
}

#[derive(Clone, Copy)]
enum Interrupt {
    AfterRoute,
    PanicAfterRoute,
    AfterCompletion,
}

fn check_rollback(mode: Interrupt) {
    let mut arena = mutation_graph();
    let stage = stored_snapshot();
    let before = StageImage::capture(&arena, &stage);
    let mutated = Cell::new(false);
    let observed = Cell::new(false);
    let interrupt = || {
        let ready = match mode {
            Interrupt::AfterRoute | Interrupt::PanicAfterRoute => mutated.get(),
            Interrupt::AfterCompletion => stage.completed(),
        };
        if !ready {
            return None;
        }
        observed.set(true);
        assert!(
            !matches!(mode, Interrupt::PanicAfterRoute),
            "post-route mutation probe"
        );
        Some(CancelReason::Cancelled)
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        route_stage(
            &mut arena,
            &stage,
            MAX_EDGE_ROUTING_WORK,
            Cancellation::Poll(&interrupt),
            |arena| {
                assert_eq!(
                    arena.edge_routes[&0],
                    [Point { x: 10.0, y: 5.0 }, Point { x: 100.0, y: 5.0 }]
                );
                mutated.set(true);
            },
            |_| {},
        )
    }));
    if matches!(mode, Interrupt::PanicAfterRoute) {
        assert_eq!(
            result.unwrap_err().downcast_ref::<&str>(),
            Some(&"post-route mutation probe"),
        );
    } else {
        assert_eq!(result.unwrap(), Err(Error::Cancelled));
    }
    assert!(mutated.get());
    assert!(observed.get());
    assert_eq!(StageImage::capture(&arena, &stage), before);
}

#[test]
fn source_route_stage_cancellation_after_mutation_restores_exact_state() {
    check_rollback(Interrupt::AfterRoute);
}

#[test]
fn source_route_stage_panic_after_mutation_restores_exact_state() {
    check_rollback(Interrupt::PanicAfterRoute);
}

#[test]
fn source_route_stage_late_cancellation_restores_completion_flag() {
    check_rollback(Interrupt::AfterCompletion);
}

#[test]
fn source_route_stage_aggregate_limits_restore_near_only_external_owner() {
    let mut arena = arena(2, &[[0, 0]]);
    let root = arena.root();
    arena.view_mut(root).nodes.truncate(1);
    arena
        .containers_mut(root)
        .get_mut(&None)
        .unwrap()
        .truncate(1);
    arena.ordered_graph.nodes[1].id = 3;
    arena.ordered_graph.edges[0].target_arrow = false;
    arena.node_state[1].top_left = Some(Point { x: 200.0, y: 0.0 });
    let owner = arena.new_view();
    arena.view_mut(owner).nodes.push(1);
    arena.containers_mut(owner).insert(None, vec![1]);
    arena.node_state[1].graph = Some(owner);
    arena.node_state[0].nears.insert(1);
    let stage = Stage::default();
    let views = arena.views.len();

    for (limit, assigned) in [(14, false), (30, true)] {
        let changed = Cell::new(false);
        let observed = Cell::new(false);
        let check_owner = || {
            if changed.get() {
                observed.set(true);
            }
            None
        };
        assert_eq!(
            route_stage(
                &mut arena,
                &stage,
                limit,
                Cancellation::Poll(&check_owner),
                |_| panic!("the aggregate must stop before routing"),
                |arena| changed.set(arena.node_state[1].graph != Some(owner)),
            ),
            Err(Error::WorkLimit),
        );
        assert_eq!(observed.get(), assigned);
        assert_eq!(arena.node_state[1].graph, Some(owner));
        assert_eq!(arena.views.len(), views);
        assert!(!stage.completed());
    }

    assert_eq!(
        route_stage(
            &mut arena,
            &stage,
            MAX_EDGE_ROUTING_WORK,
            Cancellation::None,
            |_| {},
            |_| {},
        ),
        Ok(()),
    );
    assert_eq!(arena.node_state[1].graph, Some(owner));
    assert_eq!(arena.views.len(), views);
    assert!(stage.completed());
    assert!(arena.edge_routes[&0].len() >= 2);
}

#[test]
fn source_route_stage_restores_snapshots_after_post_callback_cancellation() {
    let mut arena = mutation_graph();
    let stage = stored_snapshot();
    let before = StageImage::capture(&arena, &stage);
    let observed = Cell::new(false);
    let cancel = || {
        if stage.snapshots().is_none() {
            observed.set(true);
            return Some(CancelReason::Cancelled);
        }
        None
    };
    assert_eq!(
        route_stage(
            &mut arena,
            &stage,
            MAX_EDGE_ROUTING_WORK,
            Cancellation::Poll(&cancel),
            |_| {},
            |_| {}
        ),
        Err(Error::Cancelled),
    );
    assert!(observed.get());
    assert_eq!(StageImage::capture(&arena, &stage), before);
}

#[test]
fn source_route_snapshot_observer_is_opt_in_and_disabled_is_allocation_free() {
    let stage = Stage::default();
    let measurement = allocation_counter::measure(|| {
        for _ in 0..1000 {
            stage
                .run(None::<SnapshotCapture>, |observers| {
                    assert!(observers.subgraph_routed.is_some());
                    Ok(false)
                })
                .unwrap();
        }
    });
    assert_eq!(measurement.count_total, 0);
    assert!(stage.snapshots().is_none());

    let mut arena = mutation_graph();
    let root = arena.root();
    let captured = Cell::new(false);
    stage
        .run(
            Some(|_: &GraphArena, _: ViewId, _: RoutedComponent| {
                captured.set(true);
                Ok(Some(Arc::new(5)))
            }),
            |observers| {
                arena.route_source_graph_components(
                    root,
                    SourceGraphRoute {
                        force_reroute: false,
                        previously_completed: false,
                    },
                    Cancellation::None,
                    observers,
                )
            },
        )
        .unwrap();
    assert!(captured.get());
    assert_eq!(stage.snapshots().as_ref().unwrap().len(), 1);
}
