mod atomicity;

use super::*;
use crate::layout_graph::Appearance;
use crate::ovg_seed::flat_search::Weights;
use crate::ovg_seed::rectangular_linked_visibility;

fn node(x: f64, y: f64, width: f64, height: f64) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x,
        y,
        width,
        height,
    }
}

fn edge(owners: [usize; 2], directed: bool) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: [
            String::new(),
            if directed {
                String::from("triangle")
            } else {
                String::new()
            },
        ],
        appearance: Appearance::default(),
        invisible: false,
    }
}

fn solve(
    nodes: &[NodeGeometry],
    candidate: &OrdinaryEdge,
    existing: &[ExistingLine<'_>],
) -> Option<StraightRoute> {
    let mut pairs = vec![candidate.owners];
    pairs.extend(existing.iter().map(|line| line.edge.owners));
    let graph = rectangular_linked_visibility(nodes, &pairs).unwrap();
    let weights = Weights::from_graph(nodes, &pairs).unwrap();
    let labels = vec![None; nodes.len()];
    let mut work = usize::MAX;
    FlatSearch::new(&graph, nodes, &labels, weights)
        .unwrap()
        .straight_line(candidate, existing, &mut work)
        .unwrap()
}

#[test]
fn route_line_returns_ports() {
    let nodes = [node(0.0, 0.0, 40.0, 40.0), node(200.0, 0.0, 40.0, 40.0)];
    let route = solve(&nodes, &edge([0, 1], false), &[]).unwrap();
    assert_eq!(
        route.ports,
        [Point { x: 40.0, y: 20.0 }, Point { x: 200.0, y: 20.0 }]
    );
    assert_eq!(route.cost, 160.0);
}

#[test]
fn route_line_ignores_non_overlapping_edges_when_checking_shared_routes() {
    let nodes = [
        node(0.0, 0.0, 100.0, 100.0),
        node(300.0, 0.0, 100.0, 100.0),
        node(200.0, 300.0, 100.0, 100.0),
        node(0.0, 500.0, 100.0, 100.0),
        node(300.0, 500.0, 100.0, 100.0),
    ];
    let candidate = edge([0, 1], true);
    let shared = edge([0, 2], true);
    let unrelated = edge([3, 4], false);
    let existing = [
        ExistingLine {
            edge: &shared,
            points: &[
                Point { x: 100.0, y: 50.0 },
                Point { x: 250.0, y: 50.0 },
                Point { x: 250.0, y: 300.0 },
            ],
        },
        ExistingLine {
            edge: &unrelated,
            points: &[Point { x: 100.0, y: 550.0 }, Point { x: 300.0, y: 550.0 }],
        },
    ];
    let route = solve(&nodes, &candidate, &existing).unwrap();
    assert_eq!(
        route.ports,
        [Point { x: 100.0, y: 50.0 }, Point { x: 300.0, y: 50.0 }]
    );
    assert_eq!(route.cost, 200.0);
}

#[test]
fn directly_facing_ports_can_all_be_obstructed() {
    let nodes = [
        node(0.0, 0.0, 40.0, 40.0),
        node(70.0, 0.0, 40.0, 40.0),
        node(45.0, -20.0, 20.0, 80.0),
    ];
    assert!(solve(&nodes, &edge([0, 1], false), &[]).is_none());
}

#[test]
fn straight_edges_fallback_commits_successful_replacement_and_publishes_atomically() {
    let nodes = [
        node(0.0, 0.0, 40.0, 40.0),
        node(200.0, 0.0, 40.0, 40.0),
        node(0.0, 300.0, 40.0, 40.0),
        node(200.0, 300.0, 40.0, 40.0),
    ];
    let pairs = [[0, 1], [2, 3]];
    let edges = pairs.map(|pair| edge(pair, false));
    let graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
    let weights = Weights::from_graph(&nodes, &pairs).unwrap();
    let search = FlatSearch::new(&graph, &nodes, &[None; 4], weights).unwrap();
    let original = [0.0, 300.0].map(|y| {
        vec![
            Point {
                x: 40.0,
                y: y + 20.0,
            },
            Point {
                x: 40.0,
                y: y + 100.0,
            },
            Point {
                x: 200.0,
                y: y + 100.0,
            },
            Point {
                x: 200.0,
                y: y + 20.0,
            },
        ]
    });
    let mut paths = original.clone();
    let start = 100_000;
    let mut work = start;
    search
        .straight_edges_fallback(&edges, &mut paths, &mut work)
        .unwrap();
    for (path, old) in paths.iter().zip(&original) {
        assert_eq!(path.as_slice(), [old[0], old[3]]);
    }
    assert!(search.weights.non_center_port > 0.0);
    let mut unrestricted = original.clone();
    let mut unrestricted_work = usize::MAX;
    search
        .straight_edges_fallback(&edges, &mut unrestricted, &mut unrestricted_work)
        .unwrap();
    assert_eq!(paths, unrestricted);
    // Either endpoint's membership guards the edge. An ordinary edge in
    // the same pass still takes its cheaper straight alternative.
    for protected in [[Some(0), None, None, None], [None, Some(0), None, None]] {
        let mut grouped = original.clone();
        search
            .straight_edges_fallback_except(
                &edges,
                &mut grouped,
                &[],
                &protected,
                &mut unrestricted_work,
            )
            .unwrap();
        assert_eq!(grouped, [original[0].clone(), unrestricted[1].clone()]);
    }
    let consumed = start - work;
    assert!(consumed > 0);
    for mut limit in [0, consumed / 2, consumed - 1] {
        let mut paths = original.clone();
        assert_eq!(
            search.straight_edges_fallback(&edges, &mut paths, &mut limit),
            Err(Error::WorkLimit)
        );
        assert_eq!(paths, original);
    }
}

#[test]
fn straight_edge_fallback_preserves_candidate_rejection() {
    let nodes = [node(0.0, 0.0, 40.0, 40.0), node(0.0, 0.0, 40.0, 40.0)];
    let pairs = [[0, 1]];
    let edges = pairs.map(|pair| edge(pair, false));
    let graph = rectangular_linked_visibility(&nodes, &pairs).unwrap();
    let weights = Weights::from_graph(&nodes, &pairs).unwrap();
    let search = FlatSearch::new(&graph, &nodes, &[None; 2], weights).unwrap();
    let original = [vec![Point { x: 0.0, y: 20.0 }, Point { x: 40.0, y: 20.0 }]];
    let mut paths = original.clone();
    let mut work = usize::MAX;
    assert_eq!(
        search.straight_line(&edges[0], &[], &mut work).unwrap(),
        None
    );
    search
        .straight_edges_fallback(&edges, &mut paths, &mut work)
        .unwrap();
    assert_eq!(paths, original);
}

#[test]
fn estimates_non_shared_crossings_with_fixed_width_count_and_exact_work() {
    let first = [Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 10.0 }];
    let second = [Point { x: 0.0, y: 10.0 }, Point { x: 10.0, y: 0.0 }];
    assert!(non_shared_crossing(&first, &second));
    let current = edge([0, 1], false);
    let other = edge([2, 3], false);
    let inventory = [
        ExistingLine {
            edge: &current,
            points: &first,
        },
        ExistingLine {
            edge: &other,
            points: &second,
        },
    ];
    let expected = euclidean(first[0], first[1]) + CROSSING_MULTIPLIER;
    let mut work = usize::MAX;
    assert_eq!(
        estimated_route_cost(&first, scan_routes(&inventory, Some(0)), &mut work),
        Ok(expected)
    );
    let mut work = 4;
    assert_eq!(
        estimated_route_cost(&first, scan_routes(&inventory, Some(0)), &mut work),
        Ok(expected)
    );
    assert_eq!(work, 0);
    let mut work = 3;
    assert_eq!(
        estimated_route_cost(&first, scan_routes(&inventory, Some(0)), &mut work),
        Err(Error::WorkLimit)
    );
}

#[test]
fn route_cost_charges_inventory_entries_without_segments() {
    let other = edge([0, 1], false);
    let inventory: Vec<_> = (0..1000)
        .map(|_| ExistingLine {
            edge: &other,
            points: &[],
        })
        .collect();
    let mut work = 10;
    assert_eq!(
        estimated_route_cost(&[], scan_routes(&inventory, None), &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(work, 0);
    let mut work = 1000;
    assert_eq!(
        estimated_route_cost(&[], scan_routes(&inventory, None), &mut work),
        Ok(0.0)
    );
    assert_eq!(work, 0);
}

#[test]
fn distinguishes_sharp_border_angles_in_both_travel_directions() {
    let point = |x, y| Point { x, y };
    assert!(!sharp_angle(
        point(0.0, 0.0),
        point(20.0, 20.0),
        Orientation::Right
    ));
    assert!(sharp_angle(
        point(0.0, 10.0),
        point(20.0, 0.0),
        Orientation::Top
    ));
    assert!(sharp_angle(
        point(20.0, 10.0),
        point(0.0, 0.0),
        Orientation::Top
    ));
}
