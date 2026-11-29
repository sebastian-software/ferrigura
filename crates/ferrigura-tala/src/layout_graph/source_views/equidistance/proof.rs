// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceEquidistanceScenario {
    graph: TreePreprocessInput,
    cell_size: f64,
    limit: i64,
    cancel_at: Option<usize>,
    signal: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    changed: bool,
    transaction_work: Option<i64>,
    position_work: Option<i64>,
    reach_work: Option<i64>,
    polls: usize,
    bodies: Vec<Option<[String; 4]>>,
    costs: [String; 3],
    cached: usize,
    nodes: Vec<usize>,
    edges: Vec<usize>,
}

pub fn source_equidistance_checkpoints(
    fixtures: Vec<SourceEquidistanceScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        fixtures
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: &SourceEquidistanceScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell_size;
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        input
            .cancel_at
            .filter(|&at| current >= at)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = if input.signal {
        Cancellation::Signal(&|| None)
    } else {
        Cancellation::Poll(&poll)
    };
    let mut transaction_work = None;
    let mut position_work = None;
    let mut reach_work = None;
    let result = match WorkGuard::new(cancellation, "SourceEquidistanceWitness", input.limit) {
        Ok(mut work) => {
            let result = arena.source_equidistance_observed(
                view,
                cancellation,
                &mut work,
                |positions, reach| {
                    position_work = positions;
                    reach_work = reach;
                },
            );
            transaction_work = Some(work.used());
            result
        }
        Err(error) => Err(error.into_layout_error()),
    };
    let (status, changed) = match result {
        Ok(changed) => ("ok", changed),
        Err(Error::Cancelled) => ("cancelled", false),
        Err(Error::WorkLimit) => ("limit", false),
        Err(_) => ("invalid", false),
    };
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let graph = arena.view(view);
    let costs = graph.routing_costs();
    Ok(Observation {
        status,
        changed,
        transaction_work,
        position_work,
        reach_work,
        polls: polls.get(),
        bodies: arena
            .ordered_graph
            .nodes
            .iter()
            .zip(&arena.node_state)
            .map(|(body, state)| {
                state
                    .top_left
                    .map(|p| [p.x, p.y, body.width, body.height].map(bits))
            })
            .collect(),
        costs: [costs.turn, costs.crossing, costs.non_center_port].map(bits),
        cached: graph.edge_length_cache.len(),
        nodes: graph.nodes.clone(),
        edges: graph.edges.clone(),
    })
}
