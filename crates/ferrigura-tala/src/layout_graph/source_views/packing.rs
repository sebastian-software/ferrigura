// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,guard}.go.

use super::{GraphArena, ViewId};
use crate::Error;
use crate::layout_graph::geometry::NODE_GAP;
use crate::limits::{WorkError, WorkGuard};

mod candidates;
mod controller;
mod inventory;
mod partition;
mod route_estimates;
mod routed;
mod routed_container;
mod score;
mod sync_groups;
mod wrap;

#[cfg(test)]
mod atomicity_tests;
#[cfg(test)]
mod ordering_test;
#[cfg(test)]
mod tests;

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}
