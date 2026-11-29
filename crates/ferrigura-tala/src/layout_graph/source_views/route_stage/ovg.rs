// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_resource,ovg_fastpath}.go.

use super::{CONTEXT_STRIDE, SourceRouteGuard};
use crate::layout_graph::source_views::cluster_optimization::source_mul_add;
use crate::limits::Cancellation;
use crate::{Error, Point};

mod boundary;
mod build;
mod connection_sweep;
mod edge_fill;
mod existing_routes;
mod fast_geometry;
pub(crate) mod hierarchy;
mod intersections;
pub(crate) mod ports;
pub(crate) mod post_sweep;
#[cfg(test)]
mod tests;
mod tunnels;

pub(crate) const MAX_OVG_WORK: u64 = 250_000_000;
const MAX_INTERSECTION_CANDIDATES: u64 = 1_000_000;
const MAX_OVG_NODES: u64 = 200_000;
const MAX_OVG_EDGES: u64 = 500_000;

#[derive(Clone, Copy)]
pub(crate) struct OvgBuildLimits {
    pub(crate) candidates: u64,
    pub(crate) nodes: u64,
    pub(crate) edges: u64,
    pub(crate) work: u64,
}

impl Default for OvgBuildLimits {
    fn default() -> Self {
        Self {
            candidates: MAX_INTERSECTION_CANDIDATES,
            nodes: MAX_OVG_NODES,
            edges: MAX_OVG_EDGES,
            work: MAX_OVG_WORK,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum OvgResource {
    Candidates,
    Nodes,
    Edges,
}

/// One set of OVG resource counters shared across the stage's components.
pub(crate) struct SourceOvgBuild<'a> {
    cancellation: Cancellation<'a>,
    limits: OvgBuildLimits,
    candidates: u64,
    nodes: u64,
    edges: u64,
    work: u64,
    pending_stage_work: u64,
    stage_room: Option<u64>,
    #[cfg(test)]
    literal_steps: bool,
}

impl<'a> SourceOvgBuild<'a> {
    pub(crate) fn usage(&self) -> [u64; 4] {
        [self.candidates, self.nodes, self.edges, self.work]
    }

    pub(crate) fn new(
        cancellation: Cancellation<'a>,
        limits: OvgBuildLimits,
        stage: &SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        Self::initialize(cancellation, limits, Some(stage.limit() - stage.used()))
    }

    pub(crate) fn without_stage(
        cancellation: Cancellation<'a>,
        limits: OvgBuildLimits,
    ) -> Result<Self, Error> {
        Self::initialize(cancellation, limits, None)
    }

    fn initialize(
        cancellation: Cancellation<'a>,
        limits: OvgBuildLimits,
        stage_room: Option<u64>,
    ) -> Result<Self, Error> {
        let build = Self {
            cancellation,
            limits,
            candidates: 0,
            nodes: 0,
            edges: 0,
            work: 0,
            pending_stage_work: 0,
            stage_room,
            #[cfg(test)]
            literal_steps: false,
        };
        build.check()?;
        Ok(build)
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.cancellation.reason().is_some() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    pub(crate) fn flush(&mut self, stage: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
        if self.pending_stage_work == 0 {
            return Ok(());
        }
        let amount = std::mem::take(&mut self.pending_stage_work);
        self.charge_stage(stage, amount)
    }

    pub(crate) fn reserve(&mut self, resource: OvgResource, amount: u64) -> Result<(), Error> {
        self.check()?;
        let (current, limit) = match resource {
            OvgResource::Candidates => (&mut self.candidates, self.limits.candidates),
            OvgResource::Nodes => (&mut self.nodes, self.limits.nodes),
            OvgResource::Edges => (&mut self.edges, self.limits.edges),
        };
        *current = current
            .checked_add(amount)
            .filter(|&next| next <= limit)
            .ok_or(Error::WorkLimit)?;
        Ok(())
    }

    pub(crate) fn step(&mut self, stage: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
        if matches!(self.cancellation, Cancellation::Signal(_))
            && self.work < self.limits.work
            && !(self.work + 1).is_multiple_of(CONTEXT_STRIDE)
        {
            self.sync_stage_room(stage);
            if self
                .stage_room
                .is_none_or(|room| self.pending_stage_work < room)
            {
                self.work += 1;
                if self.stage_room.is_some() {
                    self.pending_stage_work += 1;
                }
                return Ok(());
            }
        }
        self.reserve_work(stage, 1)
    }

    pub(crate) fn step_many(
        &mut self,
        stage: &mut SourceRouteGuard<'_>,
        mut count: u64,
    ) -> Result<(), Error> {
        #[cfg(test)]
        if self.literal_steps {
            return (0..count).try_for_each(|_| self.step(stage));
        }
        while count != 0 {
            if matches!(self.cancellation, Cancellation::Signal(_)) && self.work < self.limits.work
            {
                self.sync_stage_room(stage);
                let batch = count
                    .min(self.limits.work - self.work)
                    .min(CONTEXT_STRIDE - 1 - self.work % CONTEXT_STRIDE)
                    .min(
                        self.stage_room
                            .map_or(u64::MAX, |room| room - self.pending_stage_work),
                    );
                if batch != 0 {
                    self.work += batch;
                    if self.stage_room.is_some() {
                        self.pending_stage_work += batch;
                    }
                    count -= batch;
                    continue;
                }
            }
            self.step(stage)?;
            count -= 1;
        }
        Ok(())
    }

    pub(crate) fn reserve_sort(
        &mut self,
        stage: &mut SourceRouteGuard<'_>,
        length: usize,
    ) -> Result<(), Error> {
        if length < 2 {
            return self.check();
        }
        let levels = usize::BITS - (length - 1).leading_zeros();
        let work = (length as u64)
            .checked_mul(u64::from(levels))
            .ok_or(Error::WorkLimit)?;
        self.reserve_work(stage, work)
    }

    pub(crate) fn reserve_work(
        &mut self,
        stage: &mut SourceRouteGuard<'_>,
        amount: u64,
    ) -> Result<(), Error> {
        self.flush(stage)?;
        let Some(next) = self
            .work
            .checked_add(amount)
            .filter(|&work| work <= self.limits.work)
        else {
            self.check()?;
            return Err(Error::WorkLimit);
        };
        if !matches!(self.cancellation, Cancellation::Signal(_))
            || amount == 0
            || self.work / CONTEXT_STRIDE != next / CONTEXT_STRIDE
        {
            self.check()?;
        }
        self.work = next;
        self.charge_stage(stage, amount)
    }

    fn sync_stage_room(&mut self, stage: &SourceRouteGuard<'_>) {
        if self.pending_stage_work == 0
            && let Some(room) = self.stage_room.as_mut()
        {
            *room = stage.limit() - stage.used();
        }
    }

    fn charge_stage(&mut self, stage: &mut SourceRouteGuard<'_>, amount: u64) -> Result<(), Error> {
        let Some(room) = self.stage_room.as_mut() else {
            return Ok(());
        };
        let result = stage.add(amount);
        *room = stage.limit() - stage.used();
        result
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EdgeCapacityError {
    EdgeCount,
    EdgeCapacityOverflow,
    AllocationCapacity,
}

fn checked_edge_capacity(
    existing: u64,
    nodes: u64,
    horizontal_lines: u64,
    vertical_lines: u64,
    edge_limit: u64,
    int_limit: u64,
) -> Result<usize, EdgeCapacityError> {
    if existing > edge_limit {
        return Err(EdgeCapacityError::EdgeCount);
    }
    // Every eligible node appears once in both sweeps. Each line excludes
    // its first node from the upper bound on new links.
    let overflow = EdgeCapacityError::EdgeCapacityOverflow;
    let twice_nodes = nodes.checked_mul(2).ok_or(overflow)?;
    let lines = horizontal_lines
        .checked_add(vertical_lines)
        .ok_or(overflow)?;
    let additional = twice_nodes.checked_sub(lines).ok_or(overflow)?;
    let capacity = existing
        .checked_add(additional)
        .ok_or(overflow)?
        .min(edge_limit);
    if capacity > int_limit {
        return Err(EdgeCapacityError::AllocationCapacity);
    }
    usize::try_from(capacity).map_err(|_| EdgeCapacityError::AllocationCapacity)
}

/// Pinned Go geo.EuclideanDistance, including its one-axis fast paths.
pub(crate) fn source_ovg_distance(first: Point, second: Point) -> f64 {
    let [dx, dy] = [first.x - second.x, first.y - second.y];
    if dx == 0.0 {
        dy.abs()
    } else if dy == 0.0 {
        dx.abs()
    } else {
        source_mul_add(dy, dy, dx * dx).sqrt()
    }
}
