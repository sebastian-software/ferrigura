// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry_test.go.

use crate::sizeless::Work;
use std::cell::Cell;

use super::{EdgeCost, PairScan, SymmetryBody, symmetry_pairs};
use crate::layout_graph::LayoutGraph;
use crate::sizeless::measured::MeasuredComponent;
use crate::{Edge, Error, Graph, Node, NodeGeometry, Point};

mod obstruction;

#[test]
fn aligned_neighbors_match_in_two_full_score_pairs() {
    let positions = squares(
        &[
            (200.0, 200.0),
            (200.0, 0.0),
            (400.0, 200.0),
            (0.0, 200.0),
            (200.0, 400.0),
        ],
        100.0,
    );
    assert_pairs(&positions, &[1, 2, 3, 4], 4.0, &[true, true, true, true]);
}

#[test]
fn off_axis_mirrored_neighbors_match_for_partial_score() {
    let positions = squares(
        &[
            (200.0, 200.0),
            (0.0, 0.0),
            (400.0, 0.0),
            (400.0, 400.0),
            (0.0, 400.0),
        ],
        100.0,
    );
    assert_pairs(&positions, &[1, 2, 3, 4], 1.0, &[true, true, true, true]);
}

#[test]
fn equally_good_mirrored_pairs_use_neighbor_order() {
    let positions = squares(
        &[(200.0, 200.0), (0.0, 0.0), (400.0, 0.0), (400.0, 400.0)],
        100.0,
    );
    assert_pairs(&positions, &[1, 2, 3], 0.5, &[true, true, false]);
}

#[test]
fn a_blocked_first_pair_leaves_the_later_pair_available() {
    let mut positions = squares(
        &[
            (400.0, 200.0),
            (0.0, 0.0),
            (600.0, 0.0),
            (600.0, 400.0),
            (200.0, 0.0),
        ],
        100.0,
    );
    positions[4].height = 500.0;
    assert_pairs(&positions, &[1, 2, 3], 0.5, &[false, true, true]);
}

#[test]
fn the_obstruction_fixture_produces_no_pair() {
    let mut positions = squares(
        &[(200.0, 0.0), (0.0, 0.0), (400.0, 0.0), (600.0, 0.0)],
        100.0,
    );
    positions[1].height = 0.0;
    positions[2].height = 0.0;
    assert_pairs(&positions, &[1, 3], 0.0, &[false, false]);
}

#[test]
fn diagonal_opposites_do_not_make_a_mirrored_pair() {
    let mut positions = squares(&[(200.0, 200.0), (400.0, 0.0), (0.0, 400.0)], 100.0);
    positions[1].height = 0.0;
    positions[2].height = 0.0;
    assert_pairs(&positions, &[1, 2], 0.0, &[false, false]);
}

#[test]
fn local_symmetry_includes_credit_from_unmatched_neighbors() {
    for (points, expected) in [
        ([(0.0, 2.0), (0.0, 10.0), (0.0, 4.0)], [0.0, 0.0, 0.0]),
        ([(0.0, 2.0), (0.0, 10.0), (0.0, 6.0)], [1.0, 1.0, 1.0]),
        ([(0.0, 0.0), (10.0, 10.0), (0.0, 10.0)], [0.0, 0.0, 0.0]),
        ([(0.0, 10.0), (20.0, 10.0), (10.0, 0.0)], [0.25, 0.25, 0.25]),
    ] {
        assert_local_scores(&squares(&points, 5.0), &[(0, 2), (1, 2)], &expected);
    }
    let extra = squares(&[(0.0, 10.0), (20.0, 10.0), (10.0, 0.0), (30.0, 30.0)], 5.0);
    assert_local_scores(&extra, &[(0, 2), (1, 2), (0, 3)], &[0.125, 0.25, 0.25, 0.0]);
}

#[test]
fn split_component_does_not_use_foreign_obstacles_in_placement_scoring() {
    let geometry = squares(
        &[
            (0.0, 0.0),
            (50.0, 0.0),
            (100.0, 0.0),
            (75.0, 0.0),
            (75.0, 50.0),
        ],
        10.0,
    );
    let graph = graph(&geometry, &[(0, 1), (1, 2), (3, 4)]);
    let translated = LayoutGraph::translate(&graph).unwrap();
    let groups = translated.flat_components();
    assert_eq!(
        groups.iter().map(|c| c.nodes.len()).collect::<Vec<_>>(),
        [3, 2]
    );
    let projection = MeasuredComponent::project_scope(
        &graph,
        &translated,
        &groups[0],
        &translated.roots,
        translated.direction,
    );
    let geometry: Vec<_> = groups[0]
        .nodes
        .iter()
        .map(|&slot| geometry[translated.nodes[slot].input_index].clone())
        .collect();
    let root = projection
        .graph
        .nodes
        .iter()
        .position(|node| node.id == "1")
        .unwrap();
    let scorer = EdgeCost::new(
        &projection.graph,
        &geometry,
        10.0,
        &projection.obstacle_order,
    )
    .unwrap();
    let mut work = Work::new(u64::MAX);
    assert_eq!(
        scorer
            .score_with_direction(root, &geometry, &mut work, false)
            .unwrap(),
        80.0
    );
    assert_eq!(
        scorer
            .symmetry_inner(
                root,
                &geometry,
                false,
                PairScan::with_checks(scorer.cell_size, super::ScoringChecks(None)),
                &mut work
            )
            .unwrap(),
        1.0
    );
}

#[test]
fn cancellation_in_symmetry_pair_scan_returns_no_matches() {
    let neighbors: Vec<_> = (1..=130_u32).collect();
    let body = |id| {
        SymmetryBody::new(
            None,
            Point {
                x: f64::from(id) * 20.0,
                y: 0.0,
            },
            10.0,
            10.0,
        )
    };
    for (permitted, visited) in [(2_u32, 0), (3, 0), (4, 64), (5, 128)] {
        let remaining = Cell::new(permitted);
        let checkpoint = || {
            let left = remaining.get().checked_sub(1).ok_or(Error::Cancelled)?;
            remaining.set(left);
            Ok(())
        };
        let scan = PairScan {
            restored_children: true,
            cell: 0.0,
            checkpoint: Some(&checkpoint),
        };
        let mut work = Work::new(u64::MAX);
        let result = (|| {
            // The Go wrapper checks once before entering the pair scorer.
            scan.check()?;
            let mut matched = vec![false; neighbors.len()];
            let score = symmetry_pairs(
                0,
                &neighbors,
                &mut matched,
                scan,
                body,
                &mut work,
                |_, _, _| Ok(false),
            )?;
            Ok((score, matched))
        })();
        assert_eq!(result, Err(Error::Cancelled));
        assert_eq!(remaining.get(), 0);
        assert_eq!(work.0.used(), visited);
    }
}

fn assert_pairs(positions: &[NodeGeometry], peers: &[usize], score: f64, expected: &[bool]) {
    let graph = graph(positions, &[]);
    let order: Vec<_> = (0..positions.len()).collect();
    let scorer = EdgeCost::new(&graph, positions, 0.0, &order).unwrap();
    let mut matched = vec![true; peers.len()];
    let mut work = Work::new(u64::MAX);
    assert_eq!(
        scorer
            .flat_pairs(
                0,
                peers,
                positions,
                &mut matched,
                PairScan::with_checks(scorer.cell_size, super::ScoringChecks(None)),
                &mut work
            )
            .unwrap(),
        score
    );
    assert_eq!(matched, expected);
}

fn assert_local_scores(positions: &[NodeGeometry], edges: &[(usize, usize)], expected: &[f64]) {
    let graph = graph(positions, edges);
    let order: Vec<_> = (0..positions.len()).collect();
    let mut scorer = EdgeCost::new(&graph, positions, 10.0, &order).unwrap();
    // The upstream fixture registers the node pointers without root siblings.
    scorer.obstacle_order.clear();
    let mut work = Work::new(u64::MAX);
    for (slot, &score) in expected.iter().enumerate() {
        assert_eq!(scorer.symmetry(slot, positions, &mut work).unwrap(), score);
    }
}

fn squares(points: &[(f64, f64)], side: f64) -> Vec<NodeGeometry> {
    points
        .iter()
        .enumerate()
        .map(|(slot, &(x, y))| NodeGeometry {
            id: slot.to_string(),
            x,
            y,
            width: side,
            height: side,
        })
        .collect()
}

fn graph(positions: &[NodeGeometry], edges: &[(usize, usize)]) -> Graph {
    Graph {
        direction: None,
        nodes: positions
            .iter()
            .map(|body| Node {
                id: body.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: body.width,
                height: body.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(slot, &(from, to))| Edge {
                id: format!("e{slot}"),
                source: positions[from].id.clone(),
                target: positions[to].id.clone(),
                source_arrow: false,
                target_arrow: false,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
    }
}
