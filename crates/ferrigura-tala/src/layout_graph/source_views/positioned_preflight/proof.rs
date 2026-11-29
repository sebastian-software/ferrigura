// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::{
    Label,
    source_trees::{TreePreprocessInput, source_fixture},
};
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePositionedPreflightScenario {
    graph: TreePreprocessInput,
    active_edges: Vec<usize>,
    requested: Vec<usize>,
    labels: Vec<usize>,
    #[serde(default)]
    cancel_at: usize,
    #[serde(default)]
    tail_only: bool,
}

#[derive(Debug, Serialize)]
struct Observation {
    status: &'static str,
    polls: usize,
}

/// Checks the native topology and positioned route validation on captured records.
///
/// # Errors
/// Returns an error if the supplied arena fixture cannot be assembled.
pub fn source_positioned_preflight_checkpoints(
    inputs: Vec<SourcePositionedPreflightScenario>,
) -> Result<serde_json::Value, Error> {
    let results = inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_value(results).map_err(|_| Error::InvalidGraph)
}

fn observe(input: SourcePositionedPreflightScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).edges = input.active_edges;
    for edge in input.labels {
        arena
            .ordered_graph
            .edges
            .get_mut(edge)
            .ok_or(Error::InvalidGraph)?
            .label = Some(Label {
            text: String::new(),
            width: 15.0,
            height: 10.0,
        });
    }
    let polls = Cell::new(0);
    let poll = || {
        let count = polls.get() + 1;
        polls.set(count);
        (input.cancel_at != 0 && count >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let result = if input.tail_only {
        arena.validate_positioned_routes(view, &input.requested, cancellation)
    } else {
        arena.validate_source_positioned_selection(
            view,
            &input.requested,
            "PlaceLabels",
            cancellation,
        )
    };
    let status = match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    Ok(Observation {
        status,
        polls: polls.get(),
    })
}
