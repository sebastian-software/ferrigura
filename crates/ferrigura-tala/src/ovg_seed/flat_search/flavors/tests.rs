use super::*;

fn node(x: f64, y: f64, size: f64) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x,
        y,
        width: size,
        height: size,
    }
}

#[test]
fn sort_edges_top_down_left_right() {
    let nodes = [
        node(0.0, 0.0, 1.0),
        node(100.0, 0.0, 1.0),
        node(0.0, 100.0, 1.0),
        node(100.0, 100.0, 1.0),
        node(100.0, 200.0, 1.0),
        node(0.0, 200.0, 1.0),
    ];
    let edges = [[1, 2], [0, 3], [4, 3], [0, 2], [1, 3], [5, 2]];
    let mut work = usize::MAX;
    assert_eq!(
        order_routes(
            Flavor::TopDownLeftRight,
            &nodes,
            &edges,
            &HashSet::new(),
            &mut work
        )
        .unwrap(),
        [3, 1, 0, 4, 5, 2],
    );
}

#[test]
fn sort_edges_preserves_distance_ties() {
    let nodes = [node(0.0, 0.0, 10.0), node(100.0, 0.0, 10.0)];
    let edges = [[0, 1], [0, 1]];
    for flavor in [Flavor::ShortestToLongest, Flavor::LongestToShortest] {
        let mut work = usize::MAX;
        assert_eq!(
            order_routes(flavor, &nodes, &edges, &HashSet::new(), &mut work).unwrap(),
            [0, 1],
        );
    }
}

#[test]
fn sort_edges_preserves_cluster_ties() {
    let nodes = [
        node(0.0, 0.0, 10.0),
        node(100.0, 0.0, 10.0),
        node(200.0, 0.0, 10.0),
    ];
    let edges = [[1, 2], [0, 2], [0, 1]];
    let mut work = usize::MAX;
    assert_eq!(
        order_routes(
            Flavor::Default,
            &nodes,
            &edges,
            &HashSet::from([0]),
            &mut work
        )
        .unwrap(),
        [1, 2, 0],
    );
}

#[test]
fn sort_edges_preserves_nan_distance_tie() {
    let nodes = [
        node(f64::NAN, 0.0, 10.0),
        node(0.0, 0.0, 10.0),
        node(100.0, 0.0, 10.0),
    ];
    let edges = [[0, 2], [1, 2]];
    for flavor in [Flavor::ShortestToLongest, Flavor::LongestToShortest] {
        let mut work = usize::MAX;
        assert_eq!(
            order_routes(flavor, &nodes, &edges, &HashSet::new(), &mut work).unwrap(),
            [0, 1],
        );
    }
}

#[test]
fn matches_pinned_go_quick_routes_and_the_weighted_routes_that_follow() {
    use crate::ovg_seed::flat_search::Weights;
    use crate::ovg_seed::rectangular_linked_visibility;

    let nodes = [
        node(0.0, 0.0, 40.0),
        node(70.0, 0.0, 40.0),
        node(0.0, 145.0, 40.0),
    ];
    let pairs = [[0, 1], [0, 1], [0, 2], [1, 2]];
    let edges = pairs.map(|owners| OrdinaryEdge {
        owners,
        arrowheads: [String::from("none"), String::from("triangle")],
        appearance: Appearance::default(),
        invisible: false,
    });
    let graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
    let weights = Weights::from_graph(&nodes, &pairs).unwrap();
    let search = FlatSearch::new(&graph, &nodes, &[None, None, None], weights).unwrap();
    let mut work = usize::MAX;
    let chosen = search
        .route_flavor(Flavor::Default, &[1, 2, 3], &edges, &mut work)
        .unwrap()
        .unwrap();
    let expected: &[&[[f64; 2]]] = &[
        &[[20.0, 20.0], [40.0, 20.0], [70.0, 20.0], [90.0, 20.0]],
        &[[20.0, 20.0], [40.0, 10.0], [70.0, 10.0], [90.0, 20.0]],
        &[[20.0, 20.0], [20.0, 40.0], [20.0, 145.0], [20.0, 165.0]],
        &[
            [90.0, 20.0],
            [80.0, 40.0],
            [80.0, 92.5],
            [80.0, 140.0],
            [80.0, 155.0],
            [40.0, 155.0],
            [20.0, 165.0],
        ],
    ];
    assert_eq!(chosen.routes.len(), expected.len());
    assert_eq!(chosen.cost.to_bits(), 416.056_989_549_952_16_f64.to_bits());
    assert_eq!(
        chosen
            .routes
            .iter()
            .map(|route| route.strategy)
            .collect::<Vec<_>>(),
        [
            RouteStrategy::Quick,
            RouteStrategy::Quick,
            RouteStrategy::Weighted,
            RouteStrategy::Slingshot
        ]
    );
    for (route, points) in chosen.routes.iter().zip(expected) {
        let path: Vec<_> = search
            .raw_route_points(&chosen, &route.route)
            .unwrap()
            .into_iter()
            .map(|point| [point.x, point.y])
            .collect();
        assert_eq!(&path, points);
    }
}

#[test]
fn matches_pinned_go_line_fallback_on_a_disconnected_visibility_graph() {
    use crate::ovg_seed::flat_search::Weights;
    use crate::ovg_seed::rectangular_linked_visibility;

    let pairs = [[0, 1]];
    let edges = pairs.map(|owners| OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    });
    let cases = [
        (
            [200.0, 0.0],
            160.0_f64,
            [[20.0, 20.0], [40.0, 20.0], [200.0, 20.0], [220.0, 20.0]],
        ),
        (
            [21.0, 15.0],
            25.806_975_801_127_88_f64,
            [[20.0, 20.0], [40.0, 34.0], [41.0, 35.0], [41.0, 35.0]],
        ),
    ];
    for ([x, y], cost, expected) in cases {
        let nodes = [node(0.0, 0.0, 40.0), node(x, y, 40.0)];
        let mut graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
        // The reference test removes adjacency after positioning ports.
        graph.links.clear();
        graph.tunnel_link_count = 0;
        let weights = Weights::from_graph(&nodes, &pairs).unwrap();
        let search = FlatSearch::new(&graph, &nodes, &[None, None], weights).unwrap();
        let mut work = usize::MAX;
        let chosen = search
            .route_flavor(Flavor::Default, &[1, 2], &edges, &mut work)
            .unwrap()
            .unwrap();
        assert_eq!(chosen.cost.to_bits(), cost.to_bits());
        let route = &chosen.routes[0];
        assert_eq!(route.strategy, RouteStrategy::Fallback);
        let path: Vec<_> = search
            .raw_route_points(&chosen, &route.route)
            .unwrap()
            .into_iter()
            .map(|point| [point.x, point.y])
            .collect();
        assert_eq!(path, expected);
        let points: Vec<_> = search.route_points_in_input_order(&chosen).unwrap()[0]
            .iter()
            .map(|point| [point.x, point.y])
            .collect();
        assert_eq!(points, expected[1..3]);
    }
}

#[test]
fn matches_pinned_go_workshop_raw_routes_with_loops_and_nearby_nodes() {
    use crate::ovg_seed::{
        flat_search::{FixedLoop, Weights},
        rectangular_linked_visibility_with_nearby,
    };
    use crate::routing::first_positioned_rectangle_loop;
    use serde_json::Value;

    let samples: Vec<Value> = serde_json::from_str(include_str!("workshop-routes.json")).unwrap();
    for sample in samples {
        let input = &sample["input"];
        let active: Vec<NodeGeometry> = serde_json::from_value(input["nodes"].clone()).unwrap();
        let mut nodes: Vec<NodeGeometry> = serde_json::from_value(input["nearby"].clone()).unwrap();
        let offset = nodes.len();
        nodes.extend(active.iter().cloned());
        let edges: Vec<_> = input["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|data| {
                let owners: [usize; 2] = serde_json::from_value(data["owners"].clone()).unwrap();
                OrdinaryEdge {
                    owners: owners.map(|owner| owner + offset),
                    arrowheads: serde_json::from_value(data["arrowheads"].clone()).unwrap(),
                    appearance: Appearance::default(),
                    invisible: false,
                }
            })
            .collect();
        let mut node_ids = vec![0; offset];
        node_ids.extend(
            input["nodeIds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().parse::<i64>().unwrap()),
        );
        let pairs: Vec<_> = edges.iter().map(|edge| edge.owners).collect();
        let local: Vec<_> = pairs
            .iter()
            .map(|owners| owners.map(|owner| owner - offset))
            .collect();
        let labels = vec![None; nodes.len()];
        let weights = Weights::from_graph(&active, &local).unwrap();
        let graph = rectangular_linked_visibility_with_nearby(&nodes, &pairs, offset).unwrap();
        let counts = if edges.len() == 3 {
            [239, 393]
        } else {
            [233, 384]
        };
        assert_eq!([graph.vertices.len(), graph.links.len()], counts);
        let search = FlatSearch::new_with_nearby(&graph, &nodes, offset, &labels, weights).unwrap();
        let fixed_paths: Vec<_> = pairs
            .iter()
            .enumerate()
            .filter(|(_, [from, to])| from == to)
            .map(|(edge, [from, _])| (edge, first_positioned_rectangle_loop(&nodes[*from])))
            .collect();
        let fixed: Vec<_> = fixed_paths
            .iter()
            .map(|(edge, points)| FixedLoop {
                edge: *edge,
                points,
            })
            .collect();

        let mut work = usize::MAX;
        let winning = search
            .select_flavor_with_fixed_loops(&node_ids, &edges, &fixed, &mut work)
            .unwrap()
            .unwrap();
        assert_eq!(winning.flavor, Flavor::ShortestToLongest);
        let selected = search
            .materialize_selected_routes(&winning, &edges, &mut work)
            .unwrap();
        let expected: &[(usize, &[[f64; 2]])] = if edges.len() == 3 {
            &[
                (
                    2,
                    &[
                        [1302.0, 1088.0],
                        [1272.0, 1088.0],
                        [1272.0, 1028.0],
                        [1340.0, 1028.0],
                        [1340.0, 1058.0],
                    ],
                ),
                (1, &[[1152.0, 1118.0], [1302.0, 1118.0]]),
                (0, &[[1152.0, 1098.0], [1302.0, 1098.0]]),
            ]
        } else {
            &[(0, &[[1152.0, 1219.0], [1248.0, 1219.0]])]
        };
        assert_eq!(selected.len(), expected.len());
        for (actual, &(edge, expected)) in selected.iter().zip(expected) {
            assert_eq!(actual.edge, edge);
            assert_eq!(
                actual.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(),
                expected
            );
        }

        for flavor in [
            Flavor::Default,
            Flavor::ShortestToLongest,
            Flavor::LongestToShortest,
        ] {
            let mut work = usize::MAX;
            let rust = search
                .route_flavor_with_fixed_loops(flavor, &node_ids, &edges, &fixed, &mut work)
                .unwrap()
                .unwrap();
            assert_eq!(
                rust.cost,
                sample["cost"].as_f64().unwrap(),
                "weights={weights:?} flavor={flavor:?}"
            );
            let expected_routes = sample["routes"].as_array().unwrap();
            assert_eq!(rust.routes.len(), expected_routes.len());
            for (route, expected) in rust.routes.iter().zip(expected_routes) {
                assert_eq!(route.edge, expected["edge"].as_u64().unwrap() as usize);
                assert_eq!(route.route.cost, expected["cost"].as_f64().unwrap());
                let expected_points: Vec<[f64; 2]> =
                    serde_json::from_value(expected["points"].clone()).unwrap();
                let actual: Vec<_> = search
                    .raw_route_points(&rust, &route.route)
                    .unwrap()
                    .into_iter()
                    .map(|p| [p.x, p.y])
                    .collect();
                assert_eq!(
                    actual, expected_points,
                    "edge {}, flavor {flavor:?}",
                    route.edge
                );
            }
        }
    }
}

#[test]
fn route_search_rejects_an_unaffordable_edge_inventory_before_allocation() {
    use crate::ovg_seed::flat_search::Weights;
    use crate::ovg_seed::rectangular_linked_visibility;

    let nodes = [node(0.0, 0.0, 100.0), node(300.0, 200.0, 100.0)];
    let owners = [[0, 1]];
    let graph = rectangular_linked_visibility(&nodes, &owners).unwrap();
    let search = FlatSearch::new(
        &graph,
        &nodes,
        &[None, None],
        Weights::from_graph(&nodes, &owners).unwrap(),
    )
    .unwrap();
    let edge = OrdinaryEdge {
        owners: [0, 1],
        appearance: Default::default(),
        arrowheads: Default::default(),
        invisible: false,
    };
    let mut remaining = 0;
    let capture = allocation_counter::measure(|| {
        assert!(matches!(
            search.route_flavor(Flavor::Default, &[1, 2], &[edge], &mut remaining),
            Err(Error::WorkLimit)
        ));
    });
    assert_eq!(remaining, 0);
    assert_eq!(capture.count_total, 0);
}

#[test]
fn shared_grid_preserves_every_flavor_preparation_charge() {
    use crate::ovg_seed::flat_search::Weights;
    use crate::ovg_seed::rectangular_linked_visibility;

    for count in [2, 3, 5, 8] {
        let nodes: Vec<_> = (0..count)
            .map(|i| node(f64::from(i) * 200.0, f64::from(i % 3) * 100.0, 60.0))
            .collect();
        let pairs: Vec<_> = (1..nodes.len()).map(|index| [index - 1, index]).collect();
        let graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
        let labels = vec![None; nodes.len()];
        let search = FlatSearch::new(
            &graph,
            &nodes,
            &labels,
            Weights::from_graph(&nodes, &pairs).unwrap(),
        )
        .unwrap();
        let edges: Vec<_> = pairs
            .iter()
            .map(|&owners| OrdinaryEdge {
                owners,
                arrowheads: Default::default(),
                appearance: Appearance::default(),
                invisible: false,
            })
            .collect();
        let ids: Vec<_> = (1..=i64::from(count)).collect();
        let grouped = HashSet::new();
        let input = FlavorInput {
            node_ids: &ids,
            edges: &edges,
            fixed_paths: &[],
            cluster_nodes: &grouped,
        };
        let prepare = |flavor, shared: &mut Option<SharedGrid>, mut limit| {
            let mut aggregate = usize::MAX;
            with_flavor_budget(&mut limit, &mut aggregate, |work| {
                search.prepare_flavor(flavor, input, shared, work)
            })
        };
        let mut shared = None;
        let mut plans = Vec::new();
        for flavor in ORDINARY_FLAVORS {
            let isolated = prepare(flavor, &mut None, usize::MAX).unwrap();
            let prepared = prepare(flavor, &mut shared, isolated.work).unwrap();
            assert_eq!(prepared.order, isolated.order);
            assert_eq!(prepared.work, isolated.work);
            assert!(matches!(
                prepare(flavor, &mut shared, isolated.work - 1),
                Err(FlavorFailure::Local(Error::WorkLimit))
            ));
            plans.push(prepared);
        }
        assert_eq!(Arc::strong_count(&shared.unwrap().grid), 1 + plans.len());
    }
}

#[test]
fn flavor_count_is_bounded_before_preparation_or_generation() {
    let declared = [
        Flavor::ShortestToLongest,
        Flavor::LongestToShortest,
        Flavor::Default,
        Flavor::TopDownLeftRight,
    ];
    let mut work = 100;
    let result = coordinate_flavors(
        &declared,
        50,
        &mut work,
        |_, _| -> Result<(), Error> { panic!("prepared an excessive flavor declaration") },
        |(), _| panic!("ran an excessive flavor declaration"),
    );
    assert_eq!(result, Err(Error::WorkLimit));
    assert_eq!(work, 100);
}

#[test]
fn flavor_coordinator_matches_pinned_fallback_and_aggregate_matrix() {
    // Exercise the production coordinator with the same deterministic workers
    // as the sequential Go scheduler witness.
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for case in 0..4 {
        for per_flavor in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16] {
            for initial in 0..=26 {
                let mut aggregate = initial;
                let index = |flavor| {
                    ORDINARY_FLAVORS
                        .iter()
                        .position(|&known| known == flavor)
                        .unwrap()
                };
                let result = coordinate_flavors(
                    &ORDINARY_FLAVORS,
                    per_flavor,
                    &mut aggregate,
                    |flavor, work| {
                        charge(work, index(flavor) + 1)?;
                        Ok(flavor)
                    },
                    |flavor, work| {
                        let number = index(flavor);
                        let [first, second] = [[2, 3], [3, 2], [1, 7]][number];
                        charge(work, first)?;
                        charge(work, second)?;
                        match (case, number) {
                            (1, 0) | (2, 1 | 2) => return Err(Error::InvalidGraph),
                            (2, 0) | (3, 1) => return Err(Error::UnsupportedGraph),
                            _ => {}
                        }
                        Ok(Some(FlavorRoutes {
                            flavor,
                            cost: [5.0, 1.0, 3.0][number],
                            routes: Vec::new(),
                            detached: Vec::new(),
                            preparation_work: 0,
                            remaining_work: usize::MAX,
                        }))
                    },
                );
                let outcome = match result {
                    Ok(Some(routes)) => u64::try_from(index(routes.flavor)).unwrap() + 1,
                    Err(Error::WorkLimit) => 4,
                    Err(Error::InvalidGraph) => 5,
                    Err(Error::UnsupportedGraph) => 6,
                    other => panic!("unexpected coordinator outcome {other:?}"),
                };
                if per_flavor == 16 && initial == 26 {
                    assert_eq!(outcome, [2, 2, 6, 3][case]);
                }
                for value in [outcome, u64::try_from(initial - aggregate).unwrap()] {
                    digest = (digest ^ value).wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
    }
    assert_eq!(digest, 0x6151_5232_67fb_b9c8);
    if let Ok(expected) = std::env::var("TALA_TEST_FLAVOR_BUDGET_DIGEST") {
        assert_eq!(format!("{digest:016x}"), expected);
    }
}
