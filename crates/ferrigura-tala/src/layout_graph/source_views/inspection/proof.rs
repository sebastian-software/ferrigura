// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::source_views::label_placement::proof::SourcePlaceLabelScenario;
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInspectScenario {
    fixture: SourcePlaceLabelScenario,
    limit: i64,
    cancel_at: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    used: i64,
    polls: usize,
    counts: Option<[i64; 4]>,
    metrics: Option<[String; 3]>,
}

/// Compares diagnostic counts, metric bits and work with the pinned source inspector.
///
/// # Errors
/// Rejects invalid fixture data before entering the inspector.
pub fn source_inspect_checkpoints(
    inputs: Vec<SourceInspectScenario>,
) -> Result<serde_json::Value, Error> {
    let scenarios = inputs
        .into_iter()
        .map(|input| {
            let arena = input.fixture.arena()?;
            let polls = Cell::new(0);
            let check = || {
                polls.set(polls.get() + 1);
                (input.cancel_at != 0 && polls.get() >= input.cancel_at)
                    .then_some(CancelReason::Cancelled)
            };
            let cancellation = Cancellation::Poll(&check);
            let mut used = 0;
            let result =
                arena.source_inspect(arena.root(), cancellation, input.limit, |work| used = work);
            let status = match result {
                Ok(_) => "ok",
                Err(Error::Cancelled) => "cancelled",
                Err(Error::WorkLimit) => "limit",
                Err(_) => "invalid",
            };
            let result = result.ok();
            Ok(Observation {
                status,
                used,
                polls: polls.get(),
                counts: result.as_ref().map(|metrics| {
                    [
                        metrics.node_overlaps,
                        metrics.route_obstructions,
                        metrics.text_occlusions,
                        metrics.interior_crossings,
                    ]
                }),
                metrics: result.as_ref().map(|metrics| {
                    [
                        metrics.crossings as f64,
                        metrics.detour,
                        metrics.route_length,
                    ]
                    .map(|value| format!("{:016x}", value.to_bits()))
                }),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_value(scenarios).map_err(|_| Error::InvalidGraph)
}
