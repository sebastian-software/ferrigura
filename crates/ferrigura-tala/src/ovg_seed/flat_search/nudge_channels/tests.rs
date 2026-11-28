use super::*;
use crate::ovg_seed::flat_search::Appearance;

const PINNED_CHANNEL_CENTER: f64 = 199.999_999_403_953_55;

fn node(x: f64, y: f64) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x,
        y,
        width: 100.0,
        height: 100.0,
    }
}

fn edge(owners: [usize; 2]) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    }
}

fn points(coords: &[[f64; 2]]) -> Vec<Point> {
    coords.iter().map(|&[x, y]| Point { x, y }).collect()
}

fn channel_z() -> ([NodeGeometry; 2], OrdinaryEdge, Vec<Point>) {
    (
        [node(0.0, 0.0), node(300.0, 200.0)],
        edge([0, 1]),
        points(&[[100.0, 50.0], [120.0, 50.0], [120.0, 250.0], [300.0, 250.0]]),
    )
}

fn no_text(_: &[Vec<Point>], _: &mut usize) -> Result<usize, Error> {
    Ok(0)
}

#[test]
fn nudge_channels_balances_four_point_routes_and_preserves_ports() {
    let (nodes, edge, route) = channel_z();
    let mut routes = [route];
    let mut work = usize::MAX;
    nudge_edge_channels(
        &nodes,
        std::slice::from_ref(&edge),
        &mut routes,
        &mut work,
        no_text,
    )
    .unwrap();
    let exact = points(&[
        [100.0, 50.0],
        [PINNED_CHANNEL_CENTER, 50.0],
        [PINNED_CHANNEL_CENTER, 250.0],
        [300.0, 250.0],
    ]);
    assert_eq!(routes[0], exact);
    nudge_edge_channels(
        &nodes,
        std::slice::from_ref(&edge),
        &mut routes,
        &mut work,
        no_text,
    )
    .unwrap();
    assert_eq!(routes[0], exact);
}

#[test]
fn nudge_channels_preserves_nested_node_clearance_when_shortening_routes() {
    for (initial_y, expected_y) in [(179.0, 179.0), (140.0, 160.0)] {
        let nodes = [
            NodeGeometry {
                width: 200.0,
                height: 300.0,
                ..node(0.0, 200.0)
            },
            NodeGeometry {
                width: 50.0,
                height: 50.0,
                ..node(50.0, 300.0)
            },
            NodeGeometry {
                width: 50.0,
                height: 50.0,
                ..node(400.0, 300.0)
            },
            NodeGeometry {
                width: 500.0,
                height: initial_y - 10.0,
                ..node(0.0, 0.0)
            },
        ];
        let edges = [edge([1, 2])];
        let obstacles = RouteObstacles {
            parents: &[None, Some(0), None, None],
            ..RouteObstacles::flat(&nodes, &edges)
        };
        let initial = points(&[
            [75.0, 300.0],
            [75.0, initial_y],
            [425.0, initial_y],
            [425.0, 300.0],
        ]);
        let expected = points(&[
            [75.0, 300.0],
            [75.0, expected_y],
            [425.0, expected_y],
            [425.0, 300.0],
        ]);
        let mut paths = [initial];
        let mut work = usize::MAX;
        nudge_edge_channels_with_obstacles(
            obstacles,
            &mut paths,
            RouteInventory::default(),
            &mut work,
            |_, _| Ok(0),
        )
        .unwrap();
        assert_eq!(paths, [expected]);
    }
}

#[test]
fn nudge_channels_keeps_shared_trunks_and_unrelated_locked_routes() {
    let (nodes, first, route) = channel_z();
    let locked = points(&[[50.0, 50.0], [50.0, 50.0]]);
    let mut routes = [route.clone(), route, locked.clone()];
    let mut work = usize::MAX;
    nudge_edge_channels(
        &nodes,
        &[first, edge([0, 1]), edge([0, 0])],
        &mut routes,
        &mut work,
        no_text,
    )
    .unwrap();
    assert_eq!(routes[0], routes[1]);
    assert_eq!(routes[0][1].x, PINNED_CHANNEL_CENTER);
    assert_eq!(routes[2], locked);
}

#[test]
fn nudge_channels_leaves_unbounded_outer_routes_alone() {
    let (mut nodes, edge, _) = channel_z();
    nodes[1].x = 0.0;
    let initial = [points(&[
        [100.0, 50.0],
        [160.0, 50.0],
        [160.0, 250.0],
        [100.0, 250.0],
    ])];
    let mut routes = initial.clone();
    let mut work = usize::MAX;
    nudge_edge_channels(&nodes, &[edge], &mut routes, &mut work, no_text).unwrap();
    assert_eq!(routes, initial);
}

#[test]
fn channel_proposal_rejects_short_leg_and_new_point_contact() {
    for contact in [false, true] {
        let (nodes, edge, route) = channel_z();
        let x = if contact { 200.0 } else { 105.0 };
        let mut paths = vec![route];
        if contact {
            paths.push(points(&[[200.0, 150.0], [250.0, 150.0]]));
        }
        let mut proposal = Proposal::new();
        proposal.insert(RoutePoint { route: 0, point: 1 }, Point { x, y: 50.0 });
        proposal.insert(RoutePoint { route: 0, point: 2 }, Point { x, y: 250.0 });
        let edges = vec![edge; paths.len()];
        let obstacles = RouteObstacles::flat(&nodes, &edges);
        assert!(!safety::proposal_safe(obstacles, &paths, &proposal, &mut 10_000).unwrap());
    }
}

#[test]
fn live_go_nudge_moves_every_expected_route_in_both_ordinary_components() {
    #[derive(serde::Deserialize)]
    struct Fixture {
        id: usize,
        nodes: Vec<NodeGeometry>,
        edges: Vec<FixtureEdge>,
        before: Vec<Vec<[f64; 2]>>,
        after: Vec<Vec<[f64; 2]>>,
    }
    #[derive(serde::Deserialize)]
    struct FixtureEdge {
        owners: [usize; 2],
        invisible: bool,
    }
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("positioned.json")).unwrap();
    let mut changed = 0;
    for fixture in fixtures {
        let mut routes: Vec<_> = fixture.before.iter().map(|path| points(path)).collect();
        let reference: Vec<_> = fixture.after.iter().map(|path| points(path)).collect();
        changed += routes
            .iter()
            .zip(&reference)
            .filter(|(before, after)| before != after)
            .count();
        let edges: Vec<_> = fixture
            .edges
            .into_iter()
            .map(|fixture| OrdinaryEdge {
                invisible: fixture.invisible,
                ..edge(fixture.owners)
            })
            .collect();
        let mut work = usize::MAX;
        nudge_edge_channels(&fixture.nodes, &edges, &mut routes, &mut work, no_text).unwrap();
        assert_eq!(routes, reference, "fixture {}", fixture.id);
    }
    assert_eq!(changed, 5);
}

#[test]
fn oversized_and_exhausted_optional_nudge_preserve_the_drawing() {
    let (nodes, edge, route) = channel_z();
    let edges = [edge];
    let mut paths = [route.clone()];
    assert_eq!(
        nudge_stage(
            RouteObstacles::flat(&nodes, &edges),
            &mut paths,
            RouteInventory::default(),
            &mut GuardedScan::new(&mut 0, Cancellation::None),
            INSPECTION_LIMIT,
            |_, _| Ok(0)
        ),
        Err(RouteStageFailure::Routing(Error::WorkLimit))
    );
    assert_eq!(paths[0], route);
    assert_eq!(
        nudge_edge_channels(&nodes, &edges, &mut paths, &mut 0, no_text),
        Ok(())
    );
    assert_eq!(paths[0], route);

    let mut oversized = [vec![Point { x: 0.0, y: 0.0 }; ADMISSION_LIMIT + 1]];
    let snapshot = oversized.clone();
    let mut work = 111;
    nudge_edge_channels(&nodes, &edges, &mut oversized, &mut work, no_text).unwrap();
    assert_eq!(oversized, snapshot);
    assert_eq!(work, 111);
}

#[test]
fn nudge_rolls_back_when_the_current_labels_would_become_occluded() {
    let (nodes, edge, route) = channel_z();
    let mut paths = [route.clone()];
    let mut work = usize::MAX;
    nudge_edge_channels(&nodes, &[edge], &mut paths, &mut work, |paths, _| {
        Ok(usize::from(paths[0][1].x > 120.0))
    })
    .unwrap();
    assert_eq!(paths[0], route);
}

#[test]
fn counts_pinned_go_text_occlusions_from_current_positions() {
    let mut nodes = [node(0.0, 0.0), node(200.0, 0.0), node(100.0, -30.0)];
    for node in &mut nodes {
        node.width = 40.0;
        node.height = 40.0;
    }
    let mut edges = [edge([0, 1]), edge([2, 0])];
    let mut paths = [
        points(&[[40.0, 20.0], [200.0, 20.0]]),
        points(&[[120.0, 10.0], [120.0, 35.0], [40.0, 35.0]]),
    ];
    // Go quality.Inspect reports 4, 2, 0 after hiding the other edge
    // and then moving the caption on its retained route position.
    let mut texts = [
        PositionedText {
            owner: TextOwner::Node(0),
            area: Rectangle {
                x: 11.0,
                y: 15.0,
                width: 18.0,
                height: 10.0,
            },
        },
        PositionedText {
            owner: TextOwner::Node(2),
            area: Rectangle {
                x: 101.0,
                y: 15.0,
                width: 38.0,
                height: 10.0,
            },
        },
        PositionedText {
            owner: TextOwner::Edge(0),
            area: Rectangle {
                x: 85.0,
                y: 11.0,
                width: 70.0,
                height: 18.0,
            },
        },
    ];
    let mut work = usize::MAX;
    assert_eq!(
        count_text_occlusions(&nodes, &edges, &paths, &texts, &mut work),
        Ok(4)
    );
    edges[1].invisible = true;
    assert_eq!(
        count_text_occlusions(&nodes, &edges, &paths, &texts, &mut work),
        Ok(2)
    );
    paths[0] = points(&[[40.0, 35.0], [200.0, 35.0]]);
    texts[2].area.y = 26.0;
    assert_eq!(
        count_text_occlusions(&nodes, &edges, &paths, &texts, &mut work),
        Ok(0)
    );
}

#[test]
fn channel_input_admission_exactly_matches_the_go_size_boundary() {
    for count in [ADMISSION_LIMIT, ADMISSION_LIMIT + 1] {
        let oversized = count > ADMISSION_LIMIT;
        assert_eq!(channel_input_is_too_large(count, 0, &[]), oversized);
        assert_eq!(channel_input_is_too_large(0, count, &[]), oversized);
        assert_eq!(
            channel_input_is_too_large(0, 2, &[vec![], vec![Point { x: 0.0, y: 0.0 }; count]]),
            oversized
        );
    }
}

#[test]
fn nudge_restores_routes_on_cancellation_and_work_limit() {
    use std::cell::Cell;

    use crate::limits::CancelReason;

    let (nodes, edge, path) = channel_z();
    let edges = [edge];
    let original = [path];
    let obstacles = RouteObstacles::flat(&nodes, &edges);
    let mutated = Cell::new(false);
    let cancel_after_mutation = || mutated.get().then_some(CancelReason::Cancelled);
    let mut routes = original.clone();
    let allocation = routes[0].as_ptr();
    let result = nudge_stage(
        obstacles,
        &mut routes,
        RouteInventory::default(),
        &mut GuardedScan::new(&mut 50_000_000, Cancellation::Poll(&cancel_after_mutation)),
        INSPECTION_LIMIT,
        |proposed, _| {
            mutated.set(proposed != original);
            Ok(0)
        },
    );
    assert!(mutated.get(), "expected a useful staged nudge");
    assert_eq!(optional_stage(result), Err(Error::Cancelled));
    assert_eq!(routes, original);
    assert_eq!(routes[0].as_ptr(), allocation);

    let result = nudge_stage(
        obstacles,
        &mut routes,
        RouteInventory::default(),
        &mut GuardedScan::new(&mut 1, Cancellation::None),
        INSPECTION_LIMIT,
        |_, _| Ok(0),
    );
    assert_eq!(result, Err(RouteStageFailure::Routing(Error::WorkLimit)));
    assert_eq!(optional_stage(result), Ok(()));
    assert_eq!(routes, original);
    assert_eq!(routes[0].as_ptr(), allocation);

    let result = nudge_stage(
        obstacles,
        &mut routes,
        RouteInventory::default(),
        &mut GuardedScan::new(&mut 50_000_000, Cancellation::None),
        1,
        |_, _| Ok(0),
    );
    assert_eq!(result, Err(RouteStageFailure::Inspection(Error::WorkLimit)));
    assert_eq!(optional_stage(result), Err(Error::WorkLimit));
    assert_eq!(routes, original);
    assert_eq!(routes[0].as_ptr(), allocation);
}

#[test]
fn nudge_oversized_skip_avoids_route_scratch_allocations() {
    for kind in ["nodes", "edges", "points"] {
        let (nodes, connector, path) = channel_z();
        let mut nodes = nodes.to_vec();
        let mut paths = vec![path];
        let mut edges = vec![connector];
        match kind {
            "nodes" => {
                nodes.resize(ADMISSION_LIMIT + 1, node(0.0, 0.0));
            }
            "edges" => {
                edges.resize(ADMISSION_LIMIT + 1, edge([0, 1]));
            }
            "points" => {
                paths[0].resize(ADMISSION_LIMIT + 1, Point { x: 300.0, y: 250.0 });
            }
            _ => unreachable!(),
        }
        let original = paths.clone();
        let allocation = paths[0].as_ptr();
        let measurement = allocation_counter::measure(|| {
            let mut remaining = 1;
            nudge_edge_channels(&nodes, &edges, &mut paths, &mut remaining, no_text).unwrap();
            assert_eq!(remaining, 1);
        });
        assert_eq!(measurement.count_total, 0, "{kind}");
        assert_eq!(paths, original);
        assert_eq!(paths[0].as_ptr(), allocation);
    }
}

#[test]
fn nudge_preserves_admitted_input_errors() {
    let (nodes, connector, route) = channel_z();
    let edges = [connector];
    let original = [route];
    let mut routes = original.clone();
    for (nodes, edges, inventory) in [
        (&nodes[..1], edges.as_slice(), RouteInventory::default()),
        (nodes.as_slice(), &edges[..0], RouteInventory::default()),
        (
            nodes.as_slice(),
            edges.as_slice(),
            RouteInventory {
                tree_nodes: &[true],
                ..RouteInventory::default()
            },
        ),
    ] {
        assert_eq!(
            nudge_edge_channels_with_cancellation(
                NudgeRoutes {
                    nodes,
                    edges,
                    texts: &[],
                    inventory
                },
                &mut routes,
                &mut 1,
                Cancellation::None,
            ),
            Err(Error::InvalidGraph)
        );
        assert_eq!(routes, original);
    }

    for point in [
        original[0][0],
        Point {
            x: f64::INFINITY,
            y: 0.0,
        },
    ] {
        let mut incomplete = [vec![point]];
        assert_eq!(
            nudge_edge_channels(&nodes, &edges, &mut incomplete, &mut 1, no_text),
            Err(Error::InvalidGraph)
        );
        assert_eq!(incomplete, [vec![point]]);
    }
}

#[test]
fn nudge_oversized_skip_checks_cancellation_before_and_after_admission() {
    use std::cell::Cell;

    use crate::limits::CancelReason;

    let (nodes, connector, route) = channel_z();
    let edges = [connector];
    let mut oversized = route;
    oversized.resize(ADMISSION_LIMIT + 1, Point { x: 300.0, y: 250.0 });
    let original = [oversized];
    for at in [1, 2] {
        let mut routes = original.clone();
        let allocation = routes[0].as_ptr();
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() >= at).then_some(CancelReason::Cancelled)
        };
        let mut remaining = 1;
        assert_eq!(
            nudge_edge_channels_with_cancellation(
                NudgeRoutes {
                    nodes: &nodes,
                    edges: &edges,
                    texts: &[],
                    inventory: RouteInventory::default(),
                },
                &mut routes,
                &mut remaining,
                Cancellation::Poll(&cancel),
            ),
            Err(Error::Cancelled)
        );
        assert_eq!(polls.get(), at);
        assert_eq!(remaining, 1);
        assert_eq!(routes, original);
        assert_eq!(routes[0].as_ptr(), allocation);
    }
}

#[test]
fn nudge_declines_corridors_with_uninspected_route_owners() {
    let (nodes, connector, route) = channel_z();
    let edges = [connector];
    let original = [route];
    let incidence = [vec![0, 1], vec![0]];
    for external in [false, true] {
        let mut routes = original.clone();
        nudge_edge_channels_with_cancellation(
            NudgeRoutes {
                nodes: &nodes,
                edges: &edges,
                texts: &[],
                inventory: RouteInventory {
                    node_edges: external.then_some(incidence.as_slice()),
                    ..RouteInventory::default()
                },
            },
            &mut routes,
            &mut 50_000_000,
            Cancellation::None,
        )
        .unwrap();
        if external {
            assert_eq!(routes, original);
        } else {
            assert_eq!(routes[0][1].x, PINNED_CHANNEL_CENTER);
        }
    }
}
