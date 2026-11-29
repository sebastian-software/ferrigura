// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::discovery::dag::{self, DagError, DagWork};
use super::{HierarchyCandidatesInput, proof::fixture};
use crate::Error;
use crate::limits::{CancelReason, Cancellation, WorkErrorKind};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyDagInput {
    scope: HierarchyCandidatesInput,
    limits: [i64; 4],
    cancel_at: usize,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyDagCapture {
    edges: Vec<(i64, i64, usize)>,
    work: [i64; 4],
    polls: usize,
    failure: Option<(String, String)>,
}

/// Checks the source hierarchy DAG normalization, including all four work
/// guards, independently of the subsequent network simplex.
/// # Errors
/// Returns invalid-graph errors for malformed fixture input.
pub fn hierarchy_dag_checkpoint(input: HierarchyDagInput) -> Result<HierarchyDagCapture, Error> {
    let arena = fixture(input.scope)?;
    let view = arena.root();
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let mut work = DagWork::new(Cancellation::Poll(&cancel));
    work.limits = input.limits;
    let mut failure = None;
    let mut edges = Vec::new();
    match dag::prepare(&arena, view, &mut work) {
        Ok(prepared) => {
            let nodes = &arena.view(view).nodes;
            let ids = |node: usize| arena.ordered_graph.nodes[nodes[node]].id;
            edges.extend(prepared.edges.into_iter().map(|edge| {
                let [from, to] = edge.owners.map(ids);
                (from, to, edge.weight)
            }));
        }
        Err(DagError::Invalid) => return Err(Error::InvalidGraph),
        Err(DagError::Work(error)) => {
            let kind = match error.kind {
                WorkErrorKind::Cancelled(_) => "cancelled",
                WorkErrorKind::Limit(_) => "limit",
                _ => return Err(Error::InvalidGraph),
            };
            failure = Some((kind.to_owned(), error.location.to_owned()));
        }
    }
    Ok(HierarchyDagCapture {
        edges,
        work: work.used,
        polls: polls.get(),
        failure,
    })
}

#[cfg(test)]
mod tests;
