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

#[derive(Debug, Eq, PartialEq)]
pub(super) enum RouteStageFailure {
    Routing(Error),
    Inspection(Error),
}

impl From<Error> for RouteStageFailure {
    fn from(error: Error) -> Self {
        Self::Routing(error)
    }
}

pub(super) fn optional_stage(result: Result<(), RouteStageFailure>) -> Result<(), Error> {
    match result {
        Ok(()) | Err(RouteStageFailure::Routing(Error::WorkLimit)) => Ok(()),
        Err(RouteStageFailure::Routing(error) | RouteStageFailure::Inspection(error)) => Err(error),
    }
}

/// Metadata of the positioned graph. Empty flag tables represent a graph
/// without curves or nodes indexed in the tree workspace.
#[derive(Clone, Copy, Default)]
pub struct RouteInventory<'a> {
    /// Ordered incidence. Indices outside the active route slice identify
    /// reachable routes owned by another scope.
    pub node_edges: Option<&'a [Vec<usize>]>,
    pub curved_edges: &'a [bool],
    pub tree_nodes: &'a [bool],
}

impl RouteInventory<'_> {
    pub(super) fn matches(self, nodes: usize, edges: usize) -> bool {
        self.node_edges
            .is_none_or(|incidence| incidence.len() == nodes)
            && (self.curved_edges.is_empty() || self.curved_edges.len() == edges)
            && (self.tree_nodes.is_empty() || self.tree_nodes.len() == nodes)
    }

    pub(super) fn curved(self, route: usize) -> bool {
        self.curved_edges.get(route).copied().unwrap_or(false)
    }

    pub(super) fn touches_tree(self, owners: [usize; 2]) -> bool {
        owners
            .into_iter()
            .any(|node| self.tree_nodes.get(node).copied().unwrap_or(false))
    }

    pub(super) fn is_closed(self, edges: usize, work: &mut impl RouteScan) -> Result<bool, Error> {
        if let Some(incidence) = self.node_edges {
            for &incident in incidence.iter().flatten() {
                work.step()?;
                if incident >= edges {
                    return Ok(false);
                }
            }
        }
        Ok(true)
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
