// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/poll.go.

use std::cell::Cell;

use super::{Cancellation, WorkError, WorkGuard};

pub(crate) const SCORING_POLL_INTERVAL: usize = 64;

/// A scoring evaluation always samples at entry and polls at source loop strides.
pub(crate) struct ScoringPoll<'a> {
    guard: WorkGuard<'a>,
    signal_pending: Option<Cell<usize>>,
}

impl<'a> ScoringPoll<'a> {
    pub(crate) fn new(cancellation: Cancellation<'a>) -> Result<Self, WorkError> {
        Ok(Self {
            guard: WorkGuard::new(cancellation, "EdgeLength", i64::MAX)?,
            signal_pending: matches!(cancellation, Cancellation::Signal(_)).then(|| Cell::new(0)),
        })
    }

    pub(crate) fn at(&self, iteration: usize) -> Result<(), WorkError> {
        if iteration.is_multiple_of(SCORING_POLL_INTERVAL) {
            return self.check();
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), WorkError> {
        if let Some(pending) = &self.signal_pending {
            pending.set(pending.get() + 1);
            if pending.get() < SCORING_POLL_INTERVAL {
                return Ok(());
            }
            pending.set(0);
        }
        self.guard.check()
    }
}
