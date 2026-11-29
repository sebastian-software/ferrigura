// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/balance_crossings.go.

use std::collections::HashMap;

use super::{
    Error, GraphArena, Point, SourceRouteGuard, ViewId,
    axis::{Axis, Rail},
};
use crate::balance::{collinear_overlap, non_shared_crossing_by};
use crate::layout_graph::geometry::source_orientation;

pub(super) fn improves(
    arena: &GraphArena,
    view: ViewId,
    batch: &[Rail],
    proposed: &[f64],
    axis: Axis,
    guard: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let mut copy = HashMap::new();
    for (&rail, &value) in batch.iter().zip(proposed) {
        guard.step()?;
        for offset in rail.ends {
            guard.step()?;
            let mut point = arena.balance_points(rail.edge)[offset];
            axis.shift(&mut point, value);
            if copy
                .insert((rail.edge, offset), point)
                .is_some_and(|old| old != point)
            {
                return Ok(false);
            }
        }
    }
    let edges = &arena.view(view).edges;
    guard.add(edges.len() as u64)?;
    let mut candidates = Vec::with_capacity(edges.len());
    let mut affected = Vec::new();
    for (index, &edge) in edges.iter().enumerate() {
        guard.step()?;
        let points = arena.balance_points(edge);
        let mut changed = false;
        for (offset, point) in points.iter().enumerate() {
            guard.step()?;
            changed |= copy
                .get(&(edge, offset))
                .is_some_and(|replacement| replacement != point);
        }
        if !changed {
            candidates.push(None);
            continue;
        }
        if arena.ordered_graph.edges[edge].is_curve {
            return Ok(false);
        }
        guard.add(points.len() as u64)?;
        let mut replacement = Vec::with_capacity(points.len());
        for (offset, &point) in points.iter().enumerate() {
            guard.step()?;
            let next = copy.get(&(edge, offset)).copied().unwrap_or(point);
            if offset != 0
                && (!aligned(points[offset - 1], point) || !aligned(replacement[offset - 1], next))
            {
                return Ok(false);
            }
            replacement.push(next);
        }
        candidates.push(Some(replacement));
        affected.push(index);
    }
    let mut improved = false;
    for index in affected {
        guard.step()?;
        let before = arena.balance_points(edges[index]);
        let after = candidates[index].as_ref().expect("affected route");
        for (other_index, &other) in edges.iter().enumerate() {
            guard.step()?;
            if index == other_index || (candidates[other_index].is_some() && other_index < index) {
                continue;
            }
            if arena.ordered_graph.edges[other].is_curve {
                return Ok(false);
            }
            let other_before = arena.balance_points(other);
            let other_after = candidates[other_index].as_deref().unwrap_or(other_before);
            let Some(order) = compare_legs(before, after, other_before, other_after, guard)? else {
                return Ok(false);
            };
            if order.is_gt() {
                return Ok(false);
            }
            improved |= order.is_lt();
        }
    }
    Ok(improved)
}

fn aligned(a: Point, b: Point) -> bool {
    a.x == b.x || a.y == b.y
}

fn compare_legs(
    before: &[Point],
    after: &[Point],
    other_before: &[Point],
    other_after: &[Point],
    guard: &mut SourceRouteGuard<'_>,
) -> Result<Option<std::cmp::Ordering>, Error> {
    let mut previous_count = 0;
    let mut next_count = 0;
    for (old, new) in before.windows(2).zip(after.windows(2)) {
        guard.step()?;
        for (previous, candidate) in other_before.windows(2).zip(other_after.windows(2)) {
            guard.step()?;
            previous_count += i32::from(non_shared_crossing_by(old, previous, source_orientation));
            next_count += i32::from(non_shared_crossing_by(new, candidate, source_orientation));
            if collinear_overlap(old, previous) == 0.0 && collinear_overlap(new, candidate) > 0.0 {
                return Ok(None);
            }
        }
    }
    Ok(Some(next_count.cmp(&previous_count)))
}
