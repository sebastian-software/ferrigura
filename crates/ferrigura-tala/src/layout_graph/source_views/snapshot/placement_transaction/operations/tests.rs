// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_clear_test.go.

use std::cell::{Cell, RefCell};

use serde_json::json;

use super::super::semantics_tests::{begin, point, record};
use super::*;
use crate::layout_graph::source_views::tests::arena;

#[test]
fn source_transaction_clear_during_commit_keeps_running_the_captured_list() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    for rearm in [false, true] {
        let mut graph = arena(1, &[]);
        let (mut transaction, mut guard) = begin(&graph, Default::default(), cancellation);
        let order = RefCell::new(Vec::new());
        let added_ran = Cell::new(false);
        let added = &added_ran;
        let mut operations = PlacementOperations::default();
        operations.add(|operations, _, _, _, _| {
            order.borrow_mut().push("first");
            operations.clear();
            if rearm {
                operations.add(move |_, _, graph, _, _| {
                    added.set(true);
                    graph.node_state[0].top_left.as_mut().unwrap().y = 70.;
                    Ok(())
                });
            }
            Ok(())
        });
        operations.add(|_, _, graph, _, _| {
            order.borrow_mut().push("second");
            graph.node_state[0].top_left.as_mut().unwrap().x = 50.;
            Ok(())
        });
        operations.add(|_, _, _, _, _| {
            order.borrow_mut().push("third");
            Ok(())
        });

        let result = operations.commit(&mut transaction, &mut graph, cancellation, &mut guard);
        assert_eq!(result, Ok(PlacementCandidate::Accepted));
        assert_eq!(*order.borrow(), ["first", "second", "third"]);
        assert!(!added_ran.get());
        assert_eq!(graph.node_state[0].top_left, Some(point(50., 0.)));
        let pending = operations.pending.len();
        let first_work = guard.used();
        assert_eq!(pending, usize::from(rearm));

        if rearm {
            let result = operations.commit(&mut transaction, &mut graph, cancellation, &mut guard);
            assert_eq!(result, Ok(PlacementCandidate::Accepted));
            assert!(added_ran.get());
            assert_eq!(graph.node_state[0].top_left, Some(point(50., 70.)));
        }
        operations.clear();
        assert!(operations.pending.is_empty());
        record(
            if rearm { "clear and rearm" } else { "clear" },
            json!([
                order.borrow().as_slice(),
                pending,
                added_ran.get(),
                graph.node_state[0].top_left,
                first_work,
                guard.used(),
                operations.pending.len()
            ]),
        );
    }
}

#[test]
fn source_transaction_clear_during_nested_commit_keeps_both_running_lists() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut graph = arena(1, &[]);
    let (mut transaction, mut guard) = begin(&graph, Default::default(), cancellation);
    let order = RefCell::new(Vec::new());
    let entered = Cell::new(false);
    let mut operations = PlacementOperations::default();
    operations.add(|operations, transaction, graph, cancellation, guard| {
        order.borrow_mut().push("outer-first");
        if !entered.replace(true)
            && operations.commit(transaction, graph, cancellation, guard)?
                == PlacementCandidate::Rejected
        {
            return Err(super::super::CandidateRejection::Invalid.into());
        }
        Ok(())
    });
    operations.add(|operations, _, _, _, _| {
        order.borrow_mut().push("clearing");
        operations.clear();
        Ok(())
    });
    operations.add(|_, _, _, _, _| {
        order.borrow_mut().push("last");
        Ok(())
    });
    let result = operations.commit(&mut transaction, &mut graph, cancellation, &mut guard);
    assert_eq!(result, Ok(PlacementCandidate::Accepted));
    assert_eq!(
        *order.borrow(),
        [
            "outer-first",
            "outer-first",
            "clearing",
            "last",
            "clearing",
            "last"
        ]
    );
    assert_eq!(operations.running, 0);
    record(
        "nested clear",
        json!([
            order.borrow().as_slice(),
            operations.running,
            operations.pending.len(),
            guard.used()
        ]),
    );
}
