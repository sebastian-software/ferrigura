// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_test.go.

use super::*;
use crate::Point;
use crate::layout_graph::leaf_clusters::Arrangement;
use crate::layout_graph::source_views::{ClusterId, ClusterView, GraphArena, tests::arena};

fn graph_at(position: Point) -> GraphArena {
    let mut graph = arena(1, &[]);
    graph.node_state[0].top_left = Some(position);
    graph
}

fn guard(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "PlacementTransactions", limit).unwrap()
}

#[test]
fn native_placement_transaction_matches_pinned_go() {
    #[derive(Deserialize)]
    struct Case {
        name: String,
        input: PlacementTransactionScenario,
        expected: serde_json::Value,
    }
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../testdata/transactions.json")).unwrap();
    for case in cases {
        let observed = placement_transaction_checkpoint(case.input).unwrap();
        assert_eq!(
            serde_json::to_value(observed).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn transaction_observes_cancellation_before_operation() {
    let start = Point { x: 1., y: 2. };
    let mut arena = graph_at(start);
    let mut work = guard(1000);
    let mut txn = arena
        .begin_placement_transaction(
            arena.root(),
            PlacementTransactionOptions::default(),
            &mut work,
        )
        .unwrap();
    let stopped = || Some(CancelReason::Cancelled);
    let result = txn.commit(
        &mut arena,
        Cancellation::Signal(&stopped),
        &mut work,
        |_, _| panic!("the source checks cancellation before the operation"),
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(arena.node_state[0].top_left, Some(start));
}

#[test]
fn transaction_advances_the_rollback_point() {
    let mut arena = graph_at(Point { x: 1., y: 2. });
    let mut work = guard(1000);
    let mut txn = arena
        .begin_placement_transaction(
            arena.root(),
            PlacementTransactionOptions::default(),
            &mut work,
        )
        .unwrap();
    txn.commit(&mut arena, Cancellation::None, &mut work, |arena, _| {
        arena.node_state[0].top_left.as_mut().unwrap().x = 10.;
        Ok(PlacementCandidate::Accepted)
    })
    .unwrap();
    txn.update_state(&mut arena, &mut work).unwrap();
    let failed = txn.commit(&mut arena, Cancellation::None, &mut work, |arena, _| {
        arena.node_state[0].top_left.as_mut().unwrap().x = 100.;
        Err(Error::InvalidGraph)
    });
    assert_eq!(failed, Err(Error::InvalidGraph));
    assert_eq!(arena.node_state[0].top_left.unwrap().x, 10.);
}

#[test]
fn transaction_restores_the_captured_cluster_policy() {
    let mut arena = graph_at(Point { x: 0., y: 0. });
    let view = arena.root();
    arena.cluster_records.push(ClusterView {
        vessel: Some(0),
        arrangement: Some(Arrangement::Row),
        desired_arrangement: Some(Arrangement::Column),
        padding: 12.,
        ..ClusterView::default()
    });
    arena.clusters_mut(view).insert(0, ClusterId(0));
    let mut work = guard(1000);
    let mut txn = arena
        .begin_placement_transaction(view, PlacementTransactionOptions::default(), &mut work)
        .unwrap();
    let failed = txn.commit(&mut arena, Cancellation::None, &mut work, |arena, _| {
        let cluster = &mut arena.cluster_records[0];
        cluster.arrangement = Some(Arrangement::Column);
        cluster.desired_arrangement = Some(Arrangement::Row);
        cluster.padding = 99.;
        Err(Error::InvalidGraph)
    });
    assert_eq!(failed, Err(Error::InvalidGraph));
    let cluster = &arena.cluster_records[0];
    assert_eq!(cluster.arrangement, Some(Arrangement::Row));
    assert_eq!(cluster.desired_arrangement, Some(Arrangement::Column));
    assert_eq!(cluster.padding, 12.);
}

#[test]
fn transaction_rolls_back_before_resuming_a_panic() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let start = Point { x: 1., y: 2. };
    let mut arena = graph_at(start);
    let mut work = guard(1000);
    let mut txn = arena
        .begin_placement_transaction(
            arena.root(),
            PlacementTransactionOptions::default(),
            &mut work,
        )
        .unwrap();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = txn.commit(&mut arena, Cancellation::None, &mut work, |arena, _| {
            arena.node_state[0].top_left.as_mut().unwrap().x = 100.;
            panic!("trial panic");
        });
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"trial panic"));
    assert_eq!(arena.node_state[0].top_left, Some(start));
}
