// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{crossing,sifting}_test.go.

use super::super::Body;
use super::*;

fn graph(level_sizes: &[usize], edges: &[(usize, usize)]) -> PlacementGraph {
    let mut graph = PlacementGraph::default();
    let mut authored = Vec::new();
    for (level, &count) in level_sizes.iter().enumerate() {
        for _ in 0..count {
            authored.push(graph.insert(Body::Node(authored.len()), level));
        }
    }
    graph.group_levels(&authored);
    graph.initialize_ranks();
    for &(from, to) in edges {
        graph.connect(from, to);
    }
    graph
}

#[test]
fn source_counts_crossings_both_directions() {
    let graph = graph(&[3, 2], &[(0, 3), (2, 3), (0, 4), (1, 4)]);
    let mut scratch = CrossingScratch::default();
    for (level, above, below) in [(0, false, true), (1, true, false)] {
        scratch.collect(&graph, &graph.levels[&level], above, below);
        assert_eq!(scratch.crossings(), Ok(2));
    }
}

#[test]
fn fenwick_level_crossings_match_the_shared_geometric_scorer() {
    let mut edges = Vec::new();
    for rank in 0..24 {
        for offset in 0..5 {
            edges.push(((rank * 7 + offset) % 24, 24 + rank));
            edges.push((24 + rank, 48 + (rank * 11 + offset) % 24));
        }
    }
    let graph = graph(&[24, 24, 24], &edges);
    let mut scratch = CrossingScratch::default();
    for (above, below) in [(true, true), (false, true), (true, false)] {
        scratch.collect(&graph, &graph.levels[&1], above, below);
        let segments: Vec<_> = scratch
            .segments
            .iter()
            .map(|each| {
                each.map(|[x, y]| Point {
                    x: x as f64,
                    y: y as f64,
                })
            })
            .collect();
        let expected = count_segment_crossings(&segments, Cancellation::None).unwrap();
        assert_eq!(scratch.crossings(), Ok(expected));
    }
}

const NEIGHBORS: [(usize, usize); 5] = [(0, 3), (0, 4), (0, 5), (1, 3), (2, 3)];

#[test]
fn circular_neighbor_trials_keep_the_best_index_and_restore_order() {
    let mut graph = graph(&[3, 3], &NEIGHBORS);
    let mut scratch = CrossingScratch::default();
    let scope = Siblings::Level(0);
    let baseline = scratch.score(&graph, graph.siblings(scope)).unwrap();
    let order = graph.siblings(scope).to_vec();
    let (best, index) = graph.best_neighbor_swap(scope, 0, 0, &mut scratch).unwrap();
    assert_eq!(index, 2);
    assert!(best.crossings < baseline.crossings);
    assert!(best.length < baseline.length);
    assert_eq!(graph.siblings(scope), order);
}

#[test]
fn minimizes_both_sides_of_the_source_neighbor_fixture() {
    let mut graph = graph(&[3, 3], &NEIGHBORS);
    graph.minimize_crossings().unwrap();
    let mut scratch = CrossingScratch::default();
    for nodes in graph.levels.values() {
        assert_eq!(scratch.score(&graph, nodes).unwrap().crossings, 0);
    }
}

#[test]
fn nested_ordering_omits_fixed_children_only_for_optimization() {
    let mut graph = graph(&[4], &[]);
    graph.items[0].children.push(2);
    graph.items[1].children.push(3);
    graph.items[1].optimize_children = false;
    for (optimize, expected) in [(false, vec![0, 1, 2, 3]), (true, vec![0, 1, 2])] {
        let mut order = Vec::new();
        graph.visit_descendants(&[0, 1], optimize, &mut |slot| order.push(slot));
        assert_eq!(order, expected);
    }
}

#[test]
fn equal_adjacent_averages_keep_sibling_order() {
    let mut graph = graph(&[3, 3], &[(0, 3), (2, 3), (1, 5)]);
    graph.sort_siblings_by_adjacency(Siblings::Level(1), true);
    assert_eq!(graph.levels[&1], [4, 3, 5]);
}

#[test]
fn each_sift_keeps_or_reduces_the_number_of_crossings() {
    for allow_equal in [false, true] {
        let mut graph = graph(&[3, 3], &[(0, 5), (1, 4), (2, 3)]);
        let mut scratch = CrossingScratch::default();
        let mut saw_crossing = false;
        for slot in 0..6 {
            let level = graph.items[slot].level;
            let before = scratch
                .score(&graph, &graph.levels[&level])
                .unwrap()
                .crossings;
            saw_crossing |= before > 0;
            graph.sift_one(slot, allow_equal, &mut scratch).unwrap();
            let after = scratch
                .score(&graph, &graph.levels[&level])
                .unwrap()
                .crossings;
            assert!(after <= before);
        }
        assert!(saw_crossing);
    }
}
