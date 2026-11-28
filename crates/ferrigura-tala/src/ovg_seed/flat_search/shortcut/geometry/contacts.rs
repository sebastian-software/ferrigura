// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/shortcut_routes.go.

use crate::{Error, Point};

use super::{EPSILON, ParallelLeg, RouteScan};

pub(in crate::ovg_seed::flat_search::shortcut) fn contacts_preserved(
    before: &[Point],
    after: &[Point],
    other: &[Point],
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    for first in after.windows(2) {
        for second in other.windows(2) {
            work.step()?;
            if !segments_meet(first, second) {
                continue;
            }
            let [a, c] = [
                ParallelLeg::from_pair(first),
                ParallelLeg::from_pair(second),
            ];
            let preserved = if a.horizontal == c.horizontal {
                shared_run_preserved(before, a, c, work)?
            } else {
                let point = if a.horizontal {
                    Point {
                        x: c.position,
                        y: a.position,
                    }
                } else {
                    Point {
                        x: a.position,
                        y: c.position,
                    }
                };
                contact_preserved(before, after, other, point, work)?
            };
            if !preserved {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn shared_run_preserved(
    before: &[Point],
    first: ParallelLeg,
    second: ParallelLeg,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let mut cursor = first.range[0].max(second.range[0]);
    let end = first.range[1].min(second.range[1]);
    loop {
        let mut next = cursor;
        let mut contains_point = false;
        for old in before.windows(2) {
            work.step()?;
            let leg = ParallelLeg::from_pair(old);
            if leg.horizontal != first.horizontal || leg.position != first.position {
                continue;
            }
            if leg.range[0] <= cursor + EPSILON && leg.range[1] >= cursor - EPSILON {
                contains_point = true;
                next = next.max(leg.range[1]);
            }
        }
        if contains_point && next >= end - EPSILON {
            return Ok(true);
        }
        if next <= cursor + EPSILON {
            return Ok(false);
        }
        cursor = next;
    }
}

fn contact_preserved(
    before: &[Point],
    after: &[Point],
    other: &[Point],
    point: Point,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let mut covered = false;
    for pair in before.windows(2) {
        work.step()?;
        covered |= point_on_segment(point, pair);
    }
    let [old_h, old_v] = through_rays(before, point, work)?;
    let [new_h, new_v] = through_rays(after, point, work)?;
    let [other_h, other_v] = through_rays(other, point, work)?;
    let new_crossing = (new_h && other_v) || (new_v && other_h);
    let old_crossing = (old_h && other_v) || (old_v && other_h);
    Ok(covered && (!new_crossing || old_crossing))
}

fn point_on_segment(point: Point, pair: &[Point]) -> bool {
    let (a, b) = (pair[0], pair[1]);
    ((a.x == b.x && point.x == a.x) || (a.y == b.y && point.y == a.y))
        && point.x >= a.x.min(b.x) - EPSILON
        && point.x <= a.x.max(b.x) + EPSILON
        && point.y >= a.y.min(b.y) - EPSILON
        && point.y <= a.y.max(b.y) + EPSILON
}

pub(in crate::ovg_seed::flat_search) fn segments_meet(first: &[Point], second: &[Point]) -> bool {
    let [a, b, c, d] = [first[0], first[1], second[0], second[1]];
    a.x.min(b.x).max(c.x.min(d.x)) <= a.x.max(b.x).min(c.x.max(d.x))
        && a.y.min(b.y).max(c.y.min(d.y)) <= a.y.max(b.y).min(c.y.max(d.y))
}

fn through_rays(
    points: &[Point],
    point: Point,
    work: &mut impl RouteScan,
) -> Result<[bool; 2], Error> {
    let (mut left, mut right, mut above, mut below) = (false, false, false, false);
    for pair in points.windows(2) {
        work.step()?;
        if !point_on_segment(point, pair) {
            continue;
        }
        let leg = ParallelLeg::from_pair(pair);
        if leg.horizontal {
            left |= leg.range[0] < point.x;
            right |= leg.range[1] > point.x;
        } else {
            above |= leg.range[0] < point.y;
            below |= leg.range[1] > point.y;
        }
    }
    Ok([left && right, above && below])
}
