// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_resource_test.go.

use serde::{Deserialize, de::DeserializeOwned};

use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexExhaustion {
    points: Vec<Point>,
    point_memberships: Vec<usize>,
    indexed_routes: usize,
    search_used: u64,
    limit: u64,
    used: u64,
    error: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Unpublished {
    points: Vec<Point>,
    search_samples: Vec<u64>,
    error: String,
}

fn receipt<T: DeserializeOwned>(name: &str) -> T {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("search-exhaustion.json")).unwrap();
    let row = rows.into_iter().find(|row| row["name"] == name).unwrap();
    serde_json::from_value(row).unwrap()
}

fn graph(x: f64, y: f64, obstacles: bool) -> GraphArena {
    let mut graph = arena(if obstacles { 27 } else { 2 }, &[[0, 1]]);
    for slot in 0..graph.ordered_graph.nodes.len() {
        let (point, size) = match slot {
            0 => (Point { x: 0.0, y: 0.0 }, 40.0),
            1 => (Point { x, y }, 40.0),
            _ => {
                let row = (slot - 2) / 5;
                let column = (slot - 2) % 5;
                (
                    Point {
                        x: 100.0 + 90.0 * column as f64,
                        y: 60.0 + 70.0 * row as f64,
                    },
                    50.0,
                )
            }
        };
        graph.node_state[slot].top_left = Some(point);
        let node = &mut graph.ordered_graph.nodes[slot];
        node.width = size;
        node.height = size;
    }
    let edge = &mut graph.ordered_graph.edges[0];
    edge.target_arrow = false;
    graph.containers_mut(graph.root()).clear();
    graph
}

#[test]
fn source_route_history_refuses_exhausted_work_only_after_real_point_indexing() {
    let expected: IndexExhaustion = receipt("TestAddRouteWorkLimitStopsAfterRealIndexing");
    let mut arena = graph(100.0, 100.0, false);
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut ovg_work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let ovg = arena
        .build_source_ovg(view, &[], &mut ovg_work, &mut stage)
        .unwrap();
    let grid = OnceCell::new();
    let mut work = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
    let (_, mut history) = prepare_router(
        &arena,
        view,
        &ovg,
        SourceRouteFlavor::Default,
        &[],
        &[],
        &grid,
        &mut work,
    )
    .unwrap();
    let costs = RoutingCosts {
        turn: arena.source_turn_cost(view),
        crossing: arena.source_crossing_cost(view),
        non_center_port: arena.source_non_center_port_cost(view),
    };
    let router = WeightedRouter {
        arena: &arena,
        view,
        ovg: &ovg,
        costs,
    };
    let found = work
        .run_bound(|work| {
            router.search(
                0,
                [None; 2],
                0,
                &mut WeightedState::default(),
                &mut history,
                work,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(work.used(), expected.search_used);
    let route = RoutedPath::from_ovg(&ovg, 0, found.vertices.clone()).unwrap();
    assert_eq!(route.points, expected.points);

    let limit = work.used() + route.points.len() as u64 + 2;
    assert_eq!(limit, expected.limit);
    let mut limited = SearchWork::new(limit, Cancellation::None, None).unwrap();
    // Carry the exact charge of the completed search into the index budget.
    limited.add(usize::try_from(work.used()).unwrap()).unwrap();
    assert_eq!(
        history.add(&arena, route, &mut limited),
        Err(Error::WorkLimit)
    );
    assert_eq!(limited.limit_refused(), Some(RouteLimit::Flavor));
    assert_eq!(limited.used(), expected.used);
    assert!(
        expected
            .error
            .ends_with(&format!("work exceeds limit {limit}"))
    );
    assert_eq!(history.routes.len(), expected.indexed_routes);
    let memberships: Vec<_> = found
        .vertices
        .iter()
        .map(|&vertex| history.routes_at(vertex).len())
        .collect();
    assert_eq!(memberships, expected.point_memberships);
}

#[test]
fn source_route_search_limit_preserves_published_paths_and_backing() {
    let expected: Unpublished = receipt("TestRouteSearchLimitPreservesGraphRoutes");
    let mut arena = graph(600.0, 420.0, true);
    let view = arena.root();
    arena.edge_routes.insert(0, expected.points.clone());
    let backing = arena.edge_routes[&0].as_ptr();
    let capacity = arena.edge_routes[&0].capacity();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut ovg_work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let ovg = arena
        .build_source_ovg(view, &[], &mut ovg_work, &mut stage)
        .unwrap();
    let start = stage.used();
    let failed = route_component(
        &mut arena,
        ComponentRouting {
            view,
            nearby: &[],
            ovg: &ovg,
            search_limit: 5_000,
        },
        Cancellation::None,
        &mut ovg_work,
        &mut stage,
    );
    assert!(matches!(failed, Err(Error::WorkLimit)));
    assert!(!stage.limit_refused());
    assert_eq!(expected.search_samples, [stage.used() - start]);
    assert!(expected.error.ends_with("work exceeds limit 5000"));
    let unchanged = &arena.edge_routes[&0];
    assert_eq!(unchanged, &expected.points);
    assert_eq!(unchanged.as_ptr(), backing);
    assert_eq!(unchanged.capacity(), capacity);
}
