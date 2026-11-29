// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};

use super::proof::{TreePreprocessInput, capture, fixture};
use super::{preprocess_trees, preprocess_trees_with_work_limit};
use crate::Error;
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeTransactionInput {
    graph: TreePreprocessInput,
    cancel_at: Option<usize>,
    panic_at: Option<usize>,
    limit: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeTransactionCapture {
    outcome: &'static str,
    polls: usize,
    restored: bool,
}

/// Observes atomic error handling under an injected poll or work limit.
/// # Errors
/// Returns an error if the fixture cannot construct a graph.
pub fn tree_transaction_checkpoint(
    input: TreeTransactionInput,
) -> Result<TreeTransactionCapture, Error> {
    let mut arena = fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).nodes.reserve_exact(3);
    arena.view_mut(view).edges.reserve_exact(3);
    for children in arena.containers_mut(view).values_mut() {
        children.reserve_exact(3);
    }
    for route in arena.edge_routes.values_mut() {
        route.reserve_exact(2);
    }
    let alias = arena.new_view();
    arena.copy_entities_from(alias, view);
    let before = capture(&arena, view, 0);
    let alias_before = capture(&arena, alias, 0);
    let nodes = storage(&arena.view(view).nodes);
    let edges = storage(&arena.view(view).edges);
    let tree_count = arena.tree_records.len();
    let graph = arena.ordered_graph.clone();
    let geometry: Vec<_> = arena.node_state.iter().map(|node| node.top_left).collect();
    let routes = arena.edge_routes.clone();
    let route_storage: Vec<_> = arena
        .edge_routes
        .iter()
        .map(|(&slot, path)| (slot, (path.as_ptr(), path.capacity())))
        .collect();
    let child_storage: Vec<_> = arena
        .containers(view)
        .iter()
        .map(|(&slot, children)| (slot, storage(children)))
        .collect();
    let checks = Cell::new(0);
    let check = || {
        let current = checks.get() + 1;
        checks.set(current);
        assert_ne!(
            input.panic_at,
            Some(current),
            "observer panic at source tree poll"
        );
        (input.cancel_at == Some(current)).then_some(CancelReason::Cancelled)
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let cancellation = Cancellation::Poll(&check);
        if let Some(limit) = input.limit {
            preprocess_trees_with_work_limit(&mut arena, view, cancellation, limit)
        } else {
            preprocess_trees(&mut arena, view, cancellation)
        }
    }));
    let outcome = match result {
        Ok(Ok(())) => "ok",
        Ok(Err(Error::Cancelled)) => "cancelled",
        Ok(Err(Error::WorkLimit)) => "work-limit",
        Ok(Err(Error::InvalidGraph)) => "invalid-graph",
        Ok(Err(error)) => return Err(error),
        Err(_) => "panic",
    };
    let restored = before == capture(&arena, view, 0)
        && alias_before == capture(&arena, alias, 0)
        && storage(&arena.view(view).nodes) == nodes
        && storage(&arena.view(view).edges) == edges
        && arena.tree_records.len() == tree_count
        && arena.ordered_graph == graph
        && arena
            .node_state
            .iter()
            .map(|node| node.top_left)
            .eq(geometry)
        && arena.edge_routes == routes
        && route_storage.iter().all(|&(slot, expected)| {
            arena
                .edge_routes
                .get(&slot)
                .map(|path| (path.as_ptr(), path.capacity()))
                == Some(expected)
        })
        && child_storage.iter().all(|&(slot, expected)| {
            arena.containers(view).get(&slot).map(storage) == Some(expected)
                && arena.containers(alias).get(&slot).map(storage) == Some(expected)
        });
    Ok(TreeTransactionCapture {
        outcome,
        polls: checks.get(),
        restored,
    })
}

fn storage<T>(values: &Vec<T>) -> (*const T, usize) {
    (values.as_ptr(), values.capacity())
}
