// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_scopes_test.go.

use serde::Deserialize;

use super::*;

#[derive(Deserialize)]
struct Witness {
    counters: [u64; 4],
    routes: [Vec<Point>; 2],
    costs: [f64; 2],
}

#[test]
fn exact_ovg_candidate_budget_preserves_complete_obstacle_detours() {
    let case: Witness = serde_json::from_str(include_str!("exact-candidates.json")).unwrap();
    let mut edges = vec![[0, 1]];
    edges.extend((3..19).map(|target| [1, target]));
    let mut arena = arena(19, &edges);
    let view = arena.root();
    arena.containers_mut(view).clear();
    for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        let [x, y, width, height] = match slot {
            0 => [0.0, 0.0, 40.0, 40.0],
            1 => [400.0, 0.0, 40.0, 40.0],
            2 => [160.0, -50.0, 80.0, 140.0],
            _ => {
                let index = (slot - 3) as f64;
                [550.0 + 90.0 * index, 250.0 + 100.0 * index, 40.0, 40.0]
            }
        };
        arena.node_state[slot].top_left = Some(Point { x, y });
        [node.width, node.height] = [width, height];
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
    let costs = RoutingCosts {
        turn: arena.source_turn_cost(view),
        crossing: arena.source_crossing_cost(view),
        non_center_port: arena.source_non_center_port_cost(view),
    };
    let exact = case.counters[0];
    for (trial, limit) in [OvgBuildLimits::default().candidates, exact]
        .into_iter()
        .enumerate()
    {
        let limits = OvgBuildLimits {
            candidates: limit,
            ..OvgBuildLimits::default()
        };
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut build = SourceOvgBuild::without_stage(Cancellation::None, limits).unwrap();
        let ovg = arena
            .build_source_ovg(view, &[], &mut build, &mut stage)
            .unwrap();
        assert_eq!(build.usage(), case.counters);
        let mut search = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
        let grid = OnceCell::new();
        let (_, mut history) = prepare_router(
            &arena,
            view,
            &ovg,
            SourceRouteFlavor::Default,
            &[],
            &[],
            &grid,
            &mut search,
        )
        .unwrap();
        let router = WeightedRouter {
            arena: &arena,
            view,
            ovg: &ovg,
            costs,
        };
        let path = search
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
        assert!(path.vertices.len() >= 4);
        assert_eq!(path.vertices.first(), Some(&ovg.centers[&0]));
        assert_eq!(path.vertices.last(), Some(&ovg.centers[&1]));
        let points: Vec<_> = path
            .vertices
            .iter()
            .map(|&slot| ovg.vertices[slot].point)
            .collect();
        assert_eq!(points, case.routes[trial]);
        assert_eq!(path.cost.to_bits(), case.costs[trial].to_bits());
        for pair in points.windows(2) {
            assert!(
                !arena
                    .source_node_passes_through(2, pair[0], pair[1])
                    .unwrap()
            );
        }
    }
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let limits = OvgBuildLimits {
        candidates: exact - 1,
        ..OvgBuildLimits::default()
    };
    let mut build = SourceOvgBuild::without_stage(Cancellation::None, limits).unwrap();
    assert!(matches!(
        arena.build_source_ovg(view, &[], &mut build, &mut stage),
        Err(Error::WorkLimit)
    ));
    assert_eq!(build.usage()[0], 0);
}
