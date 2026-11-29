// SPDX-License-Identifier: MPL-2.0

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
