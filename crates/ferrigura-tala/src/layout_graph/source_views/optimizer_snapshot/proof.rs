// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_simplex_hardening_test.go.

use super::*;
use crate::layout_graph::LayoutGraph;
use crate::limits::{CancelReason, Cancellation};
use serde::Serialize;
use std::cell::Cell;

#[derive(Clone, Copy)]
enum Case {
    MidCopy,
    Limit,
    Exact,
    PostCopy,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    name: &'static str,
    result: &'static str,
    polls: usize,
    used: u64,
    cache_entries: usize,
    cost_preserved: bool,
}

/// Observes the source optimization cache-prefix refusal boundaries.
/// # Errors
/// Returns an error if the fixture or observed operation behaves unexpectedly.
pub fn optimizer_mutation_checkpoints() -> Result<impl Serialize, Error> {
    [Case::MidCopy, Case::Limit, Case::Exact, Case::PostCopy]
        .into_iter()
        .map(run)
        .collect::<Result<Vec<_>, _>>()
}

fn run(case: Case) -> Result<Receipt, Error> {
    let (name, entries, limit, cancel_at) = match case {
        Case::MidCopy => ("mid-copy", 65, 1_000, Some(2)),
        Case::Limit => ("limit", 3, 2, None),
        Case::Exact => ("exact", 3, 3, None),
        Case::PostCopy => ("post-copy", 1, 1_000, Some(2)),
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    let view = arena.root();
    let input = arena.view_mut(view);
    input.routing_costs_mut().turn = 20.0;
    input
        .edge_length_cache
        .extend((0..entries).map(|index| (index, index as f64)));
    let original_costs = input.routing_costs();
    let cache = input.edge_length_cache.contents();
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        (cancel_at == Some(polls.get())).then_some(CancelReason::Cancelled)
    };
    let mut work = OptimizationWorkGuard::new(Cancellation::Poll(&poll), "test", limit)
        .map_err(OptimizationError::into_layout_error)?;
    let mut state = OptimizerMutationSnapshot::default();
    let result = match state.capture(&arena, view, &mut work) {
        Ok(()) => {
            arena.view_mut(view).edge_length_cache.insert(555, 100.0);
            arena.view_mut(view).routing_costs_mut().turn = -40.0;
            state.restore(&mut arena);
            "ok"
        }
        Err(Error::Cancelled) => "canceled",
        Err(Error::WorkLimit) => "limit",
        Err(error) => return Err(error),
    };
    let graph = arena.view(view);
    Ok(Receipt {
        name,
        result,
        polls: polls.get(),
        used: work.used(),
        cache_entries: graph.edge_length_cache.len(),
        cost_preserved: graph.routing_costs() == original_costs
            && graph.edge_length_cache.contents() == cache,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn assert_receipt(case: Case, expected: (&str, usize, u64, usize)) {
        let receipt = run(case).unwrap();
        assert_eq!(
            (
                receipt.result,
                receipt.polls,
                receipt.used,
                receipt.cache_entries
            ),
            expected
        );
        assert!(receipt.cost_preserved);
    }

    #[test]
    fn optimizer_cost_snapshot_cancellation_charges_exact_cache_work() {
        assert_receipt(Case::MidCopy, ("canceled", 2, 64, 65));
    }

    #[test]
    fn optimizer_cost_snapshot_work_limit_boundary() {
        assert_receipt(Case::Limit, ("limit", 1, 2, 3));
        assert_receipt(Case::Exact, ("ok", 2, 3, 3));
    }

    #[test]
    fn optimizer_cost_snapshot_checks_cancellation_after_copy() {
        assert_receipt(Case::PostCopy, ("canceled", 2, 1, 1));
    }

    #[test]
    fn optimizer_mutation_scratch_recaptures_and_releases() {
        use crate::layout_graph::source_views::{
            ClusterView, SequenceId, SequenceView, tests::arena,
        };
        use crate::limits::MAX_OPTIMIZATION_WORK_UNITS;

        let mut scratch = OptimizerMutationSnapshot::default();
        for (count, cost, expected_work) in [(128, 0.0, 394), (1, 1.0, 6), (12, 2.0, 46)] {
            let mut graph = arena(count + 1, &[]);
            let view = graph.root();
            graph.ordered_graph.nodes[0].width = 1000.0;
            graph.ordered_graph.nodes[0].height = 1000.0;
            graph.node_state[0].top_left = Some(Point { x: 0.0, y: 0.0 });
            graph.containers_mut(view).insert(None, vec![0]);
            graph
                .containers_mut(view)
                .insert(Some(0), (1..=count).collect());
            for slot in 1..=count {
                let coord = f64::from(u32::try_from(slot - 1).unwrap());
                graph.node_state[slot].top_left = Some(Point { x: coord, y: coord });
                graph.ordered_graph.nodes[slot].parent = Some(0);
            }
            if count > 2 {
                graph.node_state[0].is_cluster_vessel = true;
                graph.cluster_records.push(ClusterView {
                    owner: Some(view),
                    vessel: Some(0),
                    nodes: vec![1, 2].into(),
                    ..Default::default()
                });
                graph.sequence_records.push(SequenceView {
                    owner: Some(view),
                    vessel: Some(0),
                    nodes: vec![1, 2].into(),
                    ..Default::default()
                });
                graph.clusters_mut(view).insert(0, ClusterId(0));
                graph.sequences_mut(view).insert(0, SequenceId(0));
                graph
                    .containers_mut(view)
                    .get_mut(&Some(0))
                    .unwrap()
                    .push(1);
                graph.containers_mut(view).insert(Some(1), vec![2]);
                graph.ordered_graph.nodes[2].parent = Some(1);
            }
            graph.view_mut(view).edge_length_cache.insert(42, cost);
            let mut work =
                OptimizationWorkGuard::new(Cancellation::None, "test", MAX_OPTIMIZATION_WORK_UNITS)
                    .unwrap();
            scratch.capture(&graph, view, &mut work).unwrap();
            assert_eq!(work.used(), expected_work);
            let positions: Vec<_> = graph
                .node_state
                .iter()
                .map(|state| state.top_left.unwrap())
                .collect();
            let capacity = scratch.nodes.capacity();
            for _ in 0..2 {
                for node in &mut graph.node_state {
                    node.top_left.as_mut().unwrap().x += 17.0;
                }
                for node in &mut graph.ordered_graph.nodes {
                    node.width += 29.0;
                }
                graph.view_mut(view).edge_length_cache.insert(42, -10.0);
                scratch.restore(&mut graph);
                assert_eq!(graph.view(view).edge_length_cache.get(&42).unwrap(), cost);
                assert_eq!(scratch.nodes.len(), count + 1);
                for node in &scratch.nodes {
                    assert_eq!(
                        graph.ordered_graph.nodes[node.slot].width,
                        node.dimensions[0]
                    );
                    assert_eq!(
                        graph.node_state[node.slot].top_left,
                        Some(positions[node.slot])
                    );
                }
            }
            scratch.release();
            assert_eq!(scratch.nodes.capacity(), capacity);
            assert!(scratch.committed_view.is_none() && scratch.costs.is_none());
            assert!(
                scratch.nodes.is_empty() && scratch.clusters.is_empty() && scratch.herds.is_empty()
            );
            assert!(
                scratch.seen_nodes.is_empty()
                    && scratch.seen_clusters.is_empty()
                    && scratch.seen_herds.is_empty()
            );
        }
    }

    #[test]
    fn source_optimizer_snapshot_restores_hidden_children_clusters_and_herds() {
        use crate::layout_graph::source_views::{
            ClusterView, SequenceId, SequenceView, tests::arena,
        };
        let mut graph = arena(5, &[]);
        let view = graph.root();
        graph.view_mut(view).nodes = vec![0, 1];
        graph.containers_mut(view).insert(Some(0), vec![2]);
        graph.clusters_mut(view).insert(1, ClusterId(0));
        graph.cluster_records.push(ClusterView {
            vessel: Some(1),
            nodes: vec![3].into(),
            arrangement: Some(Arrangement::Row),
            padding: 12.0,
            ..ClusterView::default()
        });
        graph.sequences_mut(view).insert(2, SequenceId(0));
        graph.sequence_records.push(SequenceView {
            vessel: Some(2),
            nodes: vec![4].into(),
            ..SequenceView::default()
        });
        for slot in [0, 4] {
            graph.node_state[slot].herd = Some(HerdId(0));
        }
        graph.herd_records.push(HerdAssignment {
            value: 24.0,
            ..HerdAssignment::default()
        });
        graph
            .view_mut(view)
            .edge_length_cache
            .extend([(1, 2.0), (2, 3.0)]);
        let original = graph.ordered_graph.clone();
        let hidden = (
            graph.node_state[4].top_left,
            graph.node_state[4].position_identity,
        );
        let mut snapshot = OptimizerMutationSnapshot::default();
        let mut work = OptimizationWorkGuard::new(Cancellation::None, "test", 13).unwrap();
        snapshot.capture(&graph, view, &mut work).unwrap();
        assert_eq!(work.used(), 13);

        graph.ordered_graph.nodes[4].height = 17.0;
        graph.node_state[4].top_left = None;
        graph.node_state[4].position_identity = 41;
        graph.cluster_records[0].desired_arrangement = Some(Arrangement::Column);
        graph.cluster_records[0].padding = 0.0;
        graph.herd_records[0].value = 4.0;
        graph.view_mut(view).edge_length_cache.clear();

        snapshot.restore(&mut graph);
        assert_eq!(graph.ordered_graph, original);
        assert_eq!(
            (
                graph.node_state[4].top_left,
                graph.node_state[4].position_identity
            ),
            hidden
        );
        assert_eq!(graph.cluster_records[0].desired_arrangement, None);
        assert_eq!(graph.cluster_records[0].padding, 12.0);
        assert_eq!(graph.herd_records[0].value, 24.0);
        assert_eq!(
            graph.view(view).edge_length_cache.contents(),
            [(1, 2.0), (2, 3.0)].into_iter().collect()
        );
    }
}
