// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,guard}.go.

use super::{GraphArena, ViewId};
use crate::Error;
use crate::limits::{WorkError, WorkGuard};

mod inventory;
mod partition;

#[cfg(test)]
mod tests;

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

fn finish(work: &WorkGuard<'_>) -> Result<(), Error> {
    work.finish().map_err(WorkError::into_layout_error)
}
