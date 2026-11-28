// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_stage_guard.go.

use crate::Error;
use crate::limits::{Cancellation, WorkError, WorkGuard};

use super::super::grid::charge;

const CHECK_STRIDE: usize = 1_024;

pub(crate) trait RouteScan {
    fn add(&mut self, amount: usize) -> Result<(), Error>;

    fn step(&mut self) -> Result<(), Error> {
        self.add(1)
    }
}

impl RouteScan for usize {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        charge(self, amount)
    }
}

impl RouteScan for WorkGuard<'_> {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        let units = i64::try_from(amount).map_err(|_| Error::WorkLimit)?;
        WorkGuard::add(self, units).map_err(WorkError::into_layout_error)
    }

    fn step(&mut self) -> Result<(), Error> {
        WorkGuard::step(self).map_err(WorkError::into_layout_error)
    }
}

pub(super) struct GuardedScan<'work, 'context> {
    remaining: &'work mut usize,
    limit: usize,
    cancellation: Cancellation<'context>,
}

impl<'work, 'context> GuardedScan<'work, 'context> {
    pub(super) fn new(remaining: &'work mut usize, cancellation: Cancellation<'context>) -> Self {
        let limit = *remaining;
        Self {
            remaining,
            limit,
            cancellation,
        }
    }

    pub(super) fn cancellation(&self) -> Cancellation<'context> {
        self.cancellation
    }

    pub(super) fn check(&self) -> Result<(), Error> {
        match self.cancellation {
            Cancellation::Signal(check) | Cancellation::Poll(check) if check().is_some() => {
                Err(Error::Cancelled)
            }
            _ => Ok(()),
        }
    }
}

impl RouteScan for GuardedScan<'_, '_> {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        let remaining = *self.remaining;
        let Some(next) = remaining.checked_sub(amount) else {
            self.check()?;
            return Err(Error::WorkLimit);
        };
        *self.remaining = next;
        if amount == 0
            || (self.limit - remaining) / CHECK_STRIDE != (self.limit - next) / CHECK_STRIDE
        {
            self.check()?;
        }
        Ok(())
    }
}
