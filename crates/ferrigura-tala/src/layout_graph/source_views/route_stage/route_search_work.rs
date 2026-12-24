// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_guard.go.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use super::graph::MAX_EDGE_ROUTING_WORK;
use super::{CONTEXT_STRIDE, Error, SourceRouteGuard, SourceRouteWork};
use crate::limits::Cancellation;
use crate::ovg_seed::{
    RouteScan,
    search::{RouteSearchProgress, RouteSearchWork},
};

pub(crate) const MAX_ROUTE_SEARCH_WORK: u64 = 120_000_000;

/// Each flavor owns its work meter. A stage can also charge those meters to
/// one caller-supplied aggregate while the flavors run independently.
pub(crate) struct SourceRouteSearchBudget<'a, 'stage> {
    stage: Mutex<&'a mut SourceRouteGuard<'stage>>,
    production_envelope: bool,
}

impl<'a, 'stage> SourceRouteSearchBudget<'a, 'stage> {
    pub(crate) fn new(stage: &'a mut SourceRouteGuard<'stage>) -> Self {
        let production_envelope = stage.limit() == MAX_EDGE_ROUTING_WORK;
        Self {
            stage: Mutex::new(stage),
            production_envelope,
        }
    }

    pub(super) fn worker_budget<'stop>(
        &self,
        outer_cancelled: &'stop AtomicBool,
    ) -> WorkerBudget<'stop> {
        let stage = self.stage.lock().expect("route search stage budget");
        WorkerBudget {
            outer_cancelled,
            limit: stage.limit,
            used: AtomicU64::new(stage.used),
            limit_refused: AtomicBool::new(stage.limit_refused),
        }
    }

    pub(super) fn collect_worker_budget(&self, detached: WorkerBudget<'_>) {
        let mut stage = self.stage.lock().expect("route search stage budget");
        stage.used = detached.used.into_inner();
        stage.limit_refused = detached.limit_refused.into_inner();
    }

    fn charge(&self, units: u64) -> Result<(), Error> {
        self.stage
            .lock()
            .map_err(|_| Error::InvalidGraph)?
            .add(units)
    }
}

/// The worker round shares only the aggregate allowance and the caller's
/// cancellation signal. Worker-specific cancellation stays in the local meter.
pub(super) struct WorkerBudget<'stop> {
    outer_cancelled: &'stop AtomicBool,
    limit: u64,
    used: AtomicU64,
    limit_refused: AtomicBool,
}

impl WorkerBudget<'_> {
    fn charge(&self, units: u64) -> Result<(), Error> {
        let mut previous = self.used.load(Ordering::Relaxed);
        loop {
            if units > self.limit - previous {
                self.check()?;
                self.limit_refused.store(true, Ordering::Relaxed);
                return Err(Error::WorkLimit);
            }
            let current = previous + units;
            match self.used.compare_exchange_weak(
                previous,
                current,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Err(observed) => previous = observed,
                Ok(_) => {
                    if units == 0 || previous / CONTEXT_STRIDE != current / CONTEXT_STRIDE {
                        return self.check();
                    }
                    return Ok(());
                }
            }
        }
    }

    fn check(&self) -> Result<(), Error> {
        if self.outer_cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Aggregate<'work, 'aggregate, 'stage> {
    Origin(&'work SourceRouteSearchBudget<'aggregate, 'stage>),
    Worker(&'work WorkerBudget<'work>),
}

impl Aggregate<'_, '_, '_> {
    fn charge(self, units: u64) -> Result<(), Error> {
        match self {
            Self::Origin(budget) => budget.charge(units),
            Self::Worker(budget) => budget.charge(units),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SearchProgress {
    local: RouteSearchProgress,
    defer_aggregate: bool,
    aggregate_charged: u64,
    limit_refused: Option<RouteLimit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteLimit {
    Flavor,
    Aggregate,
}

pub(crate) struct SourceRouteSearchWork<'work, 'aggregate, 'stage, 'context> {
    local: RouteSearchWork<'context>,
    cancellation: Cancellation<'context>,
    aggregate: Option<Aggregate<'work, 'aggregate, 'stage>>,
    defer_aggregate: bool,
    aggregate_charged: u64,
    limit_refused: Option<RouteLimit>,
}

impl<'work, 'aggregate, 'stage, 'context>
    SourceRouteSearchWork<'work, 'aggregate, 'stage, 'context>
{
    pub(crate) fn new(
        limit: u64,
        cancellation: Cancellation<'context>,
        aggregate: Option<&'work SourceRouteSearchBudget<'aggregate, 'stage>>,
    ) -> Result<Self, Error> {
        let defer_aggregate = aggregate.is_some_and(|stage| stage.production_envelope)
            && limit == MAX_ROUTE_SEARCH_WORK;
        Ok(Self {
            local: RouteSearchWork::new(limit, cancellation)?,
            cancellation,
            aggregate: aggregate.map(Aggregate::Origin),
            defer_aggregate,
            aggregate_charged: 0,
            limit_refused: None,
        })
    }

    pub(super) fn progress(&self) -> SearchProgress {
        SearchProgress {
            local: self.local.progress(),
            defer_aggregate: self.defer_aggregate,
            aggregate_charged: self.aggregate_charged,
            limit_refused: self.limit_refused,
        }
    }

    pub(super) fn resume_at_origin(
        progress: SearchProgress,
        cancellation: Cancellation<'context>,
        aggregate: Option<&'work SourceRouteSearchBudget<'aggregate, 'stage>>,
    ) -> Self {
        Self::resume(progress, cancellation, aggregate.map(Aggregate::Origin))
    }

    pub(super) fn resume_in_worker(
        progress: SearchProgress,
        cancellation: Cancellation<'context>,
        aggregate: Option<&'work WorkerBudget<'work>>,
    ) -> Self {
        Self::resume(progress, cancellation, aggregate.map(Aggregate::Worker))
    }

    fn resume(
        progress: SearchProgress,
        cancellation: Cancellation<'context>,
        aggregate: Option<Aggregate<'work, 'aggregate, 'stage>>,
    ) -> Self {
        Self {
            local: RouteSearchWork::resume(progress.local, cancellation),
            cancellation,
            aggregate,
            defer_aggregate: progress.defer_aggregate,
            aggregate_charged: progress.aggregate_charged,
            limit_refused: progress.limit_refused,
        }
    }

    pub(crate) fn bind(&mut self) -> Result<(), Error> {
        self.local.bind(self.cancellation)
    }

    pub(super) fn run_bound<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if let Err(error) = self.bind() {
            let _ = self.finish();
            return Err(error);
        }
        let result = catch_unwind(AssertUnwindSafe(|| operation(self)));
        let finished = self.finish();
        match result {
            Ok(result) => finished.and(result),
            // In Go the bound worker defers Finish even when generateRoutes panics.
            Err(payload) => resume_unwind(payload),
        }
    }

    pub(crate) fn used(&self) -> u64 {
        self.local.used()
    }

    pub(crate) fn limit_refused(&self) -> Option<RouteLimit> {
        self.limit_refused
    }

    pub(crate) fn has_signal(&self) -> bool {
        self.local.has_signal()
    }

    pub(crate) fn finish(&mut self) -> Result<(), Error> {
        let pending = self.local.used() - self.aggregate_charged;
        if self.defer_aggregate && pending != 0 {
            let aggregate = self.aggregate.expect("deferred work has a stage aggregate");
            if let Err(error) = aggregate.charge(pending) {
                if matches!(error, Error::WorkLimit) {
                    self.limit_refused = Some(RouteLimit::Aggregate);
                }
                return Err(error);
            }
            self.aggregate_charged = self.local.used();
        }
        self.local.check()
    }

    pub(crate) fn reserve_product(&mut self, a: u64, b: u64) -> Result<(), Error> {
        let Some(units) = a.checked_mul(b) else {
            self.local.check()?;
            self.limit_refused = Some(RouteLimit::Flavor);
            return Err(Error::WorkLimit);
        };
        self.add_units(units)
    }

    /// Whether the stage sees no charge before [`Self::finish`].
    fn charges_locally(&self) -> bool {
        self.defer_aggregate || self.aggregate.is_none()
    }

    fn record_local(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        if matches!(result, Err(Error::WorkLimit)) {
            self.limit_refused = Some(RouteLimit::Flavor);
        }
        result
    }

    fn step_unit(&mut self) -> Result<(), Error> {
        if self.charges_locally() {
            let result = self.local.step();
            return self.record_local(result);
        }
        self.record_charge(|local, charge| local.step_and_charge(charge))
    }

    fn add_units(&mut self, units: u64) -> Result<(), Error> {
        if self.charges_locally() {
            let result = self.local.add(units);
            return self.record_local(result);
        }
        self.record_charge(|local, charge| local.add_and_charge(units, charge))
    }

    fn record_charge(
        &mut self,
        operation: impl FnOnce(
            &mut RouteSearchWork<'context>,
            &mut dyn FnMut(u64) -> Result<(), Error>,
        ) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut locus = RouteLimit::Flavor;
        let mut charge = |units| {
            if let Some(aggregate) = self.aggregate {
                let added = aggregate.charge(units);
                if matches!(added, Err(Error::WorkLimit)) {
                    locus = RouteLimit::Aggregate;
                }
                return added;
            }
            Ok(())
        };
        let result = operation(&mut self.local, &mut charge);
        if matches!(result, Err(Error::WorkLimit)) {
            self.limit_refused = Some(locus);
        }
        result
    }
}

impl RouteScan for SourceRouteSearchWork<'_, '_, '_, '_> {
    fn add(&mut self, units: usize) -> Result<(), Error> {
        self.add_units(units as u64)
    }

    fn step(&mut self) -> Result<(), Error> {
        self.step_unit()
    }

    fn steps(&mut self, count: usize) -> Result<(), Error> {
        if !self.charges_locally() {
            return (0..count).try_for_each(|_| self.step_unit());
        }
        let result = self.local.step_many(count as u64);
        self.record_local(result)
    }

    fn check(&self) -> Result<(), Error> {
        self.local.check()
    }
}

impl SourceRouteWork for SourceRouteSearchWork<'_, '_, '_, '_> {
    fn step(&mut self) -> Result<(), Error> {
        self.step_unit()
    }

    fn add(&mut self, units: u64) -> Result<(), Error> {
        self.add_units(units)
    }

    fn check(&self) -> Result<(), Error> {
        self.local.check()
    }
}
