// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/limits/work.go.

use std::fmt;

mod optimization;
pub use optimization::{
    MAX_OPTIMIZATION_WORK_UNITS, OptimizationError, OptimizationErrorKind, OptimizationWorkGuard,
};

const ERROR_POLL_STRIDE: i64 = 64;
const SIGNAL_POLL_STRIDE: i64 = 1024;

pub const MAX_ENGINE_WORK_UNITS: i64 = (10_000 + 50_000) * 1024;
pub const MAX_PLACE_TREES_WORK_UNITS: i64 = 68_000_000;

/// Cancellation can be signalled directly or exposed only by an error poll.
#[derive(Clone, Copy)]
pub enum Cancellation<'a> {
    None,
    Signal(&'a dyn Fn() -> Option<CancelReason>),
    Poll(&'a dyn Fn() -> Option<CancelReason>),
}

impl Cancellation<'_> {
    fn reason(self) -> Option<CancelReason> {
        match self {
            Self::None => None,
            Self::Signal(error) | Self::Poll(error) => error(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelReason {
    Cancelled,
    DeadlineExceeded,
}

impl fmt::Display for CancelReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Cancelled => "context canceled",
            Self::DeadlineExceeded => "context deadline exceeded",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkErrorKind {
    NegativeLimit,
    NegativeCharge,
    Limit(i64),
    Cancelled(CancelReason),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkError {
    pub location: &'static str,
    pub kind: WorkErrorKind,
}

impl fmt::Display for WorkError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            WorkErrorKind::NegativeLimit => {
                write!(
                    out,
                    "TALA {} work limit must not be negative",
                    self.location
                )
            }
            WorkErrorKind::NegativeCharge => {
                write!(
                    out,
                    "TALA {} work charge must not be negative",
                    self.location
                )
            }
            WorkErrorKind::Limit(limit) => {
                write!(out, "TALA {} work exceeds limit {limit}", self.location)
            }
            WorkErrorKind::Cancelled(reason) => write!(out, "{}: {reason}", self.location),
        }
    }
}

impl std::error::Error for WorkError {}

/// Signed work accounting for one complete solver operation.
pub struct WorkGuard<'a> {
    cancellation: Cancellation<'a>,
    location: &'static str,
    used: i64,
    limit: i64,
    stride_mask: i64,
}

impl<'a> WorkGuard<'a> {
    /// Starts a new operation and immediately checks cancellation.
    ///
    /// # Errors
    /// Returns an error for a negative limit or cancelled operation.
    pub fn new(
        cancellation: Cancellation<'a>,
        location: &'static str,
        limit: i64,
    ) -> Result<Self, WorkError> {
        if limit < 0 {
            return Err(WorkError {
                location,
                kind: WorkErrorKind::NegativeLimit,
            });
        }
        let stride = match cancellation {
            Cancellation::Signal(_) => SIGNAL_POLL_STRIDE,
            Cancellation::None | Cancellation::Poll(_) => ERROR_POLL_STRIDE,
        };
        let guard = Self {
            cancellation,
            location,
            used: 0,
            limit,
            stride_mask: stride - 1,
        };
        guard.finish()?;
        Ok(guard)
    }

    /// Charges one work unit.
    ///
    /// # Errors
    /// Returns an error if the charge exceeds the limit or reaches a cancelled poll.
    pub fn step(&mut self) -> Result<(), WorkError> {
        self.used = self.used.wrapping_add(1);
        if self.used > self.limit {
            return Err(self.error(WorkErrorKind::Limit(self.limit)));
        }
        if self.used & self.stride_mask == 0 {
            self.check()?;
        }
        Ok(())
    }

    /// Charges multiple units and polls when the accepted interval crosses a stride.
    ///
    /// # Errors
    /// Returns an error for negative or excessive work, or an observed cancellation.
    pub fn add(&mut self, units: i64) -> Result<(), WorkError> {
        if units < 0 {
            return Err(self.error(WorkErrorKind::NegativeCharge));
        }
        let previous = self.used;
        let stride = self.stride_mask + 1;
        if units > self.limit || previous > self.limit.wrapping_sub(units) {
            self.used = self.limit.wrapping_add(1);
            if previous <= self.limit && previous / stride != self.limit / stride {
                self.check()?;
            }
            return Err(self.error(WorkErrorKind::Limit(self.limit)));
        }

        self.used = previous.wrapping_add(units);
        if self.used % stride == 0 || previous / stride != self.used / stride {
            self.check()?;
        }
        Ok(())
    }

    /// Checks cancellation without changing the work count.
    ///
    /// # Errors
    /// Returns an error if cancellation has occurred.
    pub fn check(&self) -> Result<(), WorkError> {
        self.cancellation.reason().map_or(Ok(()), |reason| {
            Err(self.error(WorkErrorKind::Cancelled(reason)))
        })
    }

    /// Checks cancellation at the end of an operation.
    ///
    /// # Errors
    /// Returns an error if cancellation has occurred.
    pub fn finish(&self) -> Result<(), WorkError> {
        self.check()
    }

    /// Changes the ceiling and preserves all consumed work.
    pub const fn set_limit(&mut self, limit: i64) {
        self.limit = limit;
    }

    /// Returns the charged work or the first rejected charge.
    pub const fn used(&self) -> i64 {
        self.used
    }

    const fn error(&self, kind: WorkErrorKind) -> WorkError {
        WorkError {
            location: self.location,
            kind,
        }
    }
}

#[cfg(test)]
mod tests;
