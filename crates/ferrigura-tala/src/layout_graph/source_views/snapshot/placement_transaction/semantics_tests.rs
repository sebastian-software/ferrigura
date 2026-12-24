// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{transaction,transaction_prefilter}_test.go.

use std::cell::Cell;

use serde_json::{Value, json};

use super::*;
use crate::Point;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, Cancellation, MAX_ENGINE_WORK_UNITS, WorkErrorKind};

pub(super) fn record(name: &str, outcome: Value) {
    println!("TALA_TX_SEMANTICS {}", json!([name, outcome]));
}

pub(super) fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

pub(super) fn begin<'a>(
    graph: &GraphArena,
    options: PlacementTransactionOptions,
    cancellation: Cancellation<'a>,
) -> (PlacementTransaction, WorkGuard<'a>) {
    let mut guard = WorkGuard::new(cancellation, "Transaction", MAX_ENGINE_WORK_UNITS).unwrap();
    let transaction = graph
        .begin_placement_transaction_with_guard(graph.root(), options, &mut guard)
        .unwrap();
    (transaction, guard)
}

fn set_container(graph: &mut GraphArena, container: usize, children: &[usize]) {
    graph
        .containers_mut(graph.root())
        .insert(Some(container), children.to_vec());
    graph.node_state[container].is_container = true;
    for &child in children {
        graph.ordered_graph.nodes[child].parent = Some(container);
    }
}

#[test]
fn source_transaction_classifies_only_candidate_rejections() {
    let invalid = CandidateRejection::Invalid;
    let non_improving = CandidateRejection::NonImproving;
    let wrapped_invalid = PlacementOperationError::from(invalid);
    let wrapped_non_improving = PlacementOperationError::from(non_improving);
    let interrupted =
        [CancelReason::Cancelled, CancelReason::DeadlineExceeded].map(|reason| WorkError {
            location: "Transaction",
            kind: WorkErrorKind::Cancelled(reason),
        });
    let arbitrary = Error::InvalidGraph;
    let errors: [Option<&(dyn std::error::Error + 'static)>; 8] = [
        None,
        Some(&invalid),
        Some(&wrapped_invalid),
        Some(&non_improving),
        Some(&wrapped_non_improving),
        Some(&interrupted[0]),
        Some(&interrupted[1]),
        Some(&arbitrary),
    ];
    let results = errors.map(commit::is_candidate_rejection);
    assert_eq!(
        results,
        [false, true, true, true, true, false, false, false]
    );
    record("classification", json!(results));
}

#[test]
fn source_transaction_cancellation_between_operations_rolls_back() {
    let mut graph = arena(1, &[]);
    graph.node_state[0].top_left = Some(point(1.0, 2.0));
    let cancelled = Cell::new(false);
    let signal = || cancelled.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&signal);
    let (mut transaction, mut guard) =
        begin(&graph, PlacementTransactionOptions::default(), cancellation);
    let second = Cell::new(false);
    let first = |graph: &mut GraphArena, _: &mut WorkGuard<'_>| {
        graph.node_state[0].top_left.as_mut().unwrap().x = 100.0;
        cancelled.set(true);
        Ok(())
    };
    let next = |_: &mut GraphArena, _: &mut WorkGuard<'_>| {
        second.set(true);
        Ok(())
    };
    type Operation<'a> =
        &'a dyn Fn(&mut GraphArena, &mut WorkGuard<'_>) -> Result<(), PlacementOperationError>;
    let ops: [Operation<'_>; 2] = [&first, &next];
    let result = transaction.commit_operations(&mut graph, cancellation, &mut guard, ops);
    assert_eq!(result, Err(Error::Cancelled));
    assert!(!second.get());
    assert_eq!(graph.node_state[0].top_left, Some(point(1.0, 2.0)));
    record(
        "cancellation",
        json!([
            second.get(),
            graph.node_state[0].top_left.unwrap().x,
            guard.used()
        ]),
    );
}

#[test]
fn source_transaction_restores_original_position_identity_and_absence() {
    let mut graph = arena(2, &[]);
    graph.node_state[0].top_left = Some(point(1.0, 2.0));
    graph.node_state[0].position_identity = 90;
    graph.node_state[1].top_left = None;
    let (mut transaction, mut guard) = begin(
        &graph,
        PlacementTransactionOptions::default(),
        Cancellation::None,
    );
    let result = transaction.commit(&mut graph, Cancellation::None, &mut guard, |graph, _| {
        graph.node_state[0].top_left = Some(point(100.0, 200.0));
        graph.node_state[0].position_identity = 91;
        graph.node_state[1].top_left = Some(point(300.0, 400.0));
        graph.node_state[1].position_identity = 92;
        Err(Error::InvalidGraph)
    });
    assert_eq!(result, Err(Error::InvalidGraph));
    assert_eq!(graph.node_state[0].top_left, Some(point(1.0, 2.0)));
    assert_eq!(graph.node_state[0].position_identity, 90);
    assert!(graph.node_state[1].top_left.is_none());
    record(
        "position identity",
        json!([
            graph.node_state[0].top_left,
            graph.node_state[0].position_identity == 90,
            graph.node_state[1].top_left,
            guard.used()
        ]),
    );
}

#[test]
fn source_placement_prefilter_skips_the_owning_ancestor() {
    let mut graph = arena(2, &[]);
    let root = graph.root();
    graph.containers_mut(root).insert(None, vec![0]);
    set_container(&mut graph, 0, &[1]);
    graph.ordered_graph.nodes[0].width = 100.0;
    graph.ordered_graph.nodes[0].height = 100.0;
    graph.ordered_graph.nodes[1].width = 50.0;
    graph.ordered_graph.nodes[1].height = 50.0;
    graph.node_state[0].top_left = Some(point(500.0, 500.0));
    graph.node_state[1].top_left = Some(point(0.0, 0.0));

    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let options = PlacementTransactionOptions {
        ignore_container_escape: true,
        ..Default::default()
    };
    let (mut transaction, mut guard) = begin(&graph, options, cancellation);
    let target = point(520.0, 520.0);
    let predicted = transaction.placement_rejected(&graph, &[1], &[target]);
    assert!(!predicted);
    let accepted = transaction.commit(&mut graph, cancellation, &mut guard, |graph, _| {
        graph.move_node_with_children(1, target)?;
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(accepted, Ok(PlacementCandidate::Accepted));
    record(
        "ancestor",
        json!([predicted, graph.node_state[1].top_left, guard.used()]),
    );
}

#[test]
fn source_placement_prefilter_and_commit_reuse_the_same_stale_exception_index() {
    let mut graph = arena(4, &[]);
    let root = graph.root();
    graph.containers_mut(root).insert(None, vec![0, 1]);
    set_container(&mut graph, 1, &[2]);
    set_container(&mut graph, 0, &[3]);
    for (slot, [x, y]) in [
        [5000.0, 5000.0],
        [3000.0, 3000.0],
        [0.0, 0.0],
        [1000.0, 0.0],
    ]
    .into_iter()
    .enumerate()
    {
        graph.node_state[slot].top_left = Some(point(x, y));
        graph.ordered_graph.nodes[slot].width = 50.0;
        graph.ordered_graph.nodes[slot].height = 50.0;
    }

    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let options = PlacementTransactionOptions {
        ignore_container_escape: true,
        ..Default::default()
    };
    let (mut transaction, mut guard) = begin(&graph, options, cancellation);
    let initial = transaction.commit(&mut graph, cancellation, &mut guard, |_, _| {
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(initial, Ok(PlacementCandidate::Accepted));
    assert_eq!(graph.view(root).nodes, [0, 1, 2, 3]);
    graph.view_mut(root).nodes = vec![2, 3, 0, 1];
    transaction.update_state(&mut graph, &mut guard).unwrap();
    let target = point(1000.0, 0.0);
    let predicted = transaction.placement_rejected(&graph, &[2], &[target]);
    assert!(!predicted);
    let accepted = transaction.commit(&mut graph, cancellation, &mut guard, |graph, _| {
        graph.move_node_with_children(2, target)?;
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(accepted, Ok(PlacementCandidate::Accepted));
    assert_eq!(graph.node_state[2].top_left, Some(target));
    assert_eq!(graph.node_state[2].top_left, graph.node_state[3].top_left);
    let ids: Vec<_> = graph
        .view(root)
        .nodes
        .iter()
        .map(|&slot| graph.ordered_graph.nodes[slot].id)
        .collect();
    record(
        "stale index",
        json!([predicted, ids, graph.node_state[2].top_left, guard.used()]),
    );
}

#[test]
fn source_transaction_restores_reallocated_route_and_tree_orientation() {
    use crate::layout_graph::{
        Direction,
        source_views::{TreeId, TreeView},
    };

    let mut graph = arena(2, &[[0, 1]]);
    let root = graph.root();
    graph.node_state[0].top_left = Some(point(0.0, 0.0));
    graph.node_state[1].top_left = Some(point(20.0, 0.0));
    let originals = [point(10.0, 5.0), point(20.0, 5.0)];
    graph.edge_routes.insert(0, originals.to_vec());
    let original_backing = graph.edge_routes[&0].as_ptr();
    let original_first = &graph.edge_routes[&0][0] as *const Point;
    assert_eq!(graph.edge_routes[&0].capacity(), originals.len());
    let tree = TreeId(0);
    graph.tree_records.push(TreeView {
        node: 0,
        parent: None,
        children: Default::default(),
        sentinel_edge: None,
        orientation: Some(Direction::Right),
    });
    graph.trees_mut(root).insert(Some(0), vec![tree].into());
    graph.view_mut(root).entities.node_to_tree = Some(
        graph
            .tables
            .node_to_tree
            .insert([(0, tree)].into_iter().collect()),
    );

    let mut guard =
        WorkGuard::new(Cancellation::None, "Transaction", MAX_ENGINE_WORK_UNITS).unwrap();
    let mut transaction = graph
        .begin_placement_transaction_with_routes(
            root,
            PlacementTransactionOptions::default(),
            true,
            &mut guard,
        )
        .unwrap();
    let result = transaction.commit(&mut graph, Cancellation::None, &mut guard, |graph, _| {
        let points = graph.edge_routes.get_mut(&0).unwrap();
        points[0].x = 999.0;
        points[0] = point(777.0, 888.0);
        points.push(point(500.0, 500.0));
        assert!(points.capacity() > originals.len());
        graph.tree_records[tree.0].orientation = Some(Direction::Left);
        Err(Error::InvalidGraph)
    });
    assert_eq!(result, Err(Error::InvalidGraph));
    let restored = &graph.edge_routes[&0];
    let same_route = restored.as_ptr() == original_backing;
    let same_first = std::ptr::eq(&restored[0], original_first);
    let orientation = graph.tree_records[tree.0].orientation;
    assert_eq!(restored, &originals);
    assert!(same_route && same_first);
    assert_eq!(orientation, Some(Direction::Right));
    record(
        "route and orientation",
        json!([
            restored,
            same_route,
            same_first,
            orientation == Some(Direction::Right),
            guard.used()
        ]),
    );
}

pub(super) mod prefilter_history;

mod edge_metadata;

#[test]
fn source_stale_exception_index_never_exempts_the_checked_container_itself() {
    let mut graph = arena(4, &[]);
    let root = graph.root();
    let [p, a_child, a, p_child] = [0, 1, 2, 3];
    graph.containers_mut(root).insert(None, vec![p, a]);
    set_container(&mut graph, a, &[a_child]);
    set_container(&mut graph, p, &[p_child]);
    for (slot, (id, [x, y, size])) in [
        (3, [2000.0, 0.0, 400.0]),
        (2, [20.0, 20.0, 50.0]),
        (1, [0.0, 0.0, 400.0]),
        (4, [2020.0, 20.0, 50.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let body = &mut graph.ordered_graph.nodes[slot];
        body.id = id;
        body.width = size;
        body.height = size;
        graph.node_state[slot].top_left = Some(point(x, y));
    }

    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let options = PlacementTransactionOptions {
        ignore_container_escape: true,
        ..Default::default()
    };
    let (mut transaction, mut guard) = begin(&graph, options, cancellation);
    let initial = transaction.commit(&mut graph, cancellation, &mut guard, |_, _| {
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(initial, Ok(PlacementCandidate::Accepted));
    graph.view_mut(root).nodes.swap(0, 2);
    transaction.update_state(&mut graph, &mut guard).unwrap();

    let result = transaction.commit(&mut graph, cancellation, &mut guard, |arena, _| {
        arena.node_state[p].top_left.as_mut().unwrap().x = 300.;
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(result, Ok(PlacementCandidate::Rejected));
    let restored = graph.node_state[p].top_left.unwrap().x;
    assert_eq!(restored, 2000.);
    record(
        "stale checked container",
        json!([true, restored, guard.used()]),
    );
}
