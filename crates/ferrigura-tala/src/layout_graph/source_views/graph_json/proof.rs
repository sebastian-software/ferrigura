// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{GraphArena, GraphJsonError, PreflightError};
use crate::layout_graph::LayoutGraph;
use crate::limits::{CancelReason, Cancellation, WorkErrorKind};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphJsonScenario {
    data: String,
    #[serde(default)]
    cancel_at: usize,
    #[serde(default)]
    encode_cancel_at: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    polls: usize,
    encode_polls: usize,
    result: Option<String>,
    error: Option<String>,
}

/// Runs the native graph codec with live cancellation instrumentation.
pub fn source_graph_json_checkpoints(inputs: Vec<GraphJsonScenario>) -> impl Serialize {
    inputs.into_iter().map(observe).collect::<Vec<_>>()
}

fn observe(input: GraphJsonScenario) -> Observation {
    let mut arena = empty();
    let polls = Cell::new(0);
    let encode_polls = Cell::new(0);
    let decode = probe(&polls, input.cancel_at);
    let encode = probe(&encode_polls, input.encode_cancel_at);
    let result = GraphArena::unmarshal_source_graph(
        input.data.as_bytes(),
        Some(&mut arena),
        Some(Cancellation::Poll(&decode)),
    )
    .and_then(|()| {
        GraphArena::marshal_source_graph(
            Some((&arena, arena.root())),
            Some(Cancellation::Poll(&encode)),
        )
    });
    let (status, result, error) = match result {
        Ok(bytes) => (
            "ok",
            Some(String::from_utf8(bytes).expect("serialized JSON is utf8")),
            None,
        ),
        Err(
            GraphJsonError::Work(error) | GraphJsonError::Preflight(PreflightError::Work(error)),
        ) if matches!(error.kind, WorkErrorKind::Cancelled(_)) => ("cancelled", None, None),
        Err(error) => ("error", None, Some(error.to_string())),
    };
    Observation {
        status,
        polls: polls.get(),
        encode_polls: encode_polls.get(),
        result,
        error,
    }
}

fn probe(polls: &Cell<usize>, cancel_at: usize) -> impl Fn() -> Option<CancelReason> {
    move || {
        polls.set(polls.get() + 1);
        (cancel_at > 0 && polls.get() >= cancel_at).then_some(CancelReason::Cancelled)
    }
}

pub(super) fn empty() -> GraphArena {
    GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    })
}
