// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/join.go.

use std::collections::HashSet;

use super::{GraphArena, ViewId, cluster_discovery::descendants, distance_islands::charge};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

mod geometry;
use geometry::SourceIslandGeometry;
mod shared_positions;
pub(crate) use shared_positions::SharedJoinPositions;

const STAGE: &str = "PlaceNodes";
const MAX_TRANSACTION_WORK: i64 = 1_000_000_000;
const MAX_JOIN_PASSES: usize = 1000;

/// Placement geometry shared with the other source phases. Bounds and
/// overlap own their source work charges; Join charges the translations.
pub(crate) trait IslandJoinGeometry {
    fn bounds(
        &self,
        arena: &GraphArena,
        view: ViewId,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error>;

    fn center(
        &self,
        arena: &GraphArena,
        view: ViewId,
        bodies: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Point, Error> {
        self.bounds(arena, view, bodies, work).map(box_center)
    }

    fn would_overlap(
        &self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        candidate: Point,
        exempt: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error>;

    fn translate(&self, arena: &mut GraphArena, node: usize, delta: Point) -> Result<(), Error>;
    fn shared_positions(&self) -> Option<&SharedJoinPositions<'_>> {
        None
    }
}

impl GraphArena {
    /// Joins placed islands using the same arena geometry as the source stages.
    pub(crate) fn join_source_distanced_islands(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        shared: Option<&mut WorkGuard<'_>>,
    ) -> Result<(), Error> {
        self.join_source_distanced_islands_with_shared_positions(view, cancellation, shared, &[])
    }

    /// Runs the same join when the caller knows some source nodes share a point.
    pub(crate) fn join_source_distanced_islands_with_shared_positions(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        shared_work: Option<&mut WorkGuard<'_>>,
        position_groups: &[&[usize]],
    ) -> Result<(), Error> {
        let geometry = SourceIslandGeometry::new(self, position_groups)?;
        self.join_distanced_islands(view, cancellation, shared_work, &geometry)
    }

    /// Runs the source island-joining transaction for one already placed scope.
    pub(crate) fn join_distanced_islands(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        mut shared: Option<&mut WorkGuard<'_>>,
        geometry: &impl IslandJoinGeometry,
    ) -> Result<(), Error> {
        check_context(cancellation)?;
        let current = self.view(view);
        let mut preflight = current.nodes.len();
        if let Some(work) = shared.as_deref_mut() {
            charge(work, preflight)?;
        }
        let fixed: Vec<_> = current
            .nodes
            .iter()
            .copied()
            .filter(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_some())
            .collect();
        if current.nodes.len() - fixed.len() <= 1 {
            return finish_shared(shared);
        }
        if current.edges.is_empty() {
            preflight += current.nodes.len();
            if let Some(work) = shared.as_deref_mut() {
                charge(work, current.nodes.len())?;
            }
            if !current.nodes.iter().any(|&node| {
                !self.ordered_graph.nodes[node].incident_edges.is_empty()
                    || !self.node_state[node].nears.is_empty()
            }) {
                return finish_shared(shared);
            }
        }
        if let Some(work) = shared {
            self.join_islands_with_work(view, &fixed, cancellation, work, geometry)
        } else {
            let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK)
                .map_err(WorkError::into_layout_error)?;
            charge(&mut work, preflight)?;
            self.join_islands_with_work(view, &fixed, cancellation, &mut work, geometry)
        }
    }

    fn join_islands_with_work(
        &mut self,
        view: ViewId,
        fixed: &[usize],
        cancellation: Cancellation<'_>,
        work: &mut WorkGuard<'_>,
        geometry: &impl IslandJoinGeometry,
    ) -> Result<(), Error> {
        let Some(islands) = self.distance_islands(view, 3.0 * self.view(view).cell_size, work)?
        else {
            return work.finish().map_err(WorkError::into_layout_error);
        };

        let target = if fixed.is_empty() {
            let centers = islands
                .iter()
                .map(|island| geometry.center(self, view, island, work))
                .collect::<Result<Vec<_>, _>>()?;
            join_median(&centers, work)?
        } else {
            geometry.center(self, view, fixed, work)?
        };
        let mut journal = PositionJournal::new(self, geometry.shared_positions());
        for _ in 0..MAX_JOIN_PASSES {
            check_context(cancellation)?;
            charge(work, 1 + islands.len())?;
            let mut moved = false;
            for island in &islands {
                check_context(cancellation)?;
                let fixed_origin = if fixed.is_empty() {
                    None
                } else {
                    journal.arena.join_fixed_origin(
                        view,
                        journal.arena.owning_container(island[0]),
                        work,
                    )?
                };
                let attempt = IslandStep {
                    view,
                    members: island,
                    target,
                    fixed_origin,
                };
                moved |= attempt.inch(&mut journal, geometry, work)?;
            }
            if !moved {
                break;
            }
        }
        check_context(cancellation)?;
        work.finish().map_err(WorkError::into_layout_error)?;
        journal.complete = true;
        Ok(())
    }

    fn join_fixed_origin(
        &self,
        view: ViewId,
        container: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Point>, Error> {
        for &node in &self.view(view).nodes {
            work.step().map_err(WorkError::into_layout_error)?;
            if self.owning_container(node) != container {
                continue;
            }
            if let (Some(actual), Some(fixed)) = (
                self.node_state[node].top_left,
                self.ordered_graph.nodes[node].fixed_top_left,
            ) {
                return Ok(Some(Point {
                    x: actual.x - fixed.x,
                    y: actual.y - fixed.y,
                }));
            }
        }
        Ok(None)
    }
}

struct IslandStep<'a> {
    view: ViewId,
    members: &'a [usize],
    target: Point,
    fixed_origin: Option<Point>,
}

impl IslandStep<'_> {
    fn inch(
        &self,
        journal: &mut PositionJournal<'_, '_>,
        geometry: &impl IslandJoinGeometry,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let bounds = geometry.bounds(journal.arena, self.view, self.members, work)?;
        let center = box_center(bounds);
        let distance = euclidean(center, self.target);
        let [top_left, bottom_right] = bounds;
        let length = (bottom_right.x - top_left.x).max(bottom_right.y - top_left.y);
        if distance < length / 2.0 {
            return Ok(false);
        }
        let delta_x = unit_toward(center.x, self.target.x);
        let delta_y = unit_toward(center.y, self.target.y);
        if delta_x == 0.0 && delta_y == 0.0 {
            return Err(Error::InvalidGraph);
        }
        let cell = journal.arena.view(self.view).cell_size;
        let delta = Point {
            x: delta_x * cell,
            y: delta_y * cell,
        };
        let mut blocked = false;
        let mut blocked_x = false;
        let mut blocked_y = false;
        for &node in self.members {
            let target = moved_point(journal.arena, node, delta)?;
            if !blocked {
                if let Some(origin) = self.fixed_origin {
                    blocked_x = target.x < origin.x;
                    blocked_y = target.y < origin.y;
                    blocked = blocked_x || blocked_y;
                }
                if !blocked {
                    blocked = geometry.would_overlap(
                        journal.arena,
                        self.view,
                        node,
                        target,
                        self.members,
                        work,
                    )?;
                }
            }
            journal.translate(node, delta, geometry, work)?;
        }
        if blocked {
            self.undo(journal, geometry, work, delta)?;
        }
        if delta.x != 0.0 && delta.y != 0.0 {
            if blocked_x && !blocked_y {
                return self.try_axis(journal, geometry, work, Point { x: 0.0, y: delta.y });
            }
            if blocked_y && !blocked_x {
                return self.try_axis(journal, geometry, work, Point { x: delta.x, y: 0.0 });
            }
        }
        Ok(!blocked)
    }

    fn try_axis(
        &self,
        journal: &mut PositionJournal<'_, '_>,
        geometry: &impl IslandJoinGeometry,
        work: &mut WorkGuard<'_>,
        delta: Point,
    ) -> Result<bool, Error> {
        let mut blocked = false;
        for &node in self.members {
            let target = moved_point(journal.arena, node, delta)?;
            let outside = self
                .fixed_origin
                .is_some_and(|o| target.x < o.x || target.y < o.y);
            let overlaps = outside
                || geometry.would_overlap(
                    journal.arena,
                    self.view,
                    node,
                    target,
                    self.members,
                    work,
                )?;
            blocked |= overlaps;
            journal.translate(node, delta, geometry, work)?;
        }
        if blocked {
            self.undo(journal, geometry, work, delta)?;
        }
        Ok(!blocked)
    }

    fn undo(
        &self,
        journal: &mut PositionJournal<'_, '_>,
        geometry: &impl IslandJoinGeometry,
        work: &mut WorkGuard<'_>,
        delta: Point,
    ) -> Result<(), Error> {
        let inverse = Point {
            x: -delta.x,
            y: -delta.y,
        };
        for &node in self.members {
            journal.translate(node, inverse, geometry, work)?;
        }
        Ok(())
    }
}

struct PositionJournal<'a, 'p> {
    arena: &'a mut GraphArena,
    shared_positions: Option<&'p SharedJoinPositions<'p>>,
    captured: HashSet<usize>,
    positions: Vec<(usize, Option<Point>)>,
    complete: bool,
}

impl<'a, 'p> PositionJournal<'a, 'p> {
    fn new(
        arena: &'a mut GraphArena,
        shared_positions: Option<&'p SharedJoinPositions<'p>>,
    ) -> Self {
        Self {
            arena,
            shared_positions,
            captured: HashSet::new(),
            positions: Vec::new(),
            complete: false,
        }
    }

    fn capture(&mut self, node: usize) -> bool {
        if !self.captured.insert(node) {
            return false;
        }
        self.positions
            .push((node, self.arena.node_state[node].top_left));
        true
    }

    fn translate(
        &mut self,
        node: usize,
        delta: Point,
        geometry: &impl IslandJoinGeometry,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if delta.x == 0.0 && delta.y == 0.0 {
            return Ok(());
        }
        let first_capture = self.capture(node);
        let state = &self.arena.node_state[node];
        let Some(owner) = state.graph else {
            work.step().map_err(WorkError::into_layout_error)?;
            geometry.translate(self.arena, node, delta)?;
            return work.finish().map_err(WorkError::into_layout_error);
        };
        let has_members = state.is_container
            && self
                .arena
                .containers(owner)
                .get(&Some(node))
                .is_some_and(|children| !children.is_empty())
            || state.is_cluster_vessel
                && self
                    .arena
                    .clusters(owner)
                    .get(&node)
                    .is_some_and(|id| !self.arena.cluster_records[id.0].nodes.is_empty())
            || self
                .arena
                .sequences(owner)
                .get(&node)
                .is_some_and(|id| !self.arena.sequence_records[id.0].nodes.is_empty());
        let members = if has_members {
            descendants(self.arena, owner, node, work)?
        } else {
            Vec::new()
        };
        if first_capture {
            for &member in &members {
                self.capture(member);
            }
        }
        charge(work, 1 + members.len())?;
        geometry.translate(self.arena, node, delta)
    }
}

impl Drop for PositionJournal<'_, '_> {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        for &(node, position) in self.positions.iter().rev() {
            if let Some(shared) = self.shared_positions {
                shared.set(self.arena, node, position);
            } else {
                self.arena.node_state[node].top_left = position;
            }
        }
    }
}

fn check_context(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn finish_shared(work: Option<&mut WorkGuard<'_>>) -> Result<(), Error> {
    work.map_or(Ok(()), |work| {
        work.finish().map_err(WorkError::into_layout_error)
    })
}

fn moved_point(arena: &GraphArena, node: usize, delta: Point) -> Result<Point, Error> {
    let old = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    Ok(Point {
        x: old.x + delta.x,
        y: old.y + delta.y,
    })
}

fn box_center([top_left, bottom_right]: [Point; 2]) -> Point {
    Point {
        x: top_left.x + (bottom_right.x - top_left.x) / 2.0,
        y: top_left.y + (bottom_right.y - top_left.y) / 2.0,
    }
}

fn join_median(points: &[Point], work: &mut WorkGuard<'_>) -> Result<Point, Error> {
    let count = points.len();
    charge(work, 2 * count)?;
    let mut width = 1;
    while width < count {
        charge(work, 2 * count)?;
        if width > count / 2 {
            break;
        }
        width *= 2;
    }
    if points.is_empty() {
        return Err(Error::InvalidGraph);
    }
    let (mut x, mut y): (Vec<_>, Vec<_>) = points.iter().map(|p| (p.x, p.y)).unzip();
    let median = |items: &mut [f64]| {
        items.sort_unstable_by(f64::total_cmp);
        let middle = items.len() / 2;
        if items.len().is_multiple_of(2) {
            (items[middle] + items[middle - 1]) / 2.0
        } else {
            items[middle]
        }
    };
    Ok(Point {
        x: median(&mut x),
        y: median(&mut y),
    })
}

fn euclidean(first: Point, second: Point) -> f64 {
    let x = first.x - second.x;
    let y = first.y - second.y;
    if x == 0.0 {
        return y.abs();
    }
    if y == 0.0 {
        return x.abs();
    }
    (x * x + y * y).sqrt()
}

fn unit_toward(start: f64, end: f64) -> f64 {
    if start < end {
        1.0
    } else if start > end {
        -1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
