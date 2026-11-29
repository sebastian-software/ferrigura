// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_search_guard.go.

use std::sync::Mutex;

use super::graph::MAX_EDGE_ROUTING_WORK;
use super::{Error, SourceRouteGuard, SourceRouteWork};
use crate::limits::Cancellation;
use crate::ovg_seed::{RouteScan, search::RouteSearchWork};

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

    fn charge(&self, units: u64) -> Result<(), Error> {
        self.stage
            .lock()
            .map_err(|_| Error::InvalidGraph)?
            .add(units)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteLimit {
    Flavor,
    Aggregate,
}

pub(crate) struct SourceRouteSearchWork<'work, 'aggregate, 'stage, 'context> {
    local: RouteSearchWork<'context>,
    cancellation: Cancellation<'context>,
    aggregate: Option<&'work SourceRouteSearchBudget<'aggregate, 'stage>>,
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
            aggregate,
            defer_aggregate,
            aggregate_charged: 0,
            limit_refused: None,
        })
    }

    pub(crate) fn bind(&mut self) -> Result<(), Error> {
        self.local.bind(self.cancellation)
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

    fn step_unit(&mut self) -> Result<(), Error> {
        self.record_charge(|local, charge| local.step_and_charge(charge))
    }

    fn add_units(&mut self, units: u64) -> Result<(), Error> {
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
            if !self.defer_aggregate
                && let Some(aggregate) = self.aggregate
            {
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
        if self.aggregate.is_some() && !self.defer_aggregate {
            return (0..count).try_for_each(|_| self.step_unit());
        }
        let result = self.local.step_many(count as u64);
        if matches!(result, Err(Error::WorkLimit)) {
            self.limit_refused = Some(RouteLimit::Flavor);
        }
        result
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
