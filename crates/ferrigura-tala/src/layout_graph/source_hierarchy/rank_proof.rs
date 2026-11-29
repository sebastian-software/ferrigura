// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::discovery::rank::{self, RankError, RankGraph, RawEdge};
use crate::Error;
use crate::limits::{CancelReason, Cancellation, OptimizationErrorKind, OptimizationWorkGuard};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyRankInput {
    ids: Vec<i64>,
    edges: Vec<Edge>,
    incidence: Option<Vec<Vec<usize>>>,
    limit: u64,
    cancel_at: usize,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyRankCapture {
    levels: Vec<usize>,
    level_count: usize,
    objective: i64,
    work: u64,
    polls: usize,
    failure: Option<String>,
}

/// Checks source network simplex ranking, accepted work and cancellation.
/// # Errors
/// Returns an error when the fixture endpoint slots cannot be represented.
pub fn hierarchy_rank_checkpoint(input: HierarchyRankInput) -> Result<HierarchyRankCapture, Error> {
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let graph = build_graph(input.ids, input.edges, input.incidence)?;
    let outcome = OptimizationWorkGuard::new(Cancellation::Poll(&cancel), "RankDAG", input.limit);
    let (result, work) = match outcome {
        Ok(mut work) => {
            let result = rank::rank(&graph, &mut work);
            (result, work.used())
        }
        Err(error) => (Err(RankError::Work(error)), 0),
    };
    let (levels, level_count, objective, failure) = match result {
        Ok(ranking) => (ranking.levels, ranking.level_count, ranking.objective, None),
        Err(error) => {
            let kind = match error {
                RankError::Invalid | RankError::Invariant => "invalid",
                RankError::Work(error) => match error.kind {
                    OptimizationErrorKind::Cancelled(_) => "cancelled",
                    OptimizationErrorKind::Limit(_) | OptimizationErrorKind::ArithmeticOverflow => {
                        "limit"
                    }
                    OptimizationErrorKind::MissingContext => "invalid",
                },
            };
            (Vec::new(), 0, 0, Some(kind.to_owned()))
        }
    };
    Ok(HierarchyRankCapture {
        levels,
        level_count,
        objective,
        work,
        polls: polls.get(),
        failure,
    })
}

type Edge = (i64, usize, usize, [bool; 2], i64);

fn build_graph(
    ids: Vec<i64>,
    edges: Vec<Edge>,
    incidence: Option<Vec<Vec<usize>>>,
) -> Result<RankGraph, Error> {
    let edges: Vec<_> = edges
        .into_iter()
        .map(|(id, from, to, arrows, weight)| RawEdge {
            id,
            nodes: [from, to],
            arrows,
            weight,
        })
        .collect();
    let incidence = if let Some(incidence) = incidence {
        incidence
    } else {
        let mut incident = vec![Vec::new(); ids.len()];
        for (slot, edge) in edges.iter().enumerate() {
            for node in edge.nodes {
                incident
                    .get_mut(node)
                    .ok_or(Error::InvalidGraph)?
                    .push(slot);
            }
        }
        incident
    };
    Ok(RankGraph {
        ids,
        edges,
        incidence,
    })
}

#[cfg(test)]
mod tests;
