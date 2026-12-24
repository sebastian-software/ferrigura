// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{postprocess,balance_route_guard}.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::Arrangement;
use crate::layout_graph::geometry::{go_max, go_min};

mod bounds;

use super::super::{cost::source_add_product, sorting::stable_sort};
use bounds::{CachedBounds, Range};

const SEGMENT_SPACING_BUFFER: f64 = 40.0;
const UNBOUNDED_SEGMENT_MOVE: f64 = 100.0;

#[derive(Clone, Copy)]
pub(super) enum Axis {
    X,
    Y,
}

impl Axis {
    fn coordinate(self, point: Point) -> f64 {
        match self {
            Axis::X => point.x,
            Axis::Y => point.y,
        }
    }

    fn along(self, point: Point) -> f64 {
        match self {
            Axis::X => point.y,
            Axis::Y => point.x,
        }
    }

    pub(super) fn shift(self, point: &mut Point, position: f64) {
        match self {
            Axis::X => point.x = position,
            Axis::Y => point.y = position,
        }
    }

    fn body_sides(self, body: crate::geometry::Box) -> [[Point; 2]; 2] {
        let tl = Point {
            x: body.x,
            y: body.y,
        };
        let br = Point {
            x: body.right(),
            y: body.bottom(),
        };
        let tr = Point { x: br.x, y: tl.y };
        let bl = Point { x: tl.x, y: br.y };
        match self {
            Self::X => [[tl, bl], [tr, br]],
            Self::Y => [[tl, tr], [bl, br]],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Rail {
    pub(super) edge: usize,
    pub(super) ends: [usize; 2],
}

impl Rail {
    fn points(self, arena: &GraphArena) -> [Point; 2] {
        self.ends
            .map(|index| arena.balance_points(self.edge)[index])
    }

    fn set(self, arena: &mut GraphArena, axis: Axis, position: f64) {
        let route = arena
            .edge_routes
            .get_mut(&self.edge)
            .expect("validated route");
        for index in self.ends {
            axis.shift(&mut route[index], position);
        }
    }
}

#[derive(Clone, Copy)]
enum Lock {
    Body([Point; 2]),
    Edge(Rail),
}

impl Lock {
    fn points(self, arena: &GraphArena) -> [Point; 2] {
        match self {
            Self::Body(points) => points,
            Self::Edge(rail) => rail.points(arena),
        }
    }
}

pub(super) struct BalanceAxis<'a> {
    arena: &'a mut GraphArena,
    view: ViewId,
    axis: Axis,
    all: Vec<Rail>,
    special: Vec<Rail>,
    moving: Vec<Rail>,
    done: FastHashSet<Rail>,
    locks: Vec<Lock>,
}

impl<'a> BalanceAxis<'a> {
    pub(super) fn new(
        arena: &'a mut GraphArena,
        view: ViewId,
        axis: Axis,
        regular: &[usize],
        special: &[usize],
        approaches: &FastHashSet<(usize, usize)>,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        let mut locks = Vec::new();
        for &slot in &arena.view(view).nodes {
            guard.step()?;
            let body = arena.node_box(slot)?.ok_or(Error::InvalidGraph)?;
            locks.extend(axis.body_sides(body).map(Lock::Body));
        }
        let all = collect_rails(arena, axis, regular, guard)?;
        let mut moving = Vec::new();
        let mut special_locks = Vec::new();
        for &rail in &all {
            if rail
                .ends
                .iter()
                .any(|&end| approaches.contains(&(rail.edge, end)))
            {
                special_locks.push(rail);
                continue;
            }
            let [start, end] = rail.points(arena);
            let start_fixed = connects_unit_node(arena, view, start, guard)?;
            let end_fixed = connects_unit_node(arena, view, end, guard)?;
            if !start_fixed && !end_fixed {
                moving.push(rail);
            }
        }
        let special = collect_rails(arena, axis, special, guard)?;
        for &rail in &special {
            guard.step()?;
            special_locks.push(rail);
        }
        let mut done = FastHashSet::default();
        for &rail in &moving {
            for &other in &special_locks {
                guard.step()?;
                if shares(axis, rail.points(arena), other.points(arena)) {
                    done.insert(rail);
                    special_locks.push(rail);
                    break;
                }
            }
        }
        locks.extend(special_locks.into_iter().map(Lock::Edge));
        Ok(Self {
            arena,
            view,
            axis,
            all,
            special,
            moving,
            done,
            locks,
        })
    }

    pub(super) fn balance(mut self, guard: &mut SourceRouteGuard<'_>) -> Result<(), Error> {
        let mut prior_locks = Vec::new();
        let mut bounds = vec![CachedBounds::default(); self.moving.len()];
        while self.done.len() != self.moving.len() {
            guard.step()?;
            let members = self.minimal_range(&mut bounds, &mut prior_locks, guard)?;
            for &start in &members.1 {
                guard.step()?;
                if self.done.contains(&start) {
                    continue;
                }
                let batch = self.batch(start, &members.1, guard)?;
                self.balance_batch(batch, members.0, guard)?;
            }
        }
        Ok(())
    }

    fn minimal_range(
        &self,
        bounds: &mut [CachedBounds],
        prior_locks: &mut Vec<[Point; 2]>,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(Range, Vec<Rail>), Error> {
        let mut known = prior_locks.len();
        for (index, &lock) in self.locks.iter().enumerate() {
            guard.step()?;
            let points = lock.points(self.arena);
            if index == prior_locks.len() {
                prior_locks.push(points);
            } else if prior_locks[index] != points {
                prior_locks[index] = points;
                known = 0;
            }
        }
        let mut minimum = Range::UNBOUNDED;
        let mut ranges = Vec::new();
        for (&rail, cached) in self.moving.iter().zip(bounds) {
            guard.step()?;
            if self.done.contains(&rail) {
                continue;
            }
            let points = rail.points(self.arena);
            let range = cached
                .update(points, prior_locks, known, guard)?
                .bounded_by(self.axis.coordinate(points[0]));
            if range.length() < minimum.length() {
                minimum = range;
            }
            ranges.push((rail, range));
        }
        let members = ranges
            .into_iter()
            .filter_map(|(rail, range)| (range == minimum).then_some(rail))
            .collect();
        Ok((minimum, members))
    }

    fn batch(
        &self,
        seed: Rail,
        range_members: &[Rail],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Rail>, Error> {
        let anchor = seed.points(self.arena);
        let mut batch = vec![seed];
        let mut selected = FastHashSet::from_iter([seed]);
        for &other in range_members {
            guard.step()?;
            if other == seed || self.done.contains(&other) {
                continue;
            }
            let buffer = if other.edge == seed.edge {
                0.0
            } else {
                SEGMENT_SPACING_BUFFER
            };
            if overlaps(self.axis, anchor, other.points(self.arena), buffer) {
                batch.push(other);
                selected.insert(other);
            }
        }
        for &other in &self.moving {
            guard.step()?;
            if selected.contains(&other) || self.done.contains(&other) {
                continue;
            }
            let points = other.points(self.arena);
            let aligned = close(
                self.axis.coordinate(anchor[0]),
                self.axis.coordinate(points[0]),
            );
            if (aligned && self.shares_aligned_cluster(seed, other))
                || shares(self.axis, anchor, points)
            {
                batch.push(other);
                selected.insert(other);
            }
        }
        stable_sort(
            &mut batch,
            |a, b| {
                let a = a.points(self.arena)[0];
                let b = b.points(self.arena)[0];
                let (primary_a, primary_b) = (self.axis.coordinate(a), self.axis.coordinate(b));
                if primary_a == primary_b {
                    self.axis.along(a) < self.axis.along(b)
                } else {
                    primary_a < primary_b
                }
            },
            guard,
        )?;
        Ok(batch)
    }

    fn shares_aligned_cluster(&self, first: Rail, second: Rail) -> bool {
        let membership = |rail: Rail| {
            let edge = &self.arena.ordered_graph.edges[rail.edge];
            [edge.from, edge.to].map(|node| self.arena.node_state[node].cluster)
        };
        let peers = membership(second);
        let Some(shared) = membership(first)
            .into_iter()
            .flatten()
            .find(|&cluster| peers.contains(&Some(cluster)))
        else {
            return false;
        };
        let cluster = &self.arena.cluster_records[shared.0];
        cluster.arrangement == cluster.desired_arrangement
            && matches!(
                (self.axis, cluster.arrangement),
                (Axis::X, Some(Arrangement::Column)) | (Axis::Y, Some(Arrangement::Row))
            )
    }

    fn balance_batch(
        &mut self,
        batch: Vec<Rail>,
        range: Range,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let mut distinct = FastHashSet::default();
        for &rail in &batch {
            guard.step()?;
            let rounded = self.axis.coordinate(rail.points(self.arena)[0]).round();
            distinct.insert(if rounded == 0.0 { 0 } else { rounded.to_bits() });
        }
        let distribution = distribute(range, distinct.len(), guard)?;
        let mut proposed = Vec::with_capacity(batch.len());
        for &rail in &batch {
            guard.step()?;
            proposed.push(self.axis.coordinate(rail.points(self.arena)[0]));
        }
        let mut start = 0;
        for value in distribution {
            guard.step()?;
            let mut end = start;
            while end < batch.len() {
                guard.step()?;
                if !close(
                    self.axis.coordinate(batch[start].points(self.arena)[0]),
                    self.axis.coordinate(batch[end].points(self.arena)[0]),
                ) {
                    break;
                }
                end += 1;
            }
            for position in &mut proposed[start..end] {
                guard.step()?;
                *position = value;
            }
            start = end;
        }

        let members = batch.iter().copied().collect();
        let mut order = self.check_order(&batch, &members, &proposed, &self.all, guard)?;
        if order != Order::ContactChanged {
            order =
                order.max(self.check_order(&batch, &members, &proposed, &self.special, guard)?);
        }
        let accepted = match order {
            Order::Preserved => true,
            Order::Reversed => super::reversal::improves(
                self.arena, self.view, &batch, &proposed, self.axis, guard,
            )?,
            Order::ContactChanged => false,
        };

        if accepted {
            for (&rail, position) in batch.iter().zip(proposed) {
                guard.step()?;
                #[cfg(test)]
                let changed = rail
                    .points(self.arena)
                    .iter()
                    .any(|&point| self.axis.coordinate(point) != position);
                rail.set(self.arena, self.axis, position);
                #[cfg(test)]
                if changed {
                    guard.notify_route_write(rail.edge);
                }
            }
        }
        for rail in batch {
            guard.step()?;
            self.done.insert(rail);
            self.locks.push(Lock::Edge(rail));
        }
        Ok(())
    }

    fn check_order(
        &self,
        batch: &[Rail],
        members: &FastHashSet<Rail>,
        proposed: &[f64],
        edges: &[Rail],
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<Order, Error> {
        let mut has_movement = false;
        for (&rail, &new) in batch.iter().zip(proposed) {
            guard.step()?;
            if self.axis.coordinate(rail.points(self.arena)[0]) != new {
                has_movement = true;
                break;
            }
        }
        if !has_movement {
            return Ok(Order::Preserved);
        }
        let mut order = Order::Preserved;
        for &other in edges {
            guard.step()?;
            if members.contains(&other) {
                continue;
            }
            let [other_start, other_end] = other.points(self.arena);
            let other_position = self.axis.coordinate(other_start);
            for (&rail, &new) in batch.iter().zip(proposed) {
                guard.step()?;
                if rail.edge == other.edge {
                    continue;
                }
                let [start, end] = rail.points(self.arena);
                let old = self.axis.coordinate(start);
                if old == new {
                    continue;
                }
                let [a, b, c, d] =
                    [start, end, other_start, other_end].map(|point| self.axis.along(point));
                if go_max(a, b) < go_min(c, d) || go_max(c, d) < go_min(a, b) {
                    continue;
                }
                if old == other_position || new == other_position {
                    return Ok(Order::ContactChanged);
                }
                if (old < other_position) != (new < other_position) {
                    order = Order::Reversed;
                }
            }
        }
        Ok(order)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Preserved,
    Reversed,
    ContactChanged,
}

fn collect_rails(
    arena: &GraphArena,
    axis: Axis,
    slots: &[usize],
    guard: &mut SourceRouteGuard<'_>,
) -> Result<Vec<Rail>, Error> {
    let mut rails = Vec::new();
    for &edge in slots {
        guard.step()?;
        for (index, pair) in arena.balance_points(edge).windows(2).enumerate() {
            guard.step()?;
            if axis.coordinate(pair[0]) == axis.coordinate(pair[1]) {
                let ends = if axis.along(pair[0]) < axis.along(pair[1]) {
                    [index, index + 1]
                } else {
                    [index + 1, index]
                };
                rails.push(Rail { edge, ends });
            }
        }
    }
    Ok(rails)
}

fn connects_unit_node(
    arena: &GraphArena,
    view: ViewId,
    point: Point,
    guard: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    for &slot in &arena.view(view).nodes {
        guard.step()?;
        let body = arena.node_box(slot)?.ok_or(Error::InvalidGraph)?;
        if body.width == 1.0
            && body.height == 1.0
            && (point.x == body.x || point.x == body.x + 1.0)
            && (point.y == body.y || point.y == body.y + 1.0)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn overlaps(axis: Axis, [a, b]: [Point; 2], [c, d]: [Point; 2], buffer: f64) -> bool {
    let [a, b, c, d] = [a, b, c, d].map(|point| axis.along(point));
    go_min(a, b) - go_max(c, d) < buffer && go_min(c, d) - go_max(a, b) < buffer
}

fn shares(axis: Axis, a: [Point; 2], b: [Point; 2]) -> bool {
    overlaps(axis, a, b, 1.0) && close(axis.coordinate(a[0]), axis.coordinate(b[0]))
}

fn close(first: f64, second: f64) -> bool {
    (first - second).abs() <= 1.0
}

fn distribute(
    range: Range,
    count: usize,
    guard: &mut SourceRouteGuard<'_>,
) -> Result<Vec<f64>, Error> {
    if count == 0 || range.floor >= range.ceil {
        guard.step()?;
        return Ok(Vec::new());
    }
    let step = (range.length() / (count + 1) as f64).floor();
    if step <= 0.0 {
        guard.step()?;
        return Ok(Vec::new());
    }
    (1..=count)
        .map(|index| {
            guard.step()?;
            Ok(source_add_product(range.floor, index as f64, step))
        })
        .collect()
}
