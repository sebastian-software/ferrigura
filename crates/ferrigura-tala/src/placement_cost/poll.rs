// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/poll.go.

use std::cell::Cell;

use crate::context::{Cancellation, Cancelled};

pub(crate) const SCORING_POLL_INTERVAL: usize = 64;
pub(crate) const EDGE_LENGTH_CHUNK_NODES: usize = 8;
pub(crate) const EDGE_LENGTH_WORKER_PANIC: &str = "TALA EdgeLength worker invariant failure";

pub(crate) fn edge_length_worker_count(nodes: usize, processors: usize) -> usize {
    match nodes {
        0 => 0,
        1..=10 => 1,
        _ => nodes.min(processors.max(1)),
    }
}

pub(crate) fn edge_length_helper_count(nodes: usize, edges: usize, processors: usize) -> usize {
    const MIN_PARALLEL_WORK: usize = 128;
    const WORK_PER_HELPER: usize = 96;
    let work = nodes.saturating_add(edges);
    if edge_length_worker_count(nodes, processors) <= 1 || work < MIN_PARALLEL_WORK {
        return 0;
    }
    (work / WORK_PER_HELPER)
        .min(processors - 1)
        .min(nodes.div_ceil(EDGE_LENGTH_CHUNK_NODES) - 1)
}

/// A scoring evaluation always samples at entry and polls at source loop strides.
pub(crate) struct ScoringPoll<'a> {
    cancellation: Cancellation<'a>,
    checkpoints: Cell<usize>,
    sampled_at: Option<Cell<usize>>,
}

impl<'a> ScoringPoll<'a> {
    pub(crate) fn new(cancellation: Cancellation<'a>) -> Result<Self, Cancelled> {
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

    pub(crate) fn entry(&self) -> Result<(), Cancelled> {
        let point = self.step();
        if let Some(sampled_at) = &self.sampled_at {
            sampled_at.set(point);
        }
        self.sample()
    }

    pub(crate) fn at(&self, iteration: usize) -> Result<(), Cancelled> {
        if iteration.is_multiple_of(SCORING_POLL_INTERVAL) {
            return self.check();
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<(), Cancelled> {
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

    #[inline]
    pub(crate) fn is_exact_poll(&self) -> bool {
        matches!(self.cancellation, Cancellation::Poll(_))
    }

    fn step(&self) -> usize {
        let point = self.checkpoints.get().wrapping_add(1);
        self.checkpoints.set(point);
        point
    }

    fn sample(&self) -> Result<(), Cancelled> {
        self.cancellation.reason().map_or(Ok(()), |reason| {
            Err(Cancelled {
                location: "EdgeLength",
                reason,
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
