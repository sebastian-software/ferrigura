// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery_test.go.

use super::*;
use crate::layout_graph::source_hierarchy::tests::authored_hierarchy_fixture;
use crate::limits::{CancelReason, WorkErrorKind};

fn prepare_named(arena: &GraphArena) -> PreparedDag<'_> {
    prepare(arena, arena.root(), &mut DagWork::new(Cancellation::None)).unwrap()
}

#[test]
fn make_simple_dag() {
    let bodies = [(1, 11.0, 11.0), (2, 12.0, 12.0), (3, 13.0, 13.0)];
    let mut arena = authored_hierarchy_fixture(&bodies, &[[1, 2], [2, 3], [3, 1], [1, 1]], &[]);
    for (node, name) in arena.ordered_graph.nodes.iter_mut().zip(["a", "b", "c"]) {
        node.absolute_id = name.into();
    }
    arena.ordered_graph.edges[0].target_arrow = false;
    arena.ordered_graph.edges[1].source_arrow = true;
    arena.ordered_graph.edges[3].target_arrow = false;
    let dag = prepare_named(&arena);
    let nodes: Vec<_> = dag
        .source_nodes()
        .map(|node| (node.id, node.absolute_id.as_str(), node.width, node.height))
        .collect();
    assert_eq!(
        nodes,
        [
            (1, "a", 11.0, 11.0),
            (2, "b", 12.0, 12.0),
            (3, "c", 13.0, 13.0)
        ]
    );
    let rank = dag.into_rank_graph();
    assert_eq!(rank.edges.len(), 3);
    assert!(rank.incidence.iter().all(|edges| edges.len() == 2));
    let mut has_incoming = [false; 3];
    let mut has_outgoing = [false; 3];
    let mut pairs = HashSet::new();
    for (index, edge) in rank.edges.iter().enumerate() {
        assert_eq!(edge.id, (index + 1) as i64);
        assert_eq!(edge.arrows, [false, true]);
        let [from, to] = edge.nodes;
        has_incoming[to] = true;
        has_outgoing[from] = true;
        pairs.insert([from.min(to), from.max(to)]);
    }
    assert!(has_incoming.contains(&false));
    assert!(has_outgoing.contains(&false));
    assert_eq!(pairs, HashSet::from([[0, 1], [0, 2], [1, 2]]));
}

#[test]
fn remove_duplicate_edges() {
    let mut graph = Directed::new(3);
    graph.connect([0, 2], 1);
    graph.connect([0, 1], 1);
    graph.connect([0, 1], 1);
    let unique = DagWork::new(Cancellation::None)
        .stage(3, |guard| graph.combine_duplicates(guard))
        .unwrap();
    let rank = RankGraph::from_dag(vec![1, 2, 3], unique, 0..2);
    assert_eq!(rank.edges.len(), 2);
    assert_eq!([rank.edges[0].nodes, rank.edges[1].nodes], [[0, 2], [0, 1]]);
    assert_eq!(rank.edges[1].weight, 2);
    assert_eq!(rank.incidence, [vec![0, 1], vec![1], vec![0]]);

    graph.weights[2] = 5;
    let unique = DagWork::new(Cancellation::None)
        .stage(3, |guard| graph.combine_duplicates(guard))
        .unwrap();
    assert_eq!(unique[1].weight, 6);
}

#[test]
fn make_simple_dag_preserves_one_rank_weight_per_authored_edge() {
    let mut arena = authored_hierarchy_fixture(
        &[(1, 10.0, 10.0), (2, 10.0, 10.0)],
        &[[1, 2], [1, 2], [1, 2], [1, 2], [1, 2], [1, 1]],
        &[],
    );
    for (edge, [source, target]) in arena.ordered_graph.edges.iter_mut().zip([
        [false, true],
        [false, true],
        [true, false],
        [false, false],
        [true, true],
        [false, false],
    ]) {
        edge.source_arrow = source;
        edge.target_arrow = target;
    }
    let rank = prepare_named(&arena).into_rank_graph();
    assert_eq!(rank.edges.len(), 1);
    assert_eq!(rank.edges[0].weight, 5);
}

#[test]
fn make_simple_dag_neutral_expansion_keeps_unit_rank_weight() {
    for arrows in [[false, false], [true, true]] {
        for endpoints in [[1, 2], [2, 1]] {
            let mut arena =
                authored_hierarchy_fixture(&[(1, 10.0, 10.0), (2, 10.0, 10.0)], &[endpoints], &[]);
            let edge = &mut arena.ordered_graph.edges[0];
            [edge.source_arrow, edge.target_arrow] = arrows;
            let rank = prepare_named(&arena).into_rank_graph();
            assert_eq!(rank.edges.len(), 1);
            assert_eq!(rank.edges[0].weight, 1);
        }
    }
}

#[test]
fn remove_duplicate_edges_cancellation_preserves_graph_and_weights() {
    let mut graph = Directed::new(2);
    graph.connect([0, 1], 1);
    graph.connect([0, 1], 1);
    let edges = graph.edges.clone();
    let incidence = graph.incidence.clone();
    for target in [1, 2] {
        let iteration = std::cell::Cell::new(0);
        let cancel = || {
            iteration.set(iteration.get() + 1);
            (iteration.get() >= target).then_some(CancelReason::Cancelled)
        };
        let result = DagWork::new(Cancellation::Poll(&cancel))
            .stage(3, |guard| graph.combine_duplicates(guard));
        assert!(
            matches!(result, Err(DagError::Work(error)) if matches!(error.kind, WorkErrorKind::Cancelled(_)))
        );
        assert_eq!(graph.edges, edges);
        assert_eq!(graph.incidence, incidence);
        assert_eq!(graph.weights, [1, 1]);
    }
}

#[test]
fn find_cycles() {
    let edges = [
        [11, 8],
        [11, 9],
        [11, 10],
        [8, 7],
        [9, 7],
        [10, 5],
        [7, 6],
        [7, 3],
        [7, 4],
        [6, 3],
        [6, 4],
        [3, 8],
        [3, 2],
        [4, 9],
        [4, 2],
        [5, 0],
        [1, 0],
        [2, 0],
    ];
    let mut graph = Directed::new(12);
    for edge in edges {
        graph.connect(edge, 1);
    }
    let ids: Vec<_> = (0..12).collect();
    let feedback = DagWork::new(Cancellation::None)
        .stage(1, |guard| graph.find_cycle_edges(&ids, guard))
        .unwrap();
    let selected: HashSet<_> = feedback
        .into_iter()
        .map(|index| graph.edges[index])
        .collect();
    assert_eq!(selected, HashSet::from([[8, 7], [9, 7]]));
}

#[test]
fn canonical_edge_numbering_preserves_first_occurrence_incidence() {
    let arena = authored_hierarchy_fixture(
        &[(1, 10.0, 10.0), (2, 10.0, 10.0), (3, 10.0, 10.0)],
        &[[1, 3], [1, 2], [1, 2]],
        &[],
    );
    let dag = prepare_named(&arena).into_rank_graph();
    let encounter: Vec<_> = dag.incidence[0]
        .iter()
        .map(|&edge| dag.edges[edge].id)
        .collect();
    assert_eq!(encounter, [2, 1]);
    assert_eq!([dag.edges[0].weight, dag.edges[1].weight], [2, 1]);
}
