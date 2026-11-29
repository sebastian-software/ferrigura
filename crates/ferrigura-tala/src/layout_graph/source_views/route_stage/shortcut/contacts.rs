// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/shortcut_routes.go.

use super::{EPSILON, Error, Point, SourceRouteGuard, clearance::coordinate};

pub(super) fn contacts_preserved(
    before: &[Point],
    after: &[Point],
    other: &[Point],
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    for leg in after.windows(2) {
        for peer in other.windows(2) {
            work.step()?;
            if !segments_meet(leg, peer) {
                continue;
            }
            let horizontal = leg[0].y == leg[1].y;
            let safe = if horizontal != (peer[0].y == peer[1].y) {
                let p = if horizontal {
                    Point {
                        x: peer[0].x,
                        y: leg[0].y,
                    }
                } else {
                    Point {
                        x: leg[0].x,
                        y: peer[0].y,
                    }
                };
                point_contact_preserved(before, after, other, p, work)?
            } else {
                collinear_contact_preserved(before, leg, peer, horizontal, work)?
            };
            if !safe {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn point_contact_preserved(
    before: &[Point],
    after: &[Point],
    other: &[Point],
    contact: Point,
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let mut covered = false;
    for pair in before.windows(2) {
        work.step()?;
        covered |= point_on_segment(contact, pair[0], pair[1]);
    }
    let [old_h, old_v] = through_rays(before, contact, work)?;
    let [new_h, new_v] = through_rays(after, contact, work)?;
    let [peer_h, peer_v] = through_rays(other, contact, work)?;
    let old_crossing = (old_h && peer_v) || (old_v && peer_h);
    let new_crossing = (new_h && peer_v) || (new_v && peer_h);
    Ok(covered && (!new_crossing || old_crossing))
}

fn collinear_contact_preserved(
    before: &[Point],
    limb: &[Point],
    other: &[Point],
    horizontal: bool,
    work: &mut SourceRouteGuard<'_>,
) -> Result<bool, Error> {
    let position = coordinate(limb[0], !horizontal);
    let [a, b] = endpoints(limb, horizontal);
    let [c, d] = endpoints(other, horizontal);
    let mut cursor = a.min(b).max(c.min(d));
    let end = a.max(b).min(c.max(d));
    loop {
        let mut next = cursor;
        let mut contains_point = false;
        for pair in before.windows(2) {
            work.step()?;
            if coordinate(pair[0], !horizontal) != position
                || coordinate(pair[1], !horizontal) != position
            {
                continue;
            }
            let [u, v] = endpoints(pair, horizontal);
            if u.min(v) <= cursor + EPSILON && u.max(v) >= cursor - EPSILON {
                contains_point = true;
                next = next.max(u.max(v));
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

fn endpoints(segment: &[Point], horizontal: bool) -> [f64; 2] {
    [
        coordinate(segment[0], horizontal),
        coordinate(segment[1], horizontal),
    ]
}

fn point_on_segment(p: Point, a: Point, b: Point) -> bool {
    ((a.x == b.x && p.x == a.x) || (a.y == b.y && p.y == a.y))
        && p.x >= a.x.min(b.x) - EPSILON
        && p.x <= a.x.max(b.x) + EPSILON
        && p.y >= a.y.min(b.y) - EPSILON
        && p.y <= a.y.max(b.y) + EPSILON
}

pub(in crate::layout_graph::source_views::route_stage) fn segments_meet(
    leg: &[Point],
    other: &[Point],
) -> bool {
    let [a, b, c, d] = [leg[0], leg[1], other[0], other[1]];
    a.x.min(b.x).max(c.x.min(d.x)) <= a.x.max(b.x).min(c.x.max(d.x))
        && a.y.min(b.y).max(c.y.min(d.y)) <= a.y.max(b.y).min(c.y.max(d.y))
}

fn through_rays(
    points: &[Point],
    contact: Point,
    work: &mut SourceRouteGuard<'_>,
) -> Result<[bool; 2], Error> {
    let (mut left, mut right, mut above, mut below) = (false, false, false, false);
    for pair in points.windows(2) {
        work.step()?;
        let [a, b] = [pair[0], pair[1]];
        if !point_on_segment(contact, a, b) {
            continue;
        }
        if a.y == b.y {
            left |= a.x.min(b.x) < contact.x;
            right |= a.x.max(b.x) > contact.x;
        } else {
            above |= a.y.min(b.y) < contact.y;
            below |= a.y.max(b.y) > contact.y;
        }
    }
    Ok([left && right, above && below])
}
