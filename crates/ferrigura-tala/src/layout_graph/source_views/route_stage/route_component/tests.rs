// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::layout_graph::source_trees::preprocess_trees;
use crate::layout_graph::source_views::{EdgeEndpointLabels, tests::arena};
use serde_json::json;

mod candidate_budget;
mod constructor;
mod nested_budget;
mod routing_lifetime;
mod search_exhaustion;
mod visibility;

fn annotated_tree() -> GraphArena {
    let mut arena = arena(4, &[[0, 1], [0, 2], [0, 3]]);
    let bodies = [
        [180.0, 0.0, 100.0, 100.0],
        [0.0, 200.0, 80.0, 60.0],
        [180.0, 200.0, 80.0, 60.0],
        [360.0, 200.0, 80.0, 60.0],
    ];
    let view = arena.root();
    for (slot, [x, y, width, height]) in bodies.into_iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point { x, y });
        let node = &mut arena.ordered_graph.nodes[slot];
        [node.width, node.height] = [width, height];
    }
    for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.id = slot as i64 + 101;
        arena
            .edge_arrowheads
            .insert(slot, [String::new(), "triangle".to_owned()]);
        arena.edge_endpoint_labels.insert(
            slot,
            EdgeEndpointLabels::from_authored(
                [Some([42.0, 16.0]), None],
                None,
                [Some("Status"), None],
            ),
        );
    }
    arena.containers_mut(view).insert(None, vec![0, 1, 2, 3]);
    preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    arena
        .place_source_trees(view, None, Cancellation::None)
        .unwrap();
    arena
}

fn route(
    arena: &mut GraphArena,
    search_limit: u64,
    stage_limit: u64,
) -> (Result<ComponentRouteSelection, Error>, u64) {
    let view = arena.root();
    let mut aggregate = SourceRouteGuard::new(Cancellation::None, stage_limit).unwrap();
    let mut ovg_work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &aggregate).unwrap();
    let result = arena.build_source_ovg(view, &[], &mut ovg_work, &mut aggregate);
    let routed = result.and_then(|ovg| {
        route_component(
            arena,
            ComponentRouting {
                view,
                nearby: &[],
                ovg: &ovg,
                search_limit,
            },
            Cancellation::None,
            &mut ovg_work,
            &mut aggregate,
        )
    });
    (routed, aggregate.used())
}

#[test]
fn source_annotated_tree_keeps_ready_routes_when_alternates_exhaust() {
    let mut arena = annotated_tree();
    let (result, used) = route(&mut arena, 5_000, MAX_EDGE_ROUTING_WORK);
    let selection = result.unwrap();
    assert_eq!(selection.flavor, None);
    assert_eq!(selection.distance, None);
    assert_eq!(selection.ports.len(), 3);
    assert!((0..3).all(|slot| arena.edge_routes[&slot].len() >= 2));
    if std::env::var_os("TALA_SOURCE_ANNOTATED_TREE_TRACE").is_some() {
        let placements: Vec<_> = arena.node_state[..4]
            .iter()
            .map(|state| state.top_left)
            .collect();
        let points: Vec<_> = (0..3).map(|edge| &arena.edge_routes[&edge]).collect();
        println!(
            "TALA_SOURCE_ANNOTATED_TREE {}",
            json!({
                "used": used, "placements": placements, "points": points,
                "ports": selection.ports, "flavor": "", "distance": null,
            })
        );
    }
    arena.edge_routes.clear();
    let (result, _) = route(&mut arena, 5_000, used - 1);
    assert_eq!(result.err(), Some(Error::WorkLimit));
    assert!(arena.edge_routes.is_empty());
}

fn quick_route_fixture(target: Point, blocker: bool, cancel: bool) -> (bool, Option<Error>, u64) {
    use crate::layout_graph::source_views::route_stage::graph::MAX_EDGE_ROUTING_WORK;
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let mut arena = arena(if blocker { 3 } else { 2 }, &[[0, 1]]);
    arena.node_state[1].top_left = Some(target);
    for body in arena.ordered_graph.nodes.iter_mut().take(2) {
        (body.width, body.height) = (40.0, 40.0);
    }
    if blocker {
        arena.node_state[2].top_left = Some(Point { x: 45.0, y: -20.0 });
        let body = &mut arena.ordered_graph.nodes[2];
        (body.width, body.height) = (20.0, 80.0);
    }
    arena.ordered_graph.edges[0].target_arrow = false;
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, MAX_EDGE_ROUTING_WORK).unwrap();
    let mut build =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let ovg = arena
        .build_source_ovg(view, &[], &mut build, &mut stage)
        .unwrap();
    let grid = OnceCell::new();
    let mut setup = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
    let (_, history) = prepare_router(
        &arena,
        view,
        &ovg,
        SourceRouteFlavor::Default,
        &[],
        &[0],
        &grid,
        &mut setup,
    )
    .unwrap();
    let router = ComponentRouter {
        view,
        ovg: &ovg,
        costs: RoutingCosts::default(),
        consider_node_labels: false,
    };
    let [from, to] = [0, 1].map(|node| arena.node_box(node).unwrap().unwrap());
    let orientation = Orientation::between_boxes(from, to);
    if blocker {
        let distance = to.x - from.right();
        assert!(orientation.diagonal().is_none() && distance > 20.0 && distance < 42.0);
    }
    let turn_off = Cell::new(false);
    let stop = || turn_off.get().then_some(CancelReason::Cancelled);
    let mut work = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::Poll(&stop), None).unwrap();
    turn_off.set(cancel);
    let result = router.quick_route(&arena, 0, &history, &mut work);
    let used = work.used();
    match result {
        Ok(route) => (route.is_some(), None, used),
        Err(error) => (false, Some(error), used),
    }
}

#[test]
fn source_quick_route_reports_ordinary_miss_and_context_cancellation() {
    let target = Point { x: 100.0, y: 100.0 };
    assert_eq!(quick_route_fixture(target, false, false), (false, None, 0));
    assert_eq!(
        quick_route_fixture(target, false, true),
        (false, Some(Error::Cancelled), 0)
    );
}

#[test]
fn source_quick_route_returns_an_ordinary_fallback_for_a_blocked_cardinal_pair() {
    assert_eq!(
        quick_route_fixture(Point { x: 70.0, y: 0.0 }, true, false),
        (false, None, 49)
    );
}

#[test]
fn source_route_edges_cancellation_joins_all_flavor_workers() {
    use crate::limits::CancelReason;

    let arena = arena(0, &[]);
    let ovg = SourceOvg::new(Vec::new());
    let grid = Grid::from_source_segments(Vec::new(), &mut 100_usize).unwrap();
    let router = ComponentRouter {
        view: arena.root(),
        ovg: &ovg,
        costs: RoutingCosts::default(),
        consider_node_labels: false,
    };
    for _ in 0..50 {
        let routers = arena
            .source_route_flavors(arena.root())
            .iter()
            .map(|&flavor| {
                let work =
                    SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
                (
                    flavor,
                    PreparedRouter {
                        ordered: Vec::new(),
                        history: RoutingHistory::new(&ovg, &grid),
                        progress: work.progress(),
                    },
                )
            })
            .collect();
        let cancelled = || Some(CancelReason::Cancelled);
        assert!(matches!(
            router.run_flavors(&arena, routers, Cancellation::Signal(&cancelled), None),
            Err(Error::Cancelled),
        ));
    }
}
