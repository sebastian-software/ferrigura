// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/packing/routed_container.go.

use crate::geometry::Box;
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point};

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "oracle-probes"))]
mod packing;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use packing::pack_compounds;

#[derive(PartialEq)]
pub(super) enum Intersection {
    Invalid,
    Disjoint,
    Interval { enter: f64, exit: f64 },
}

fn finite_point(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

pub(crate) fn valid_box(bounds: Box) -> bool {
    bounds.valid() && bounds.width > 0.0 && bounds.height > 0.0
}

/// Clips a line against a closed rectangle in the reference's constraint order.
pub(super) fn segment_interval(
    bounds: Box,
    [start, end]: [Point; 2],
    work: &mut WorkGuard<'_>,
) -> Result<Intersection, Error> {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    if !dx.is_finite() || !dy.is_finite() {
        return Ok(Intersection::Invalid);
    }
    let constraints = [
        (-dx, start.x - bounds.x),
        (dx, bounds.right() - start.x),
        (-dy, start.y - bounds.y),
        (dy, bounds.bottom() - start.y),
    ];
    let (mut enter, mut exit) = (0.0, 1.0);
    for (divisor, distance) in constraints {
        work.step().map_err(WorkError::into_layout_error)?;
        if divisor == 0.0 {
            if distance < 0.0 {
                return Ok(Intersection::Disjoint);
            }
            continue;
        }
        let ratio = distance / divisor;
        if !ratio.is_finite() {
            return Ok(Intersection::Invalid);
        }
        if divisor < 0.0 {
            if ratio > exit {
                return Ok(Intersection::Disjoint);
            }
            if ratio > enter {
                enter = ratio;
            }
        } else {
            if ratio < enter {
                return Ok(Intersection::Disjoint);
            }
            if ratio < exit {
                exit = ratio;
            }
        }
    }
    Ok(Intersection::Interval { enter, exit })
}

/// Checks that every part of the segment in the original box survives a shrink.
pub(super) fn preserves_segment(
    original: Box,
    proposed: Box,
    segment: [Point; 2],
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    if !valid_box(original)
        || !valid_box(proposed)
        || !segment.into_iter().all(finite_point)
        || segment[0] == segment[1]
    {
        return Ok(false);
    }
    match segment_interval(original, segment, work)? {
        Intersection::Invalid => Ok(false),
        Intersection::Disjoint => Ok(true),
        Intersection::Interval { enter, exit } => Ok(matches!(
            segment_interval(proposed, segment, work)?,
            Intersection::Interval { enter: candidate_enter, exit: candidate_exit }
                if candidate_enter <= enter && candidate_exit >= exit
        )),
    }
}

const DEFAULT_EDGE_BORDER_RADIUS: f64 = 10.0;
const MAX_BORDER_RADIUS_BYTES: usize = 64;

fn contains(bounds: Box, point: Point) -> bool {
    bounds.x <= point.x
        && bounds.right() >= point.x
        && bounds.y <= point.y
        && bounds.bottom() >= point.y
}

/// A routed attachment preserves the full endpoint-bearing side, including
/// its corners. An endpoint at a corner has two sides to preserve.
pub(crate) fn preserves_endpoint(original: Box, proposed: Box, point: Point) -> bool {
    if !valid_box(original) || !valid_box(proposed) || !contains(original, point) {
        return false;
    }
    let old = [original.y, original.x, original.bottom(), original.right()];
    let new = [proposed.y, proposed.x, proposed.bottom(), proposed.right()];
    let on_side = [
        point.y == old[0],
        point.x == old[1],
        point.y == old[2],
        point.x == old[3],
    ];
    on_side.into_iter().any(|on_side| on_side)
        && on_side.into_iter().enumerate().all(|(side, on_side)| {
            !on_side
                || [side, (side + 1) % 4, (side + 3) % 4]
                    .into_iter()
                    .all(|boundary| old[boundary] == new[boundary])
        })
}

fn preserves_control_hull(original: Box, proposed: Box, points: [Point; 3]) -> bool {
    points.into_iter().all(finite_point)
        && (points.into_iter().all(|point| contains(proposed, point))
            || points.into_iter().all(|point| point.x < original.x)
            || points.into_iter().all(|point| point.y < original.y)
            || points.into_iter().all(|point| point.x > original.right())
            || points.into_iter().all(|point| point.y > original.bottom()))
}

fn border_radius(explicit: Option<&str>) -> Option<f64> {
    let Some(explicit) = explicit else {
        return Some(DEFAULT_EDGE_BORDER_RADIUS);
    };
    if explicit.len() > MAX_BORDER_RADIUS_BYTES {
        return None;
    }
    let radius: f64 = explicit.parse().ok()?;
    (radius.is_finite() && radius >= 0.0).then_some(radius)
}

fn preserves_rounding(
    original: Box,
    proposed: Box,
    points: &[Point],
    radius: f64,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    for corner in points.windows(3) {
        work.step().map_err(WorkError::into_layout_error)?;
        let [previous, turning, next] = [corner[0], corner[1], corner[2]];
        let [in_x, in_y] = [turning.x - previous.x, turning.y - previous.y];
        let [out_x, out_y] = [next.x - turning.x, next.y - turning.y];
        let incoming = in_x.hypot(in_y);
        let outgoing = out_x.hypot(out_y);
        if !incoming.is_finite() || incoming <= 0.0 || !outgoing.is_finite() || outgoing <= 0.0 {
            return Ok(false);
        }
        if radius == 0.0 {
            continue;
        }
        // Short adjacent pieces can share one renderer curve.
        if incoming < radius || outgoing / 2.0 < radius {
            return Ok(false);
        }
        let entry = Point {
            x: turning.x - in_x / incoming * radius,
            y: turning.y - in_y / incoming * radius,
        };
        let exit = Point {
            x: turning.x + out_x / outgoing * radius,
            y: turning.y + out_y / outgoing * radius,
        };
        if !preserves_control_hull(original, proposed, [entry, turning, exit]) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn preserves_route(
    original: Box,
    proposed: Box,
    points: &[Point],
    is_curve: bool,
    explicit_radius: Option<&str>,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    if is_curve || points.len() < 2 {
        return Ok(false);
    }
    for &point in points {
        work.step().map_err(WorkError::into_layout_error)?;
        if !finite_point(point) {
            return Ok(false);
        }
    }
    let Some(radius) = border_radius(explicit_radius) else {
        return Ok(false);
    };
    if !preserves_rounding(original, proposed, points, radius, work)? {
        return Ok(false);
    }
    for pair in points.windows(2) {
        work.step().map_err(WorkError::into_layout_error)?;
        if !preserves_segment(original, proposed, [pair[0], pair[1]], work)? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(any(test, feature = "oracle-probes"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BoxDecision {
    UseSideConstraints,
    KeepOriginal,
    UseProposed,
}

#[cfg(any(test, feature = "oracle-probes"))]
#[derive(Clone, Copy)]
struct Frame {
    node: usize,
    original: Box,
    proposed: Box,
    fixed_origin: bool,
    supports_rectangular_shrink: bool,
}

#[cfg(any(test, feature = "oracle-probes"))]
struct Route<'a> {
    endpoints: [usize; 2],
    points: &'a [Point],
    curved: bool,
    border_radius: Option<&'a str>,
}

/// Decides a proposed wrap after all route inventories have been validated.
/// Descendant-only attachments use the ordinary packing side constraints.
#[cfg(any(test, feature = "oracle-probes"))]
fn choose_box(
    frame: Frame,
    descendants: &[bool],
    routes: &[Route<'_>],
    work: &mut WorkGuard<'_>,
) -> Result<BoxDecision, Error> {
    work.step().map_err(WorkError::into_layout_error)?;
    let mut direct_routes = Vec::new();
    let mut affected_routes = Vec::new();
    for route in routes {
        work.step().map_err(WorkError::into_layout_error)?;
        let [from, to] = route.endpoints;
        if from == frame.node || to == frame.node {
            direct_routes.push(route);
            affected_routes.push(route);
        } else if descendants[from] || descendants[to] {
            affected_routes.push(route);
        }
    }
    if direct_routes.is_empty() {
        return Ok(BoxDecision::UseSideConstraints);
    }

    let original = frame.original;
    let proposed = frame.proposed;
    if !frame.supports_rectangular_shrink
        || !valid_box(original)
        || !valid_box(proposed)
        || proposed.x < original.x
        || proposed.y < original.y
        || proposed.right() > original.right()
        || proposed.bottom() > original.bottom()
        || (frame.fixed_origin && [proposed.x, proposed.y] != [original.x, original.y])
    {
        return Ok(BoxDecision::KeepOriginal);
    }

    for route in direct_routes {
        work.step().map_err(WorkError::into_layout_error)?;
        let [from, to] = route.endpoints;
        if from == to || route.points.len() < 2 {
            return Ok(BoxDecision::KeepOriginal);
        }
        let (other_node, point) = if from == frame.node {
            (to, route.points[0])
        } else {
            (from, route.points[route.points.len() - 1])
        };
        work.step().map_err(WorkError::into_layout_error)?;
        if !preserves_endpoint(original, proposed, point) || descendants[other_node] {
            return Ok(BoxDecision::KeepOriginal);
        }
    }

    for route in affected_routes {
        work.step().map_err(WorkError::into_layout_error)?;
        if !preserves_route(
            original,
            proposed,
            route.points,
            route.curved,
            route.border_radius,
            work,
        )? {
            return Ok(BoxDecision::KeepOriginal);
        }
    }
    Ok(BoxDecision::UseProposed)
}
