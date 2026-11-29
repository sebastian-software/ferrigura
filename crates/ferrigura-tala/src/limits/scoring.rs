// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/poll.go.

use std::cell::Cell;

use super::{Cancellation, WorkError, WorkErrorKind};

pub(crate) const SCORING_POLL_INTERVAL: usize = 64;

/// A scoring evaluation always samples at entry and polls at source loop strides.
pub(crate) struct ScoringPoll<'a> {
    cancellation: Cancellation<'a>,
    checkpoints: Cell<usize>,
    sampled_at: Option<Cell<usize>>,
}

impl<'a> ScoringPoll<'a> {
    pub(crate) fn new(cancellation: Cancellation<'a>) -> Result<Self, WorkError> {
        let poll = Self::deferred(cancellation);
        poll.entry()?;
        Ok(poll)
    }

    pub(crate) fn deferred(cancellation: Cancellation<'a>) -> Self {
        Self {
            cancellation,
            checkpoints: Cell::new(0),
            sampled_at: matches!(cancellation, Cancellation::Signal(_)).then(|| Cell::new(0)),
        }
    }

    pub(crate) fn entry(&self) -> Result<(), WorkError> {
        let point = self.step();
        if let Some(sampled_at) = &self.sampled_at {
            sampled_at.set(point);
        }
        self.sample()
    }

    pub(crate) fn at(&self, iteration: usize) -> Result<(), WorkError> {
        if iteration.is_multiple_of(SCORING_POLL_INTERVAL) {
            return self.check();
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), WorkError> {
        let point = self.step();
        if let Some(sampled_at) = &self.sampled_at {
            if point.wrapping_sub(sampled_at.get()) < SCORING_POLL_INTERVAL {
                return Ok(());
            }
            sampled_at.set(point);
        }
        self.sample()
    }

    pub(crate) fn checkpoints(&self) -> usize {
        self.checkpoints.get()
    }

    fn step(&self) -> usize {
        let point = self.checkpoints.get().wrapping_add(1);
        self.checkpoints.set(point);
        point
    }

    fn sample(&self) -> Result<(), WorkError> {
        self.cancellation.reason().map_or(Ok(()), |reason| {
            Err(WorkError {
                location: "EdgeLength",
                kind: WorkErrorKind::Cancelled(reason),
            })
        })
    }
}

pub(crate) fn poll_slice<E>(
    length: usize,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    for _ in (0..length).step_by(SCORING_POLL_INTERVAL) {
        check()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
