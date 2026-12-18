// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg_edge_router,turns,tuning}.go and lib/geo/math.go.

use crate::fast_hash::FastHashSet;
use crate::limits::Cancellation;
use crate::{Error, NodeGeometry, Point};

use super::flat_search::work::RouteScan;
use super::priority_queue::{EntryId, Popped, PriorityQueue};
use super::scratch_pool::{MAX_POOLED_ROUTE_SEARCH_NODES, RouteScratchPool};
use super::slingshot::{Incident, VisibilityAdjacency};

mod work;
pub(crate) use work::RouteSearchProgress;
pub use work::RouteSearchWork;

pub const BASICALLY_INFINITY: f64 = 10_000_000.0;
const IDEAL_TURN_AXIS_TOLERANCE: f64 = 4.0;
const IDEAL_TURN_MULTIPLIER: f64 = 0.98;
const IDEAL_TURN_EVEN_CLUSTER_MULTIPLIER: f64 = 0.10;
const PRECISION: f64 = 0.0001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TurnAxis {
    X(f64),
    Y(f64),
}

#[must_use]
pub fn ideal_turn_axes(source: &NodeGeometry, target: &NodeGeometry) -> Vec<TurnAxis> {
    let mut result = Vec::with_capacity(2);
    let right = source.x + source.width;
    let target_right = target.x + target.width;
    if target_right < source.x {
        result.push(TurnAxis::X((source.x + target_right) / 2.0));
    } else if right < target.x {
        result.push(TurnAxis::X((target.x + right) / 2.0));
    }
    let bottom = source.y + source.height;
    let target_bottom = target.y + target.height;
    if target_bottom < source.y {
        result.push(TurnAxis::Y((source.y + target_bottom) / 2.0));
    } else if bottom < target.y {
        result.push(TurnAxis::Y((target.y + bottom) / 2.0));
    }
    result
}

/// Turn costs shared by forward search and route reconstruction.
pub struct TurnPolicy<'a> {
    pub axes: &'a [TurnAxis],
    pub cost: f64,
    pub even_arranged_source_cluster: bool,
}

impl TurnPolicy<'_> {
    pub(crate) fn add_to(
        &self,
        distance: f64,
        point: Point,
        work: &mut impl RouteScan,
    ) -> Result<f64, Error> {
        let multiplier = self.guarded_multiplier(point, work)?;
        // Go 1.27 contracts the multiply-add on arm64. Its baseline amd64
        // target uses separate operations and rounds the product first.
        #[cfg(target_arch = "aarch64")]
        let total = self.cost.mul_add(multiplier, distance);
        #[cfg(not(target_arch = "aarch64"))]
        let total = distance + self.cost * multiplier;
        Ok(total)
    }

    /// # Errors
    /// Returns a work limit when the axis checks exhaust the search budget.
    pub fn multiplier(&self, point: Point, work: &mut usize) -> Result<f64, Error> {
        self.guarded_multiplier(point, work)
    }

    fn guarded_multiplier(&self, point: Point, work: &mut impl RouteScan) -> Result<f64, Error> {
        for axis in self.axes {
            work.step()?;
            let distance = match axis {
                TurnAxis::X(value) => (point.x - value).abs(),
                TurnAxis::Y(value) => (point.y - value).abs(),
            };
            if distance <= IDEAL_TURN_AXIS_TOLERANCE {
                return Ok(if self.even_arranged_source_cluster {
                    IDEAL_TURN_EVEN_CLUSTER_MULTIPLIER
                } else {
                    IDEAL_TURN_MULTIPLIER
                });
            }
        }
        Ok(1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Transition {
    pub from: usize,
    pub to: usize,
    pub link: usize,
    pub previous: Option<usize>,
    pub from_horizontal: bool,
}

pub(crate) trait SearchVisibility {
    fn vertex_count(&self) -> usize;
    fn point(&self, node: usize) -> Point;
    fn incidents(&self, node: usize) -> impl Iterator<Item = Incident>;
}

impl SearchVisibility for VisibilityAdjacency<'_> {
    fn vertex_count(&self) -> usize {
        self.vertex_count()
    }

    fn point(&self, node: usize) -> Point {
        self.vertex(node).point
    }

    fn incidents(&self, node: usize) -> impl Iterator<Item = Incident> {
        self.incidents(node).iter().copied()
    }
}

pub(crate) trait WeightedPolicy<W> {
    fn begin_node(&mut self, _node: usize, _work: &mut W) -> Result<(), Error> {
        Ok(())
    }

    fn before_reconstruct(&mut self, _work: &mut W) -> Result<(), Error> {
        Ok(())
    }

    fn transition(&mut self, transition: Transition, work: &mut W) -> Result<Option<f64>, Error>;
}

impl<W, F: FnMut(Transition, &mut W) -> Result<Option<f64>, Error>> WeightedPolicy<W> for F {
    fn transition(&mut self, transition: Transition, work: &mut W) -> Result<Option<f64>, Error> {
        self(transition, work)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchRoute {
    pub vertices: Vec<usize>,
    pub cost: f64,
}

#[derive(Clone, Copy)]
struct Arrival {
    distance: f64,
    entry: Option<EntryId>,
    previous: Option<usize>,
}

impl Default for Arrival {
    fn default() -> Self {
        Self {
            distance: f64::INFINITY,
            entry: None,
            previous: None,
        }
    }
}

/// Reusable two-arrival state for one sequential routing flavor.
#[derive(Default)]
pub struct SearchScratch {
    arrivals: Vec<Option<[Arrival; 2]>>,
    touched: Vec<usize>,
    queue: PriorityQueue,
}

static ROUTE_SEARCH_SCRATCH: RouteScratchPool<SearchScratch> = RouteScratchPool::new();

/// The weighted router owns its search buffers until its flavor finishes.
#[derive(Default)]
pub(crate) struct RouterSearchScratch(Option<SearchScratch>);

impl RouterSearchScratch {
    pub(crate) fn get(&mut self) -> &mut SearchScratch {
        self.0.get_or_insert_with(|| ROUTE_SEARCH_SCRATCH.take())
    }
}

impl Drop for RouterSearchScratch {
    fn drop(&mut self) {
        if let Some(scratch) = self.0.take() {
            scratch.release(&ROUTE_SEARCH_SCRATCH);
        }
    }
}

impl SearchScratch {
    fn retainable(&self) -> bool {
        [
            self.arrivals.capacity(),
            self.touched.capacity(),
            self.queue.storage(),
        ]
        .into_iter()
        .all(|capacity| capacity <= MAX_POOLED_ROUTE_SEARCH_NODES)
    }

    fn release(mut self, pool: &RouteScratchPool<Self>) {
        if self.retainable() {
            // A different flavor starts without prepared state and pays its
            // first-search work even if it has the same visibility size.
            self.arrivals.clear();
            self.touched.clear();
            self.queue.reset();
            pool.put(self);
        }
    }

    /// Visits the two states of every reachable visibility vertex in the
    /// reference queue order. The transition callback supplies the reference
    /// cost or rejects a move under the current route and endpoint policy.
    ///
    /// # Errors
    /// Returns a work limit when the search budget is exhausted and an
    /// invalid graph error for invalid vertices or inconsistent state.
    pub fn find(
        &mut self,
        graph: &VisibilityAdjacency<'_>,
        endpoints: [usize; 2],
        turns: &TurnPolicy<'_>,
        work: &mut usize,
        mut transition_cost: impl FnMut(Transition, &mut usize) -> Result<Option<f64>, Error>,
    ) -> Result<Option<SearchRoute>, Error> {
        let mut budget = RouteSearchWork::new(
            u64::try_from(*work).map_err(|_| Error::WorkLimit)?,
            Cancellation::None,
        )?;
        let result = self.find_guarded(
            graph,
            endpoints,
            turns,
            &mut budget,
            |transition, budget| {
                budget.with_remaining(|remaining| transition_cost(transition, remaining))
            },
        );
        *work -= usize::try_from(budget.used()).map_err(|_| Error::WorkLimit)?;
        result
    }

    /// Searches the same weighted graph with a signalled or polled cancellation
    /// context. The transition callback can charge the live search budget.
    ///
    /// # Errors
    /// Returns cancellation, rejected work, or invalid graph state.
    pub fn find_guarded(
        &mut self,
        graph: &VisibilityAdjacency<'_>,
        endpoints: [usize; 2],
        turns: &TurnPolicy<'_>,
        work: &mut RouteSearchWork<'_>,
        transition_cost: impl FnMut(Transition, &mut RouteSearchWork<'_>) -> Result<Option<f64>, Error>,
    ) -> Result<Option<SearchRoute>, Error> {
        self.find_with_scan(graph, endpoints, turns, work, transition_cost)
    }

    pub(super) fn find_with_scan<W: RouteScan>(
        &mut self,
        graph: &VisibilityAdjacency<'_>,
        endpoints: [usize; 2],
        turns: &TurnPolicy<'_>,
        work: &mut W,
        mut transition_cost: impl FnMut(Transition, &mut W) -> Result<Option<f64>, Error>,
    ) -> Result<Option<SearchRoute>, Error> {
        work.check()?;
        let count = graph.vertex_count();
        if endpoints.iter().any(|&node| node >= count) {
            return Err(Error::InvalidGraph);
        }
        self.prepare(count, work)?;
        let route = self.walk_prepared(graph, endpoints, turns, work, &mut transition_cost)?;
        work.check()?;
        Ok(route)
    }

    pub(crate) fn walk_prepared<W: RouteScan>(
        &mut self,
        graph: &impl SearchVisibility,
        endpoints: [usize; 2],
        turns: &TurnPolicy<'_>,
        work: &mut W,
        policy: &mut impl WeightedPolicy<W>,
    ) -> Result<Option<SearchRoute>, Error> {
        let [source, target] = endpoints;
        let count = graph.vertex_count();
        if source >= count || target >= count || self.arrivals.len() != count {
            return Err(Error::InvalidGraph);
        }
        self.context(source);
        self.queue.push_guarded(source, false, 0.0, work)?;
        self.queue.push_guarded(source, true, 0.0, work)?;
        while !self.queue.is_empty() {
            work.step()?;
            let popped = self.queue.pop_guarded(work)?;
            let Popped {
                node,
                horizontal,
                priority,
                ..
            } = popped;
            if node == target {
                policy.before_reconstruct(work)?;
                let vertices = self.reconstruct(graph, endpoints, turns, work)?;
                return Ok(Some(SearchRoute {
                    vertices,
                    cost: priority,
                }));
            }
            let previous = self.context(node)[usize::from(horizontal)].previous;
            policy.begin_node(node, work)?;
            let current = graph.point(node);
            for Incident { neighbor, link } in graph.incidents(node) {
                work.step()?;
                if Some(neighbor) == previous {
                    continue;
                }
                let next = graph.point(neighbor);
                let direction = usize::from(next.y == current.y);
                if self.arrivals[neighbor]
                    .is_some_and(|arrivals| priority >= arrivals[direction].distance)
                {
                    continue;
                }
                let transition = Transition {
                    from: node,
                    to: neighbor,
                    link,
                    previous,
                    from_horizontal: horizontal,
                };
                if let Some(cost) = policy.transition(transition, work)? {
                    self.relax(popped, neighbor, direction, priority + cost, work)?;
                }
            }
        }
        Ok(None)
    }

    pub(crate) fn prepare(&mut self, count: usize, work: &mut impl RouteScan) -> Result<(), Error> {
        if self.arrivals.len() != count {
            work.add(count.checked_mul(4).ok_or(Error::WorkLimit)?)?;
            self.arrivals.clear();
            self.arrivals.resize(count, None);
        } else {
            work.add(self.touched.len().checked_mul(3).ok_or(Error::WorkLimit)?)?;
            for &node in &self.touched {
                self.arrivals[node] = None;
            }
        }
        self.touched.clear();
        self.queue.reset();
        Ok(())
    }

    fn context(&mut self, index: usize) -> &mut [Arrival; 2] {
        if self.arrivals[index].is_none() {
            self.touched.push(index);
        }
        self.arrivals[index].get_or_insert_with(Default::default)
    }

    fn relax(
        &mut self,
        popped: Popped,
        neighbor: usize,
        axis: usize,
        distance: f64,
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        let old = self.context(neighbor)[axis];
        if distance.partial_cmp(&old.distance) != Some(std::cmp::Ordering::Less) {
            return Ok(());
        }
        let horizontal = axis == 1;
        if let Some(previous) = old.previous {
            let previous_distance = self.context(previous)[axis].distance;
            self.queue
                .push_guarded(previous, horizontal, previous_distance, work)?;
        }
        let entry = if let Some(entry) = old.entry {
            self.queue.decrease_guarded(entry, distance, work)?;
            entry
        } else {
            self.queue
                .push_guarded(neighbor, horizontal, distance, work)?
        };
        self.context(neighbor)[axis] = Arrival {
            distance,
            entry: Some(entry),
            previous: Some(popped.node),
        };
        Ok(())
    }

    fn reconstruct(
        &self,
        graph: &impl SearchVisibility,
        endpoints: [usize; 2],
        turns: &TurnPolicy<'_>,
        work: &mut impl RouteScan,
    ) -> Result<Vec<usize>, Error> {
        let [source, target] = endpoints;
        let mut sequence = Vec::new();
        let mut visited: Option<FastHashSet<usize>> = None;
        let mut current = Some(target);
        let mut previous = None;
        while let Some(node) = current {
            work.step()?;
            if let Some(seen) = &mut visited {
                if !seen.insert(node) {
                    break;
                }
            } else if sequence.contains(&node) {
                break;
            } else if sequence.len() >= 16 {
                let mut seen: FastHashSet<usize> = sequence.iter().copied().collect();
                seen.insert(node);
                visited = Some(seen);
            }
            sequence.push(node);
            let arrivals = self.arrivals[node].ok_or(Error::InvalidGraph)?;
            let [vertical, horizontal] = arrivals;
            let use_vertical = vertical.previous.is_some()
                && (horizontal.previous.is_none() || vertical.distance < horizontal.distance);
            let (chosen, alternate) = if use_vertical {
                (vertical, horizontal)
            } else {
                (horizontal, vertical)
            };
            let mut next = chosen.previous;
            if let Some(before) = previous.filter(|_| next.is_some_and(|next| next != source)) {
                let point = graph.point(node);
                let before = graph.point(before);
                let would_turn = if use_vertical {
                    before.y == point.y
                } else {
                    before.x == point.x
                };
                if would_turn {
                    let with_turn = turns.add_to(chosen.distance, point, work)?;
                    if precision_greater(with_turn, alternate.distance)
                        && alternate.distance < BASICALLY_INFINITY
                        && alternate.previous.is_some()
                    {
                        next = alternate.previous;
                    }
                }
            }
            previous = current;
            current = next;
        }
        work.steps(sequence.len() / 2)?;
        sequence.reverse();
        Ok(sequence)
    }
}

fn precision_greater(left: f64, right: f64) -> bool {
    (left - right).abs().partial_cmp(&PRECISION) != Some(std::cmp::Ordering::Less)
        && left.partial_cmp(&right) != Some(std::cmp::Ordering::Less)
}

#[cfg(test)]
mod tests;
