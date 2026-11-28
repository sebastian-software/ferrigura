// SPDX-License-Identifier: MPL-2.0
// The placement point and swap tests come from
// internal/placement/sizeless_optimizer_test.go in the pinned D2 source.

use serde::Deserialize;

use super::*;
use crate::limits::Cancellation;
use crate::{NodeGeometry, Point};
use sized_candidates::{SizedCandidates, SizedEdgeCosts};

mod occupancy;

const OCCUPIED: [Cell; 5] = [(1, 0), (0, 1), (1, 2), (2, 1), (0, 0)];

fn occupied(cells: &[Cell]) -> HashMap<Cell, usize> {
    cells
        .iter()
        .copied()
        .enumerate()
        .map(|(i, cell)| (cell, i))
        .collect()
}

#[test]
fn finds_closest_unoccupied_distance() {
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let mut nodes = occupied(&OCCUPIED);
    assert_eq!(nearest_distance((2, 2), &nodes, &mut work), Ok(0));
    assert_eq!(nearest_distance((1, 2), &nodes, &mut work), Ok(1));
    nodes.remove(&(0, 0));
    nodes.insert((1, 1), 4);
    assert_eq!(nearest_distance((1, 1), &nodes, &mut work), Ok(2));
}

#[test]
fn generates_unoccupied_placement_points() {
    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    let nodes = occupied(&OCCUPIED);
    let distance = nearest_distance((2, 2), &nodes, &mut work).unwrap();
    assert_eq!(
        placement_points((2, 2), distance, &nodes, &mut work).unwrap(),
        [(3, 2), (2, 2), (2, 3)],
    );
}

#[test]
fn finds_optimizable_swaps_in_go_order() {
    let nodes = occupied(&OCCUPIED);
    let mut movable = [true; 5];
    for (index, expected) in [&[4][..], &[4], &[], &[], &[1, 0]].into_iter().enumerate() {
        assert_eq!(swap_candidates(OCCUPIED[index], &movable, &nodes), expected);
    }
    movable[0] = false;
    assert_eq!(swap_candidates(OCCUPIED[4], &movable, &nodes), [1]);
}

#[derive(Deserialize)]
struct InitializerFixture {
    graph: Graph,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObservatoryFixture {
    edge_labels: Vec<EdgeLabel>,
    obstacle_order: Vec<usize>,
    entity_order: Vec<usize>,
    seeds: Vec<ExpectedPlacement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EdgeLabel {
    id: String,
    label: String,
    label_width: f64,
    label_height: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExpectedPlacement {
    seed: i64,
    first_pass: Grid,
    full_phase: Grid,
    sized_transition: Vec<NodeGeometry>,
    first_sized_candidates: SizedCandidates,
    first_sized_edge_costs: SizedEdgeCosts,
    first_sized_move: Point,
    first_sized_pass: Vec<NodeGeometry>,
    first_sized_compaction: Vec<NodeGeometry>,
    sized_phase: Vec<NodeGeometry>,
    directed_component: Vec<NodeGeometry>,
    placed_component: Vec<NodeGeometry>,
    routing_bodies: Vec<NodeGeometry>,
}

#[test]
fn seeded_observatory_placement_matches_the_go_stages() {
    let source: Vec<InitializerFixture> =
        serde_json::from_str(include_str!("../initialize/fixtures.json")).unwrap();
    let mut graph = source
        .into_iter()
        .find(|fixture| fixture.name == "Cyclic observatory services")
        .unwrap()
        .graph;
    let fixture: ObservatoryFixture =
        serde_json::from_str(include_str!("observatory.json")).unwrap();
    assert_eq!(graph.edges.len(), fixture.edge_labels.len());
    for (edge, label) in graph.edges.iter_mut().zip(fixture.edge_labels) {
        assert_eq!(edge.id, label.id);
        edge.label = label.label;
        edge.label_width = label.label_width;
        edge.label_height = label.label_height;
    }
    let order = PlacementOrder {
        obstacles: &fixture.obstacle_order,
        entities: &fixture.entity_order,
    };
    for expected in fixture.seeds {
        let seed = expected.seed;
        assert_eq!(
            first_pass(&graph, seed),
            Ok(expected.first_pass),
            "first pass, seed {seed}"
        );
        assert_eq!(
            optimize_phase(&graph, seed, order.entities),
            Ok(expected.full_phase),
            "phase, seed {seed}"
        );
        assert_eq!(
            transition_to_sized(&graph, seed, order.entities),
            Ok(expected.sized_transition),
            "sized transition, seed {seed}"
        );
        assert_eq!(
            first_sized_candidates(&graph, seed, order),
            Ok(expected.first_sized_candidates),
            "first sized candidates, seed {seed}"
        );
        let scores = first_sized_edge_costs(&graph, seed, order).unwrap();
        let expected_scores = expected.first_sized_edge_costs;
        assert_eq!(scores.node, expected_scores.node);
        assert_eq!(scores.symmetry, expected_scores.symmetry);
        assert_cost_equal(scores.turn_cost, expected_scores.turn_cost);
        assert_eq!(scores.edge_costs.len(), expected_scores.edge_costs.len());
        for (actual, expected) in scores
            .edge_costs
            .into_iter()
            .zip(expected_scores.edge_costs)
        {
            match (actual, expected) {
                (Some(actual), Some(expected)) => assert_cost_equal(actual, expected),
                (None, None) => {}
                _ => panic!("candidate accessibility changed, seed {seed}"),
            }
        }
        assert_eq!(
            first_sized_move(&graph, seed, order),
            Ok(expected.first_sized_move),
            "first sized move, seed {seed}"
        );
        assert_eq!(
            first_sized_pass(&graph, seed, order),
            Ok(expected.first_sized_pass),
            "first sized pass, seed {seed}"
        );
        assert_eq!(
            first_sized_compaction(&graph, seed, order),
            Ok(expected.first_sized_compaction),
            "first sized compaction, seed {seed}"
        );
        let mut bodies = optimize_sized_phase(&graph, seed, order).unwrap();
        assert_eq!(bodies, expected.sized_phase, "sized phase, seed {seed}");
        direct_flat_component(&graph, &mut bodies).unwrap();
        assert_eq!(
            bodies, expected.directed_component,
            "directed component, seed {seed}"
        );
        let placed = place_flat_component(&graph, seed, order).unwrap();
        assert_eq!(
            placed, expected.placed_component,
            "placed component, seed {seed}"
        );
        assert_eq!(
            refine_flat_component(&graph, &placed, order),
            Ok(expected.routing_bodies),
            "refined routing bodies, seed {seed}"
        );
    }
}

fn assert_cost_equal(actual: f64, expected: f64) {
    // Go and Rust can round the last bits of an otherwise equivalent score
    // differently. Placement compares scores at 0.0001.
    let tolerance = 4.0 * f64::EPSILON * actual.abs().max(expected.abs()).max(1.0);
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} vs {expected}"
    );
}

pub(super) fn simple_optimizer_graph() -> Graph {
    let nodes = ["1", "2", "3"]
        .into_iter()
        .map(|id| crate::Node {
            id: id.to_owned(),
            parent_id: None,
            direction: None,
            is_group: false,
            shape: "rectangle".to_owned(),
            width: 50.0,
            height: 50.0,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    let edges = [("1", "2"), ("2", "3")]
        .into_iter()
        .map(|(from, to)| crate::Edge {
            id: format!("{from}-{to}"),
            source: from.to_owned(),
            target: to.to_owned(),
            source_arrow: false,
            target_arrow: false,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        })
        .collect();
    Graph {
        direction: None,
        nodes,
        edges,
    }
}

#[test]
fn successful_sizeless_passes_remain_deterministic() {
    let results = std::array::from_fn::<_, 2, _>(|_| run_seed_seven_sizeless_pass());
    assert_eq!(results[0], results[1]);
    assert_eq!(results[0], [(3, 2), (3, 1), (4, 1)]);
}

fn run_seed_seven_sizeless_pass() -> [Cell; 3] {
    let graph = simple_optimizer_graph();
    let adjacency = placement_adjacency(&graph).unwrap();
    let cost = simple_grid_cost(&graph, &adjacency);
    let mut positions = [(0, 0), (2, 0), (4, 1)];
    let mut optimizer = SizelessOptimizer::new(cost, &positions);
    optimizer
        .pass(&mut positions, 0.0, &mut GoRand::new(7))
        .unwrap();
    positions
}

fn simple_grid_cost<'a>(graph: &'a Graph, adjacency: &'a [Vec<Neighbor>]) -> GridCost<'a> {
    GridCost {
        adjacency,
        nears: &[],
        common_uncles: &[],
        measured: &graph.nodes,
        directions: GridDirections {
            authored: None,
            vessels: &[],
        },
        penalize_direction: true,
    }
}

#[test]
fn sizeless_low_work_limit_preserves_exact_bodies_and_occupancy() {
    let graph = simple_optimizer_graph();
    let adjacency = placement_adjacency(&graph).unwrap();
    let mut positions = [(0, 0), (2, 0), (4, 1)];
    let original = positions;
    let original_address = positions.as_ptr();
    let mut optimizer = SizelessOptimizer::new(simple_grid_cost(&graph, &adjacency), &positions);
    let occupied_ref = std::ptr::from_ref(&optimizer.occupied);
    let stored_key = std::ptr::from_ref(optimizer.occupied.get_key_value(&(0, 0)).unwrap().0);
    let occupied = optimizer.occupied.clone();
    let result = optimizer.pass_with_limit(
        &mut positions,
        0.0,
        &mut GoRand::new(1),
        Cancellation::None,
        2,
    );
    assert_eq!(result, Err(Error::WorkLimit));
    assert_eq!(original_address, positions.as_ptr());
    assert_eq!(positions, original);
    assert_eq!(std::ptr::from_ref(&optimizer.occupied), occupied_ref);
    assert_eq!(
        std::ptr::from_ref(optimizer.occupied.get_key_value(&(0, 0)).unwrap().0),
        stored_key,
    );
    assert_eq!(optimizer.occupied, occupied);
    optimizer.occupied.insert((-1, -1), 0);
    assert_eq!(optimizer.occupied.remove(&(-1, -1)), Some(0));
}

#[test]
fn sizeless_cancellation_at_pass_finish_undoes_occupancy_changes() {
    use crate::limits::CancelReason;

    let graph = simple_optimizer_graph();
    let adjacency = placement_adjacency(&graph).unwrap();
    let original = [(0, 0), (2, 0), (4, 1)];
    let mut positions = original;
    let mut optimizer = SizelessOptimizer::new(simple_grid_cost(&graph, &adjacency), &original);
    let original_occupied = optimizer.occupied.clone();
    let checks = std::cell::Cell::new(0);
    let count = || {
        checks.set(checks.get() + 1);
        None
    };
    optimizer
        .pass_with_limit(
            &mut positions,
            0.0,
            &mut GoRand::new(7),
            Cancellation::Poll(&count),
            MAX_OPTIMIZATION_WORK,
        )
        .unwrap();
    assert_ne!(positions, original);
    assert_ne!(optimizer.occupied, original_occupied);

    positions = original;
    optimizer.reset_occupied(&original);
    let occupied_ref = std::ptr::from_ref(&optimizer.occupied);
    let cancel = || {
        checks.set(checks.get() - 1);
        (checks.get() == 0).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        optimizer.pass_with_limit(
            &mut positions,
            0.0,
            &mut GoRand::new(7),
            Cancellation::Poll(&cancel),
            MAX_OPTIMIZATION_WORK,
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(positions, original);
    assert_eq!(std::ptr::from_ref(&optimizer.occupied), occupied_ref);
    assert_eq!(optimizer.occupied, original_occupied);
}
