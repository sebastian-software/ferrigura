// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{Evaluation, GraphArena, SourceEdgeAbduction, SourceSymmetryWorkspace};
use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::{CancelReason, Cancellation, WorkError, scoring::ScoringPoll};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSymmetryScenario {
    graph: TreePreprocessInput,
    cell_size: f64,
    queries: Vec<Query>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Query {
    nodes: Vec<usize>,
    mode: String,
    abductions: Option<Vec<[Option<usize>; 5]>>,
    cancel_at: Option<usize>,
}

#[derive(Serialize)]
struct Observation {
    value: String,
    polls: usize,
    status: &'static str,
}

pub fn source_symmetry_checkpoints(
    scenarios: Vec<SourceSymmetryScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: &SourceSymmetryScenario) -> Result<Vec<Observation>, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell_size;
    input
        .queries
        .iter()
        .map(|query| evaluate(&arena, query))
        .collect()
}

fn evaluate(arena: &GraphArena, query: &Query) -> Result<Observation, Error> {
    let polls = Cell::new(0);
    let cancel = || {
        let point = polls.get() + 1;
        polls.set(point);
        query
            .cancel_at
            .filter(|&limit| point >= limit)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel);
    let abductions = query
        .abductions
        .as_ref()
        .map(|records| {
            records
                .iter()
                .map(
                    |&[edge, original_from, original_to, current_from, current_to]| {
                        Ok(SourceEdgeAbduction {
                            identity: SourceEdgeAbduction::new_identity(),
                            edge: edge.ok_or(Error::InvalidGraph)?,
                            original_from,
                            original_to,
                            current_from,
                            current_to,
                        })
                    },
                )
                .collect::<Result<Vec<_>, Error>>()
        })
        .transpose()?;
    let abductions = abductions.as_deref();
    let result = match query.mode.as_str() {
        "node" => arena.source_node_symmetry(query.nodes[0], abductions, cancellation),
        "local" => ScoringPoll::new(cancellation).and_then(|poll| {
            SourceSymmetryWorkspace::new(false).evaluate(
                &Evaluation {
                    arena,
                    abductions,
                    poll: &poll,
                },
                query.nodes[0],
                false,
            )
        }),
        "nodes" => arena.source_nodes_symmetry(&query.nodes, abductions, cancellation),
        "pair" => {
            let poll = ScoringPoll::deferred(cancellation);
            let request = Evaluation {
                arena,
                abductions,
                poll: &poll,
            };
            let node = query.nodes[0];
            let mut matched = vec![false; query.nodes.len() - 1];
            request.pair_score(node, request.view(node), &query.nodes[1..], &mut matched)
        }
        _ => return Err(Error::InvalidGraph),
    };
    observed(result, polls.get())
}

fn observed(result: Result<f64, WorkError>, polls: usize) -> Result<Observation, Error> {
    let (value, status) = match result {
        Ok(value) => (value, "ok"),
        Err(error) if error.into_layout_error() == Error::Cancelled => (0.0, "cancelled"),
        Err(error) => return Err(error.into_layout_error()),
    };
    Ok(Observation {
        value: format!("{:016x}", value.to_bits()),
        polls,
        status,
    })
}
