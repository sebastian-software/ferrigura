// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::{CancelReason, Cancellation, WorkGuard};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceSymmetryScenario {
    graph: TreePreprocessInput,
    columns: Vec<usize>,
    cancel_at: usize,
    limit: i64,
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    positions: Vec<Option<[String; 2]>>,
    work: i64,
    polls: usize,
}

/// Exercises the exact source balance stage on positioned graphs.
/// # Errors
/// Returns invalid diagnostic input or a failure while creating its observations.
pub fn balance_symmetry_checkpoints(
    inputs: Vec<BalanceSymmetryScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: BalanceSymmetryScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    for column in input.columns {
        if column >= arena.ordered_graph.edges.len() {
            return Err(Error::InvalidGraph);
        }
        arena.edge_columns.insert(column, [Some(0), None]);
    }
    let polls = Cell::new(0);
    let poll = || {
        let count = polls.get() + 1;
        polls.set(count);
        (input.cancel_at > 0 && count >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let (result, work) =
        match WorkGuard::new(cancellation, "BalanceSymmetryTransactions", input.limit) {
            Ok(mut guard) => (
                arena.balance_source_symmetry(view, cancellation, &mut guard),
                guard.used(),
            ),
            Err(error) => (Err(error.into_layout_error()), 0),
        };
    let status = match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "work limit",
        Err(_) => "invalid graph",
    };
    let positions = arena
        .node_state
        .iter()
        .map(|node| {
            node.top_left
                .map(|point| [point.x, point.y].map(|value| format!("{:016x}", value.to_bits())))
        })
        .collect();
    Ok(Observation {
        status,
        positions,
        work,
        polls: polls.get(),
    })
}
