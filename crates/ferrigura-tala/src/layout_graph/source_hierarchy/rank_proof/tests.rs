// SPDX-License-Identifier: MPL-2.0

use std::collections::HashSet;

use super::*;

const FULL: u64 = crate::limits::MAX_OPTIMIZATION_WORK_UNITS;

fn unweighted(count: usize, pairs: &[[usize; 2]]) -> RankGraph {
    let ids = (1..=count as i64).collect();
    let edges = pairs
        .iter()
        .enumerate()
        .map(|(index, &[from, to])| (index as i64 + 1, from, to, [false, true], 1))
        .collect();
    build_graph(ids, edges, None).unwrap()
}

fn rank(graph: &RankGraph) -> rank::Ranking {
    let mut work = OptimizationWorkGuard::new(Cancellation::None, "RankDAG", FULL).unwrap();
    rank::rank(graph, &mut work).unwrap()
}

fn cost(graph: &RankGraph, levels: &[usize]) -> i64 {
    graph
        .edges
        .iter()
        .map(|edge| {
            let [from, to] = edge.nodes;
            let span = levels[to] as i64 - levels[from] as i64;
            assert!(span > 0);
            edge.weight * span
        })
        .sum()
}

#[test]
fn source_rank_levels_work_caps_and_cancellation_match_pinned_go() {
    #[derive(Deserialize)]
    struct Case {
        name: String,
        input: HierarchyRankInput,
        expected: HierarchyRankCapture,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("../testdata/rank.json")).unwrap();
    for case in cases {
        assert_eq!(
            hierarchy_rank_checkpoint(case.input).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn rank_dag_finds_optimal_ranks() {
    let graph = unweighted(5, &[[0, 1], [0, 2], [0, 4], [1, 3], [2, 3], [2, 4]]);
    assert_eq!(cost(&graph, &rank(&graph).levels), 7);
}

#[test]
fn rank_dag_improves_longest_path_through_simplex_exchange() {
    let graph = unweighted(4, &[[0, 3], [1, 2], [2, 3]]);
    let levels = rank(&graph).levels;
    assert_eq!(cost(&graph, &levels), 3);
    assert_eq!(levels, [1, 0, 1, 2]);
}

#[test]
fn rank_dag_uses_deterministic_normalized_optimum() {
    let graph = unweighted(5, &[[0, 1], [1, 2], [2, 3], [0, 4], [4, 3]]);
    let levels = rank(&graph).levels;
    assert_eq!(levels, [0, 1, 2, 3, 1]);
    assert_eq!(cost(&graph, &levels), cost(&graph, &[0, 1, 2, 3, 2]));
}

#[test]
fn rank_dag_tie_uses_simplex_basis_without_secondary_postpass() {
    let graph = unweighted(6, &[[0, 1], [2, 3], [4, 0], [4, 3], [5, 1], [5, 2]]);
    let levels = rank(&graph).levels;
    assert_eq!(levels, [2, 3, 1, 2, 1, 0]);
    assert_eq!(cost(&graph, &levels), cost(&graph, &[1, 2, 1, 2, 0, 0]));
}

#[test]
fn rank_dag_preserves_parallel_edge_rank_weight() {
    use super::super::discovery::dag;
    use crate::layout_graph::source_hierarchy::tests::authored_hierarchy_fixture;

    let sizes: Vec<_> = (1..=5).map(|id| (id, 10.0, 10.0)).collect();
    let mut edges = vec![[1, 2], [2, 3], [3, 4], [1, 5]];
    edges.extend([[5, 4]; 10]);
    let arena = authored_hierarchy_fixture(&sizes, &edges, &[]);
    let prepared = dag::prepare(
        &arena,
        arena.root(),
        &mut dag::DagWork::new(Cancellation::None),
    )
    .unwrap();
    let rank_graph = RankGraph::from_dag((1..=5).collect(), prepared);
    let levels = rank(&rank_graph).levels;
    let authored = edges
        .into_iter()
        .map(|[from, to]| (levels[to as usize - 1] as i64) - (levels[from as usize - 1] as i64))
        .sum::<i64>();
    assert_eq!(authored, 15);
}

#[test]
fn rank_dag_rejects_cycles() {
    let graph = unweighted(3, &[[0, 1], [1, 2], [2, 0]]);
    let mut work = OptimizationWorkGuard::new(Cancellation::None, "RankDAG", FULL).unwrap();
    assert!(matches!(
        rank::rank(&graph, &mut work),
        Err(RankError::Invalid)
    ));
}

#[test]
fn rank_dag_cancellation_before_validation() {
    let graph = unweighted(1, &[]);
    let canceled = || Some(CancelReason::Cancelled);
    let failed = rank::with_limit(&graph, Cancellation::Poll(&canceled), FULL).unwrap_err();
    assert!(
        matches!(failed, RankError::Work(error) if error.location == "RankDAG" && error.kind == OptimizationErrorKind::Cancelled(CancelReason::Cancelled))
    );
}

#[test]
fn rank_dag_cancellation_during_validation() {
    let graph = unweighted(1, &[]);
    let polls = Cell::new(0);
    let canceled = || {
        polls.set(polls.get() + 1);
        (polls.get() == 2).then_some(CancelReason::Cancelled)
    };
    let failed = rank::with_limit(&graph, Cancellation::Poll(&canceled), FULL).unwrap_err();
    assert!(
        matches!(failed, RankError::Work(error) if error.location == "RankDAG" && error.kind == OptimizationErrorKind::Cancelled(CancelReason::Cancelled))
    );
}

#[test]
fn rank_dag_low_limit_is_nonvacuous() {
    let graph = unweighted(2, &[[0, 1]]);
    let mut guard = OptimizationWorkGuard::new(Cancellation::None, "RankDAG", 2).unwrap();
    assert!(
        matches!(rank::rank(&graph, &mut guard), Err(RankError::Work(error)) if error.kind == OptimizationErrorKind::Limit(2))
    );
}

#[test]
fn rank_dag_handles_empty_and_disconnected_graphs() {
    let empty = rank(&unweighted(0, &[]));
    assert_eq!(empty.level_count, 0);
    assert!(empty.levels.is_empty());
    let mut guard = OptimizationWorkGuard::new(Cancellation::None, "RankDAG", FULL).unwrap();
    assert!(matches!(
        rank::rank(&unweighted(2, &[]), &mut guard),
        Err(RankError::Invalid)
    ));
}

#[test]
fn rank_dag_handles_hostile_depth_iteratively() {
    let count = crate::layout_graph::MAX_NODES;
    let mut graph = unweighted(
        count,
        &(0..count - 1)
            .map(|from| [from, from + 1])
            .collect::<Vec<_>>(),
    );
    // Replace the declaration order while retaining numeric IDs and pointers.
    graph.ids.reverse();
    graph.incidence.reverse();
    for edge in &mut graph.edges {
        edge.nodes = edge.nodes.map(|index| count - 1 - index);
    }
    let result = rank(&graph);
    assert_eq!(result.level_count, count);
    assert_eq!(result.levels[count - 1], 0);
    assert_eq!(result.levels[0], count - 1);
}

fn minimum_cost(graph: &RankGraph) -> i64 {
    let count = graph.ids.len();
    let mut best = i64::MAX;
    let mut levels = vec![0_i64; count];
    for mut encoded in 0..count.pow(count as u32) {
        for level in &mut levels {
            *level = (encoded % count) as i64;
            encoded /= count;
        }
        let mut value = 0;
        for edge in &graph.edges {
            let [from, to] = edge.nodes;
            let span = levels[to] - levels[from];
            if span < 1 {
                value = i64::MAX;
                break;
            }
            value += span * edge.weight;
        }
        best = best.min(value);
    }
    best
}

fn connected(graph: &RankGraph) -> bool {
    let mut seen = vec![false; graph.ids.len()];
    let mut queue = vec![0];
    seen[0] = true;
    for cursor in 0.. {
        let Some(&node) = queue.get(cursor) else {
            break;
        };
        for &edge in &graph.incidence[node] {
            let [from, to] = graph.edges[edge].nodes;
            let peer = if node == from { to } else { from };
            if !seen[peer] {
                seen[peer] = true;
                queue.push(peer);
            }
        }
    }
    queue.len() == graph.ids.len() && !graph.edges.is_empty()
}

fn possible_edges(count: usize) -> impl Iterator<Item = [usize; 2]> {
    (0..count).flat_map(move |from| (from + 1..count).map(move |to| [from, to]))
}

fn with_weights(count: usize, weighted: impl IntoIterator<Item = ([usize; 2], i64)>) -> RankGraph {
    let edges = weighted
        .into_iter()
        .enumerate()
        .map(|(index, ([from, to], weight))| (index as i64 + 1, from, to, [false, true], weight))
        .collect();
    build_graph((1..=count as i64).collect(), edges, None).unwrap()
}

#[test]
fn rank_dag_finds_optimal_ranks_for_small_dags() {
    for count in 2..=5 {
        let pairs: Vec<_> = possible_edges(count).collect();
        for mask in 1..1 << pairs.len() {
            let edges: Vec<_> = pairs
                .iter()
                .enumerate()
                .filter_map(|(i, &pair)| (mask & (1 << i) != 0).then_some(pair))
                .collect();
            let graph = unweighted(count, &edges);
            if connected(&graph) {
                assert_eq!(
                    cost(&graph, &rank(&graph).levels),
                    minimum_cost(&graph),
                    "{count} nodes, topology {mask:b}"
                );
            }
        }
    }
}

#[test]
fn rank_dag_finds_optimal_ranks_for_weighted_small_dags() {
    for count in 2..=4 {
        let pairs: Vec<_> = possible_edges(count).collect();
        for encoded in 1..3_usize.pow(pairs.len() as u32) {
            let mut choices = encoded;
            let weighted = pairs.iter().filter_map(|&pair| {
                let choice = choices % 3;
                choices /= 3;
                (choice != 0).then_some((pair, if choice == 2 { 3 } else { 1 }))
            });
            let graph = with_weights(count, weighted);
            if connected(&graph) {
                assert_eq!(
                    cost(&graph, &rank(&graph).levels),
                    minimum_cost(&graph),
                    "{count} nodes, weighted topology {encoded}"
                );
            }
        }
    }
}

#[test]
fn rank_dag_finds_optimal_ranks_for_random_weighted_dags() {
    use crate::go_rand::GoRand;

    const NODES: usize = 5;
    let mut random = GoRand::new(1);
    for label in 0..200 {
        let mut edges = Vec::new();
        let mut connected = HashSet::new();
        for to in 1..NODES {
            let from = random.int31n(to);
            let weight = 1 + random.int31n(50) as i64;
            edges.push(([from, to], weight));
            connected.insert([from, to]);
        }
        for [from, to] in possible_edges(NODES) {
            if !connected.contains(&[from, to]) && random.int31n(3) != 0 {
                edges.push(([from, to], 1 + random.int31n(50) as i64));
            }
        }
        let graph = with_weights(NODES, edges);
        assert_eq!(
            cost(&graph, &rank(&graph).levels),
            minimum_cost(&graph),
            "weighted graph {label}"
        );
    }
}

#[test]
fn rank_dag_rejects_invalid_explicit_weights() {
    for weight in [-1, 0, crate::layout_graph::MAX_EDGES as i64 + 1] {
        let graph = with_weights(2, [([0, 1], weight)]);
        assert!(matches!(
            rank::with_limit(&graph, Cancellation::None, FULL),
            Err(RankError::Invalid)
        ));
    }
}

#[test]
fn rank_dag_is_independent_of_input_slice_order() {
    let mut graph = with_weights(
        6,
        [
            [0, 1],
            [0, 2],
            [0, 4],
            [1, 3],
            [2, 3],
            [2, 4],
            [3, 5],
            [4, 5],
        ]
        .into_iter()
        .enumerate()
        .map(|(index, pair)| (pair, (index % 4 + 1) as i64)),
    );
    let first = rank(&graph).levels;
    reverse_declarations(&mut graph);
    let mut reversed = rank(&graph).levels;
    reversed.reverse();
    assert_eq!(first, reversed);
}

fn reverse_declarations(graph: &mut RankGraph) {
    graph.ids.reverse();
    graph.edges.reverse();
    graph.incidence.reverse();
    let last_node = graph.ids.len() - 1;
    let last_edge = graph.edges.len() - 1;
    for edge in &mut graph.edges {
        edge.nodes = edge.nodes.map(|index| last_node - index);
    }
    for incidence in &mut graph.incidence {
        incidence.reverse();
        for edge in incidence {
            *edge = last_edge - *edge;
        }
    }
}

#[test]
fn rank_simplex_handles_a_tree_edge_pointing_toward_the_root() {
    let graph = with_weights(2, [([1, 0], 3)]);
    assert_eq!(rank(&graph).levels, [1, 0]);
}

#[test]
fn rank_simplex_completes_many_exchanges() {
    const WIDTH: usize = 25;
    const HEIGHT: usize = 10;
    const EDGES: usize = 1_000;
    let mut edges = Vec::new();
    for span in 1..HEIGHT {
        for layer in 0..HEIGHT - span {
            for column in 0..WIDTH {
                if edges.len() == EDGES {
                    break;
                }
                let from = layer * WIDTH + column;
                let to = (layer + span) * WIDTH + (column + span - 1) % WIDTH;
                let weight = 1 + ((from * 31 + to * 17) % 997) as i64;
                edges.push(([from, to], weight));
            }
        }
    }
    assert_eq!(edges.len(), EDGES);
    let graph = with_weights(WIDTH * HEIGHT, edges);
    assert!(rank::with_limit(&graph, Cancellation::None, FULL).is_ok());
}

#[test]
fn rank_dag_has_no_topology_independent_iteration_cap() {
    const NODES: usize = 250;
    const EDGES: usize = 1_000;
    let mut edges = Vec::new();
    for span in 1..NODES {
        for from in 0..NODES - span {
            if edges.len() == EDGES {
                break;
            }
            let weight = 1 + ((edges.len() + 1) % 97) as i64;
            edges.push(([from, from + span], weight));
        }
    }
    let graph = with_weights(NODES, edges);
    let result = rank(&graph);
    assert_eq!(result.level_count, NODES);
    assert_eq!(cost(&graph, &result.levels), result.objective);
}

#[test]
fn rank_fuzz_seeds_preserve_feasibility_and_order_independence() {
    fn check(data: &[u8]) {
        let Some((&first, _)) = data.split_first() else {
            return;
        };
        let count = 2 + (first % 7) as usize;
        let mut bytes = data.iter().cycle().copied().skip(1);
        let mut connected = HashSet::new();
        let mut edges = Vec::new();
        for to in 1..count {
            let from = bytes.next().unwrap() as usize % to;
            connected.insert([from, to]);
            edges.push(([from, to], 1 + i64::from(bytes.next().unwrap())));
        }
        for [from, to] in possible_edges(count) {
            if !connected.contains(&[from, to]) && bytes.next().unwrap() & 1 != 0 {
                edges.push(([from, to], 1 + i64::from(bytes.next().unwrap())));
            }
        }
        let mut graph = with_weights(count, edges);
        let first = rank(&graph);
        assert_eq!(cost(&graph, &first.levels), first.objective);
        reverse_declarations(&mut graph);
        let mut second = rank(&graph).levels;
        second.reverse();
        assert_eq!(second, first.levels);
    }
    for bytes in [
        &[][..],
        &[1],
        &[4, 0, 2, 255, 17, 83],
        &[7, 1, 1, 1, 1, 1, 1, 1, 1, 1],
        &[3, 0, 0, 0, 0, 2, 0, 3, 0, 0, 0, 0, 0, 1, 0, 0],
    ] {
        check(bytes);
    }
    let mut rng = crate::go_rand::GoRand::new(1);
    for length in 1..=128 {
        let bytes: Vec<_> = (0..length).map(|_| rng.int31n(256) as u8).collect();
        check(&bytes);
    }
}
