// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_scratch_test.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::go_rand::GoRand;
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct LifetimeReceipt {
    trial: usize,
    carved: bool,
    routes: Vec<RouteReceipt>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct RouteReceipt {
    points: Vec<[String; 2]>,
    cost: String,
}

#[test]
fn source_weighted_scratch_release_matches_go() {
    let mut rng = GoRand::new(11);
    let trace = std::env::var_os("TALA_SOURCE_ROUTING_LIFETIME_TRACE").is_some();
    let mut rows = include_str!("routing-lifetime.jsonl").lines();
    for trial in 0..20 {
        let size = 3 + rng.int31n(10);
        let mut graph = random_routing_graph(&mut rng, size);
        let actual = run_router(trial, &mut graph);
        if trace {
            println!(
                "TALA_SOURCE_ROUTING_LIFETIME {}",
                serde_json::to_string(&actual).unwrap()
            );
        }
        let expected: LifetimeReceipt = serde_json::from_str(rows.next().unwrap()).unwrap();
        assert_eq!(actual, expected, "trial {trial}");
    }
    assert!(rows.next().is_none());
}

fn random_routing_graph(rng: &mut GoRand, size: usize) -> GraphArena {
    let mut used = FastHashSet::default();
    let mut records = Vec::with_capacity(size);
    let mut id = 0;
    while records.len() < size {
        id += 1;
        let cell = [rng.int31n(6), rng.int31n(6)];
        if !used.insert(cell) {
            continue;
        }
        let [x, y] = cell.map(|coordinate| coordinate as f64 * 40.0);
        let width = (8 + rng.int31n(3) * 4) as f64;
        let height = (8 + rng.int31n(3) * 4) as f64;
        records.push((id, Point { x, y }, [width, height]));
    }
    let mut edges = Vec::new();
    for _ in 0..size + rng.int31n(size) {
        let from = rng.int31n(size);
        let to = rng.int31n(size);
        if from != to {
            edges.push([from, to]);
        }
    }
    let mut graph = arena(size, &edges);
    graph.containers_mut(graph.root()).clear();
    graph.ordered_graph.roots.clear();
    for (slot, (id, point, size)) in records.into_iter().enumerate() {
        let node = &mut graph.ordered_graph.nodes[slot];
        node.id = id;
        [node.width, node.height] = size;
        graph.node_state[slot].top_left = Some(point);
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.id = 0;
        edge.target_arrow = false;
        edge.min_width = 0.0;
        edge.min_height = 0.0;
    }
    graph
}

fn run_router(trial: usize, arena: &mut GraphArena) -> LifetimeReceipt {
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut ovg_work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let ovg = arena
        .build_source_ovg(view, &[], &mut ovg_work, &mut stage)
        .unwrap();
    let costs = RoutingCosts {
        turn: arena.source_turn_cost(view),
        crossing: arena.source_crossing_cost(view),
        non_center_port: arena.source_non_center_port_cost(view),
    };
    let component = ComponentRouter {
        view,
        ovg: &ovg,
        costs,
        consider_node_labels: false,
    };
    let weighted = WeightedRouter {
        arena,
        view,
        ovg: &ovg,
        costs,
    };
    let edges = &arena.view(view).edges;
    let grid = OnceCell::new();
    let mut work = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
    let (_, mut history) = prepare_router(
        arena,
        view,
        &ovg,
        SourceRouteFlavor::Default,
        &[],
        edges,
        &grid,
        &mut work,
    )
    .unwrap();
    let mut state = WeightedState::default();
    let mut carved = false;
    let mut routes = Vec::new();
    for &edge in edges {
        let (points, cost) = work
            .run_bound(|work| {
                if let Some((path, cost)) = component.quick_route(arena, edge, &history, work)? {
                    return Ok((path.points, cost));
                }
                carved = true;
                let found = weighted
                    .search(edge, [None; 2], 0, &mut state, &mut history, work)?
                    .unwrap();
                Ok((
                    RoutedPath::from_ovg(&ovg, edge, found.vertices)?.points,
                    found.cost,
                ))
            })
            .unwrap();
        routes.push(RouteReceipt {
            points: points
                .into_iter()
                .map(|point| {
                    [
                        format!("{:016x}", point.x.to_bits()),
                        format!("{:016x}", point.y.to_bits()),
                    ]
                })
                .collect(),
            cost: format!("{:016x}", cost.to_bits()),
        });
    }
    drop(state);
    LifetimeReceipt {
        trial,
        carved,
        routes,
    }
}
