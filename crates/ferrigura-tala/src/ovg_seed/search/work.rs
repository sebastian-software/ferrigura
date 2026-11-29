// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_guard.go.

use crate::Error;
use crate::limits::Cancellation;

use super::super::flat_search::work::RouteScan;

const POLL_STRIDE: u64 = 1024;

/// Work budget and cancellation for one weighted visibility search.
pub struct RouteSearchWork<'a> {
    cancellation: Cancellation<'a>,
    used: u64,
    limit: u64,
    next_check: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct RouteSearchProgress {
    used: u64,
    limit: u64,
    next_check: u64,
}

impl<'a> RouteSearchWork<'a> {
    pub(crate) const fn progress(&self) -> RouteSearchProgress {
        RouteSearchProgress {
            used: self.used,
            limit: self.limit,
            next_check: self.next_check,
        }
    }

    pub(crate) const fn resume(
        progress: RouteSearchProgress,
        cancellation: Cancellation<'a>,
    ) -> Self {
        Self {
            cancellation,
            used: progress.used,
            limit: progress.limit,
            next_check: progress.next_check,
        }
    }

    /// Starts a new search.
    ///
    /// # Errors
    /// Returns cancellation before charging or allocating search state.
    pub fn new(limit: u64, cancellation: Cancellation<'a>) -> Result<Self, Error> {
        let work = Self {
            cancellation,
            used: 0,
            limit,
            next_check: POLL_STRIDE,
        };
        work.check()?;
        Ok(work)
    }

    /// Returns the units successfully charged.
    #[must_use]
    pub const fn used(&self) -> u64 {
        self.used
    }

    /// Observes cancellation without charging work.
    ///
    /// # Errors
    /// Returns cancellation if the caller signalled it.
    pub fn check(&self) -> Result<(), Error> {
        match self.cancellation {
            Cancellation::Signal(check) | Cancellation::Poll(check) if check().is_some() => {
                Err(Error::Cancelled)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn bind(&mut self, cancellation: Cancellation<'a>) -> Result<(), Error> {
        self.cancellation = cancellation;
        self.check()?;
        self.next_check = self.used.wrapping_add(POLL_STRIDE);
        Ok(())
    }

    pub(crate) fn has_signal(&self) -> bool {
        matches!(self.cancellation, Cancellation::Signal(_))
    }

    /// Charges the next unit, polling before advancing.
    ///
    /// # Errors
    /// Returns cancellation or a work limit without consuming a rejected unit.
    pub fn step(&mut self) -> Result<(), Error> {
        self.step_and_charge(|_| Ok(()))
    }

    pub(crate) fn step_and_charge(
        &mut self,
        charge: impl FnOnce(u64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !matches!(self.cancellation, Cancellation::Signal(_)) || self.used >= self.next_check {
            self.check()?;
            self.next_check = self.used.wrapping_add(POLL_STRIDE);
        }
        if self.used >= self.limit {
            self.check()?;
            return Err(Error::WorkLimit);
        }
        self.used += 1;
        charge(1)
    }

    /// Charges a scan as consecutive calls to `step`, including its first
    /// rejected unit and the check locations of a signalled context.
    ///
    /// # Errors
    /// Returns a work limit or cancellation at the first unsuccessful step.
    pub fn step_many(&mut self, units: u64) -> Result<(), Error> {
        if units == 0 {
            return Ok(());
        }
        if !matches!(self.cancellation, Cancellation::Signal(_)) {
            for _ in 0..units {
                self.step()?;
            }
            return Ok(());
        }

        let accepted = units.min(self.limit.saturating_sub(self.used));
        let exhausted = accepted < units;
        let last = self.used + (accepted - u64::from(!exhausted));
        let mut check_at = self.used.max(self.next_check);
        while check_at <= last {
            let Some(next) = check_at.checked_add(POLL_STRIDE) else {
                // A wrapped poll boundary makes each remaining entry poll.
                let charged = check_at - self.used;
                self.used = check_at;
                return (charged..units).try_for_each(|_| self.step());
            };
            if let Err(error) = self.check() {
                self.used = check_at;
                return Err(error);
            }
            self.next_check = next;
            check_at = next;
        }
        self.used += accepted;
        if exhausted {
            self.check()?;
            return Err(Error::WorkLimit);
        }
        Ok(())
    }

    /// Reserves a bulk operation before it gets access to scratch or geometry.
    ///
    /// # Errors
    /// Returns a work limit or cancellation. Cancellation takes precedence
    /// over a rejected charge.
    pub fn add(&mut self, units: u64) -> Result<(), Error> {
        self.add_and_charge(units, |_| Ok(()))
    }

    pub(crate) fn add_and_charge(
        &mut self,
        units: u64,
        charge: impl FnOnce(u64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.used > self.limit || units > self.limit - self.used {
            self.check()?;
            return Err(Error::WorkLimit);
        }
        self.used += units;
        charge(units)?;
        if !matches!(self.cancellation, Cancellation::Signal(_))
            || units == 0
            || self.used >= self.next_check
        {
            self.check()?;
            self.next_check = self.used.wrapping_add(POLL_STRIDE);
        }
        Ok(())
    }

    /// Reserves the product of two search dimensions.
    ///
    /// # Errors
    /// Returns work exhaustion for overflow or an unaffordable reservation.
    /// Cancellation takes precedence over overflow.
    pub fn reserve_product(&mut self, left: u64, right: u64) -> Result<(), Error> {
        self.reserve(left.checked_mul(right))
    }

    /// Reserves the sum of two search dimensions.
    ///
    /// # Errors
    /// Returns work exhaustion for overflow or an unaffordable reservation.
    /// Cancellation takes precedence over overflow.
    pub fn reserve_sum(&mut self, left: u64, right: u64) -> Result<(), Error> {
        self.reserve(left.checked_add(right))
    }

    fn reserve(&mut self, units: Option<u64>) -> Result<(), Error> {
        let Some(units) = units else {
            self.check()?;
            return Err(Error::WorkLimit);
        };
        self.add(units)
    }

    pub(super) fn with_remaining<T>(
        &mut self,
        operation: impl FnOnce(&mut usize) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let before = usize::try_from(self.limit - self.used).map_err(|_| Error::WorkLimit)?;
        let mut remaining = before;
        let result = operation(&mut remaining);
        let charged = before.checked_sub(remaining).ok_or(Error::InvalidGraph)?;
        self.add(u64::try_from(charged).map_err(|_| Error::WorkLimit)?)?;
        result
    }
}

impl RouteScan for RouteSearchWork<'_> {
    fn add(&mut self, units: usize) -> Result<(), Error> {
        self.add(u64::try_from(units).map_err(|_| Error::WorkLimit)?)
    }

    fn step(&mut self) -> Result<(), Error> {
        self.step()
    }

    fn steps(&mut self, count: usize) -> Result<(), Error> {
        self.step_many(u64::try_from(count).map_err(|_| Error::WorkLimit)?)
    }

    fn check(&self) -> Result<(), Error> {
        self.check()
    }
}

#[cfg(test)]
mod tests;
