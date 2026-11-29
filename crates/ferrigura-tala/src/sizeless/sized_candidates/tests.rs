// SPDX-License-Identifier: MPL-2.0
// These cases come from internal/placement/sized_optimizer_test.go at the D2 pin.

use super::*;

fn node(id: usize, x: f64, y: f64, size: f64) -> NodeGeometry {
    NodeGeometry {
        id: id.to_string(),
        x,
        y,
        width: size,
        height: size,
    }
}

fn cross() -> Vec<NodeGeometry> {
    [
        (100.0, 0.0),
        (0.0, 100.0),
        (200.0, 100.0),
        (100.0, 200.0),
        (0.0, 0.0),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, (x, y))| node(id + 1, x, y, 50.0))
    .collect()
}

#[test]
fn median_point_uses_the_neighbors_measured_centers() {
    let nodes = cross();
    let median = neighbor_median(
        &nodes[4],
        &nodes,
        &mut [0, 1, 2, 3],
        50.0,
        0.0,
        &mut GoRand::new(1),
        None,
    );
    assert_eq!(median, Point { x: 125.0, y: 125.0 });
}

#[test]
fn sized_median_respects_source_fixed_origin_before_and_after_jitter() {
    let nodes = [
        node(1, 80.0, 120.0, 40.0),
        node(2, 120.0, 120.0, 40.0),
        node(3, 40.0, 40.0, 40.0),
        node(4, 200.0, 200.0, 40.0),
    ];
    let origin = Some(Point { x: 71.0, y: 69.0 });
    let search = CandidateSearch {
        bodies: &nodes,
        index: 1,
        cell: 40.0,
        gaps: &[Spacing::default(); 4],
        source_spacing: &[],
        minimizing_self: true,
        fixed_origin: origin,
    };
    for (seed, expected, next) in [
        (1, Point { x: 97.0, y: 170.0 }, 6_129_484_611_666_145_821),
        (2, Point { x: 71.0, y: 69.0 }, 474_893_212_811_123_542),
        (3, Point { x: 115.0, y: 124.0 }, 8_688_052_675_854_595_469),
        (19, Point { x: 98.0, y: 174.0 }, 6_065_253_122_432_684_137),
    ] {
        let mut rng = GoRand::new(seed);
        let median = neighbor_median(&nodes[1], &nodes, &mut [0, 2], 40.0, 2.0, &mut rng, origin);
        assert_eq!(median, expected, "seed {seed}");
        assert_eq!(rng.int63(), next, "seed {seed}");
    }
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    assert!(
        search
            .occupied(Point { x: 40.0, y: 280.0 }, &mut work)
            .unwrap()
    );
    let points = search
        .placement_points(
            Point { x: 71.0, y: 69.0 },
            3,
            &[0, 1, 2, 3],
            None,
            &mut work,
        )
        .unwrap();
    assert!(!points.is_empty());
    assert!(
        points
            .iter()
            .all(|point| point.x >= 71.0 && point.y >= 69.0)
    );
}

#[test]
fn visits_placements_touching_the_offset_point() {
    let nodes = [node(1, 0.0, 0.0, 10.0)];
    let search = CandidateSearch {
        bodies: &nodes,
        index: 0,
        cell: 2.0,
        gaps: &[Spacing::default()],
        source_spacing: &[],
        minimizing_self: true,
        fixed_origin: None,
    };
    let mut candidates = Vec::new();
    search
        .around(5, 5, |point| {
            candidates.push(point);
            Ok(false)
        })
        .unwrap();
    for at in [0.0, 2.0, 4.0, 6.0, 8.0, 10.0] {
        for (x, y) in [(0.0, at), (10.0, at), (at, 0.0), (at, 10.0)] {
            assert!(candidates.contains(&Point { x, y }));
        }
    }
    assert_eq!(candidates.len(), 36);
}

fn cross_search<'a>(nodes: &'a [NodeGeometry], gaps: &'a [Spacing]) -> CandidateSearch<'a> {
    CandidateSearch {
        bodies: nodes,
        index: 4,
        cell: 50.0,
        gaps: &gaps[..nodes.len()],
        source_spacing: &[],
        minimizing_self: true,
        fixed_origin: None,
    }
}

#[test]
fn finds_the_closest_unoccupied_distance_with_connected_spacing() {
    let mut nodes = cross();
    let mut gaps = [Spacing::default(); 6];
    for spacing in &mut gaps[..4] {
        spacing.edge_count = 1;
    }
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let search = cross_search(&nodes, &gaps);
    for (x, y, distance) in [(0.0, 0.0, 0), (100.0, 100.0, 4), (100.0, 200.0, 3)] {
        assert_eq!(
            search.nearest_distance(Point { x, y }, None, &mut work),
            Ok(distance)
        );
    }
    nodes.push(node(6, 100.0, 100.0, 50.0));
    let search = cross_search(&nodes, &gaps);
    assert_eq!(
        search.nearest_distance(Point { x: 100.0, y: 100.0 }, None, &mut work),
        Ok(4)
    );
}

#[test]
fn finds_the_closest_unoccupied_distance_without_connections() {
    let mut nodes = cross();
    let gaps = [Spacing::default(); 6];
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let search = cross_search(&nodes, &gaps);
    for (x, y, distance) in [(0.0, 0.0, 0), (100.0, 100.0, 0), (100.0, 200.0, 1)] {
        assert_eq!(
            search.nearest_distance(Point { x, y }, None, &mut work),
            Ok(distance)
        );
    }
    nodes.push(node(6, 100.0, 100.0, 50.0));
    let search = cross_search(&nodes, &gaps);
    assert_eq!(
        search.nearest_distance(Point { x: 100.0, y: 100.0 }, None, &mut work),
        Ok(3)
    );
}

#[test]
fn sized_placement_candidates_land_on_the_grid() {
    let nodes = cross();
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let points = cross_search(&nodes, &[Spacing::default(); 5])
        .placement_points(Point { x: 100.0, y: 100.0 }, 1, &[], None, &mut work)
        .unwrap();
    assert_eq!(points.len(), 24);
    assert!(
        points
            .iter()
            .all(|point| point.x % 50.0 == 0.0 && point.y % 50.0 == 0.0)
    );
}

fn positioned_optimizer(
    positions: &[(f64, f64)],
    size: f64,
    edges: &[(usize, usize)],
    cell: f64,
) -> SizedOptimizer {
    let nodes = positions
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| node(i, x, y, size))
        .collect::<Vec<_>>();
    let graph: Graph = serde_json::from_value(serde_json::json!({
        "nodes": nodes.iter().map(|n| serde_json::json!({
            "id": n.id, "isGroup": false, "shape": "rect", "width": n.width, "height": n.height,
            "label": "", "labelWidth": 0, "labelHeight": 0
        })).collect::<Vec<_>>(),
        "edges": edges.iter().enumerate().map(|(i, (source, target))| serde_json::json!({
            "id": i.to_string(), "source": source.to_string(), "target": target.to_string(),
            "sourceArrow": false, "targetArrow": false, "label": "", "labelWidth": 0, "labelHeight": 0
        })).collect::<Vec<_>>()
    })).unwrap();
    let order = (0..nodes.len()).collect::<Vec<_>>();
    let mut optimizer = SizedOptimizer::new(
        &graph,
        1,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
        &[],
        false,
    )
    .unwrap();
    optimizer.state.phase.rng = GoRand::new(1);
    optimizer.state.nodes = nodes;
    optimizer.scorer = EdgeCost::new(&graph, &optimizer.state.nodes, cell, &order).unwrap();
    optimizer.cell = cell;
    optimizer
}

#[test]
fn candidate_search_restores_exact_geometry_after_scoring_stops() {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let mut optimizer = positioned_optimizer(&[(-0.0, 0.0), (300.0, 0.0)], 20.0, &[(0, 1)], 20.0);
    let before = optimizer.state.nodes.clone();
    let point = Point { x: 0.0, y: 200.0 };
    let trial = [point];
    let checks = Cell::new(0);
    let count = || {
        checks.set(checks.get() + 1);
        Ok(())
    };
    assert_eq!(
        optimizer.choose_move_with_checks(
            0,
            &trial,
            false,
            &mut Work::new(u64::MAX),
            None,
            Some(&count)
        ),
        Ok(point)
    );
    let total = checks.get();
    assert_eq!(total, 10);
    for stop in 1..=total {
        let remaining = Cell::new(stop);
        let check = || {
            let available = remaining.get() - 1;
            remaining.set(available);
            if available == 0 {
                Err(Error::Cancelled)
            } else {
                Ok(())
            }
        };
        assert_eq!(
            optimizer.choose_move_with_checks(
                0,
                &trial,
                false,
                &mut Work::new(u64::MAX),
                None,
                Some(&check)
            ),
            Err(Error::Cancelled)
        );
        assert_eq!(optimizer.state.nodes, before);
        assert_eq!(optimizer.state.nodes[0].x.to_bits(), (-0.0_f64).to_bits());
        assert_eq!(remaining.get(), 0);
    }
    let panic = || panic!("scoring observation");
    assert!(
        catch_unwind(AssertUnwindSafe(|| optimizer.choose_move_with_checks(
            0,
            &trial,
            false,
            &mut Work::new(u64::MAX),
            None,
            Some(&panic)
        )))
        .is_err()
    );
    assert_eq!(optimizer.state.nodes, before);
    assert_eq!(optimizer.state.nodes[0].x.to_bits(), (-0.0_f64).to_bits());
    let chosen = optimizer
        .choose_move(0, &trial, false, &mut Work::new(u64::MAX), None)
        .unwrap();
    optimizer.move_to(0, chosen);
    assert_eq!(optimizer.position(0), point);
    assert_eq!(optimizer.state.nodes[0].x.to_bits(), 0.0_f64.to_bits());
}

#[test]
fn best_swap_candidate_respects_adjacent_spacing() {
    let positions = [
        (100.0, 0.0),
        (0.0, 100.0),
        (250.0, 100.0),
        (100.0, 200.0),
        (350.0, 200.0),
    ];
    let edges = [(0, 4), (1, 4), (2, 4), (3, 4)];
    let mut optimizer = positioned_optimizer(&positions, 50.0, &edges, 50.0);
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    assert_eq!(optimizer.best_swap(4, &mut work), Ok(None));
    let mut expanded = positions;
    expanded[4] = (400.0, 100.0);
    let mut optimizer = positioned_optimizer(&expanded, 50.0, &edges, 100.0);
    assert_eq!(optimizer.best_swap(4, &mut work), Ok(Some(2)));
}

#[test]
fn transpose_rejects_the_second_neighbor_when_diagonal() {
    let positions = [(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)];
    let edges = [(0, 1), (0, 2), (1, 3)];
    let mut optimizer = positioned_optimizer(&positions, 10.0, &edges, 10.0);
    let original = optimizer.state.nodes.clone();
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let relative = super::super::sized_cost::Bounds::from(&original[0])
        .direction_relative_to(super::super::sized_cost::Bounds::from(&original[2]));
    assert!(relative.is_some_and(|direction| direction.abs() % 2 == 1));
    assert_eq!(optimizer.transpose(0, &mut work), Ok(false));
    assert_eq!(optimizer.state.nodes, original);
}

#[test]
fn hub_spoke_suppression_restores_exact_incidence_on_cancellation() {
    let mut optimizer = positioned_optimizer(
        &[(0.0, 0.0), (20.0, 0.0), (40.0, 0.0)],
        10.0,
        &[(0, 1), (0, 2)],
        10.0,
    );
    let original = optimizer.adjacency[0].as_ptr();
    let neighbors = |optimizer: &SizedOptimizer| {
        optimizer.adjacency[0]
            .iter()
            .map(|edge| edge.node)
            .collect::<Vec<_>>()
    };
    assert_eq!(neighbors(&optimizer), [1, 2]);
    let result = optimizer.with_spokes_suppressed(0, &[1], |optimizer| {
        assert_eq!(neighbors(optimizer), [2]);
        assert_eq!(optimizer.adjacency[1][0].node, 0);
        Err::<(), _>(Error::Cancelled)
    });
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(optimizer.adjacency[0].as_ptr(), original);
    assert_eq!(neighbors(&optimizer), [1, 2]);
}

#[test]
fn framed_hub_research_preserves_source_costs_through_the_full_sized_phase() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Scope {
        graph: Graph,
        seed: i64,
        obstacle_order: Vec<usize>,
        entity_order: Vec<usize>,
        nears: Vec<Vec<usize>>,
        herds: Vec<Option<HerdSide>>,
        frame_ids: Vec<i64>,
        descendants: Vec<crate::layout_graph::placement_frames::FrameDescendant>,
        abductions: Vec<FrameAbduction>,
        expected: Vec<NodeGeometry>,
    }

    // Pinned Go's mixed rectangle scope, with Peer4's Frame spoke suppressed
    // during pass 122. The eventual result depends on retaining the right
    // endpoint projection and symmetry incidence for its other peers.
    let scope: Scope = serde_json::from_str(include_str!("framed-hub.json")).unwrap();
    let actual = frames::optimize_sized_frames(
        &scope.graph,
        scope.seed,
        PlacementOrder {
            obstacles: &scope.obstacle_order,
            entities: &scope.entity_order,
        },
        &scope.nears,
        &scope.herds,
        frames::FrameScoring {
            ids: &scope.frame_ids,
            abductions: &scope.abductions,
            descendants: &scope.descendants,
        },
        false,
    )
    .unwrap();
    assert_eq!(actual, scope.expected);
}

#[test]
fn source_long_distance_tail_uses_numeric_peer_order_and_charges_ineligible_peers() {
    let mut bodies = [
        node(10, 0.0, 0.0, 50.0),
        node(33, 650.0, 510.0, 100.0),
        node(4, 333.0, 680.0, 40.0),
        node(2, 700.0, 200.0, 50.0),
    ];
    bodies[1].height = 40.0;
    bodies[2].height = 100.0;
    bodies[3].height = 20.0;
    let search = CandidateSearch {
        bodies: &bodies,
        index: 0,
        cell: 100.0,
        gaps: &[Spacing::default(); 4],
        source_spacing: &[],
        minimizing_self: false,
        fixed_origin: None,
    };
    let median = Point { x: 100.0, y: 100.0 };
    let ranks = [2, 3, 1, 0];
    let mut base_work = Work::new(100);
    let base = search
        .placement_points(median, 0, &ranks, Some(&[]), &mut base_work)
        .unwrap();
    let mut tail_work = Work::new(100);
    let actual = search
        .placement_points(
            median,
            0,
            &ranks,
            Some(&[(1, [600, 0]), (2, [0, 700]), (3, [10, 0])]),
            &mut tail_work,
        )
        .unwrap();
    assert!(actual.starts_with(&base));
    assert_eq!(tail_work.0.used() - base_work.0.used(), 16);
    assert_eq!(
        &actual[base.len()..],
        &[
            Point {
                x: 300.0,
                y: -100.0
            },
            Point {
                x: 300.0,
                y: 1500.0
            },
            Point { x: 0.0, y: 500.0 },
            Point {
                x: 1400.0,
                y: 500.0
            },
        ]
    );
}
