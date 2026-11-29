// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{Error, SourceRouteGuard};
use crate::layout_graph::source_views::route_stage::proof::SourceRouteStageScenario;
use crate::limits::{CancelReason, Cancellation};

/// Positioned graph and selected tunnel endpoint slots.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTunnelScenario {
    fixture: SourceRouteStageScenario,
    endpoints: [usize; 2],
    filter_short: bool,
}

#[derive(Serialize)]
struct TunnelResult {
    status: &'static str,
    used: u64,
    polls: usize,
    horizontal: Option<bool>,
    ranges: Option<Vec<[String; 2]>>,
}

/// Observes source tunnel visibility, exact ranges, and guard behavior.
///
/// # Errors
/// Returns an error for malformed fixture metadata.
pub fn source_tunnel_checkpoints(
    inputs: Vec<SourceTunnelScenario>,
) -> Result<impl Serialize, Error> {
    inputs
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceTunnelScenario) -> Result<TunnelResult, Error> {
    let (arena, view) = input.fixture.arena()?;
    let polls = Cell::new(0);
    let cancel = || {
        let current = polls.get() + 1;
        polls.set(current);
        (input.fixture.cancel_at != 0 && current >= input.fixture.cancel_at)
            .then_some(CancelReason::Cancelled)
    };
    let mut used = 0;
    let result = SourceRouteGuard::new(Cancellation::Poll(&cancel), input.fixture.limit).and_then(
        |mut work| {
            let result =
                arena.source_tunnel_ranges(view, input.endpoints, input.filter_short, &mut work);
            used = work.used();
            result
        },
    );
    let status = match &result {
        Ok(_) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    let ranges = result.ok().flatten();
    let horizontal = ranges.as_ref().map(|ranges| ranges.horizontal);
    let ranges = ranges.map(|ranges| {
        ranges
            .spans
            .into_iter()
            .map(|span| [span.start, span.end].map(|value| format!("{:016x}", value.to_bits())))
            .collect()
    });
    Ok(TunnelResult {
        status,
        used,
        polls: polls.get(),
        horizontal,
        ranges,
    })
}
