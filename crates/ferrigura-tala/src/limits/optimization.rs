// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/limits/optimization.go.

use std::fmt;

use super::{CancelReason, Cancellation};

const STRIDE: u64 = 64;
pub const MAX_OPTIMIZATION_WORK_UNITS: u64 = 250_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OptimizationErrorKind {
    MissingContext,
    ArithmeticOverflow,
    Limit(u64),
    Cancelled(CancelReason),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OptimizationError {
    pub location: &'static str,
    pub kind: OptimizationErrorKind,
}

impl fmt::Display for OptimizationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        const RESOURCE: &str = "TALA optimization resource limit exceeded";
        match self.kind {
            OptimizationErrorKind::MissingContext => {
                write!(out, "TALA {} requires a context", self.location)
            }
            OptimizationErrorKind::ArithmeticOverflow => {
                write!(
                    out,
                    "{RESOURCE}: {} work arithmetic overflow",
                    self.location
                )
            }
            OptimizationErrorKind::Limit(limit) => {
                write!(
                    out,
                    "{RESOURCE}: TALA {} work exceeds limit {limit}",
                    self.location
                )
            }
            OptimizationErrorKind::Cancelled(reason) => write!(out, "{}: {reason}", self.location),
        }
    }
}

impl std::error::Error for OptimizationError {}

impl OptimizationError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        use crate::Error;
        match self.kind {
            OptimizationErrorKind::MissingContext => Error::InvalidGraph,
            OptimizationErrorKind::ArithmeticOverflow | OptimizationErrorKind::Limit(_) => {
                Error::WorkLimit
            }
            OptimizationErrorKind::Cancelled(_) => Error::Cancelled,
        }
    }
}

/// Unsigned work accounting for hierarchy and placement optimization.
pub struct OptimizationWorkGuard<'a> {
    cancellation: Cancellation<'a>,
    location: &'static str,
    used: u64,
    limit: u64,
    block_end: u64,
}

impl<'a> OptimizationWorkGuard<'a> {
    /// Starts a new optimization and checks cancellation before accepting work.
    ///
    /// # Errors
    /// Returns a cancellation error if the operation has been cancelled.
    pub fn new(
        cancellation: Cancellation<'a>,
        location: &'static str,
        limit: u64,
    ) -> Result<Self, OptimizationError> {
        let guard = Self::without_initial_poll(cancellation, location, limit);
        guard.finish()?;
        Ok(guard)
    }

    /// Acquires a stack-owned guard for a short-lived optimization.
    ///
    /// # Errors
    /// Returns a setup or cancellation error.
    pub fn acquire(
        cancellation: Option<Cancellation<'a>>,
        location: &'static str,
        limit: u64,
    ) -> Result<Self, OptimizationError> {
        let cancellation = Self::require_context(cancellation, location)?;
        Self::new(cancellation, location, limit)
    }

    /// Reuses the same storage for a new optimization.
    ///
    /// # Errors
    /// Returns a setup or cancellation error. The previous operation is
    /// discarded even when the new operation cannot start.
    pub fn reset(
        &mut self,
        cancellation: Option<Cancellation<'a>>,
        location: &'static str,
        limit: u64,
    ) -> Result<(), OptimizationError> {
        *self = Self::uncancellable("", 0);
        let cancellation = Self::require_context(cancellation, location)?;
        *self = Self::without_initial_poll(cancellation, location, limit);
        self.finish()
    }

    fn require_context(
        cancellation: Option<Cancellation<'a>>,
        location: &'static str,
    ) -> Result<Cancellation<'a>, OptimizationError> {
        cancellation.ok_or(OptimizationError {
            location,
            kind: OptimizationErrorKind::MissingContext,
        })
    }

    pub(crate) const fn uncancellable(location: &'static str, limit: u64) -> Self {
        Self::without_initial_poll(Cancellation::None, location, limit)
    }

    const fn without_initial_poll(
        cancellation: Cancellation<'a>,
        location: &'static str,
        limit: u64,
    ) -> Self {
        Self {
            cancellation,
            location,
            used: 0,
            limit,
            block_end: if limit < STRIDE { limit } else { STRIDE - 1 },
        }
    }

    /// Charges one work unit.
    ///
    /// # Errors
    /// Returns a limit, arithmetic-overflow or cancellation error.
    pub fn step(&mut self) -> Result<(), OptimizationError> {
        if self.used < self.block_end {
            self.used += 1;
            return Ok(());
        }
        self.add_slow(1)
    }

    /// Charges work and polls when the accepted interval crosses the stride.
    ///
    /// # Errors
    /// Returns a limit, arithmetic-overflow or cancellation error.
    pub fn add(&mut self, amount: u64) -> Result<(), OptimizationError> {
        if amount.wrapping_sub(1) < self.block_end - self.used {
            self.used += amount;
            return Ok(());
        }
        self.add_slow(amount)
    }

    fn add_slow(&mut self, amount: u64) -> Result<(), OptimizationError> {
        if amount == 0 {
            return self.check();
        }
        let previous = self.used;
        let next = previous
            .checked_add(amount)
            .ok_or_else(|| self.error(OptimizationErrorKind::ArithmeticOverflow))?;
        if next > self.limit {
            return Err(self.error(OptimizationErrorKind::Limit(self.limit)));
        }
        self.used = next;
        self.block_end = self.limit.min(next | (STRIDE - 1));
        if previous / STRIDE != next / STRIDE {
            self.check()?;
        }
        Ok(())
    }

    /// Charges the checked product of two work dimensions.
    ///
    /// # Errors
    /// Returns a limit, arithmetic-overflow or cancellation error.
    pub fn add_product(&mut self, a: u64, b: u64) -> Result<(), OptimizationError> {
        self.add(
            a.checked_mul(b)
                .ok_or_else(|| self.error(OptimizationErrorKind::ArithmeticOverflow))?,
        )
    }

    /// Charges the comparison bound of a sort.
    ///
    /// # Errors
    /// Returns a limit, arithmetic-overflow or cancellation error.
    pub fn add_sort(&mut self, length: i64) -> Result<(), OptimizationError> {
        if length <= 1 {
            return self.check();
        }
        let length = length.unsigned_abs();
        self.add_product(length, u64::from((length - 1).ilog2()) + 1)
    }

    /// Checks cancellation without charging work.
    ///
    /// # Errors
    /// Returns a cancellation error if cancellation has occurred.
    pub fn check(&self) -> Result<(), OptimizationError> {
        self.cancellation.reason().map_or(Ok(()), |reason| {
            Err(self.error(OptimizationErrorKind::Cancelled(reason)))
        })
    }

    /// Checks cancellation at the end of the optimization.
    ///
    /// # Errors
    /// Returns a cancellation error if cancellation has occurred.
    pub fn finish(&self) -> Result<(), OptimizationError> {
        self.check()
    }

    /// Returns accepted work, including charges that observed cancellation.
    pub const fn used(&self) -> u64 {
        self.used
    }

    /// Returns the operation name used in diagnostics.
    pub const fn location(&self) -> &'static str {
        self.location
    }

    const fn error(&self, kind: OptimizationErrorKind) -> OptimizationError {
        OptimizationError {
            location: self.location,
            kind,
        }
    }
}

#[cfg(test)]
mod tests;
