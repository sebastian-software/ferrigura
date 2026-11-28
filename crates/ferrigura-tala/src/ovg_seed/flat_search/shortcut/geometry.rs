// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{shortcut_routes,port_interior_balance,edge_simplify}.go.

use crate::{Error, NodeGeometry, Point};

use super::super::Rectangle;
use super::super::nudge_channels::safety::{RouteObstacles, enters_inset, same_direction};
use super::super::work::RouteScan;
use super::{EPSILON, PositionedText, SPACING, length};

mod contacts;
pub(super) use contacts::contacts_preserved;
pub(in crate::ovg_seed::flat_search) use contacts::segments_meet;

pub(in crate::ovg_seed::flat_search) fn candidate_safe(
    obstacles: RouteObstacles<'_>,
    edge: usize,
    paths: &[Vec<Point>],
    points: &[Point],
    texts: &[PositionedText],
    fixed_ports: bool,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    let nodes = obstacles.nodes;
    let before = &paths[edge];
    let n = points.len();
    let old = before.len();
    if !changed_route_is_clear_with_ancestors(
        nodes,
        before,
        points,
        fixed_ports,
        |owner, work| obstacles.endpoint_ancestor(edge, owner, work),
        work,
    )? {
        return Ok(false);
    }
    for (index, pair) in points.windows(2).enumerate() {
        let mut unchanged = false;
        for old in before.windows(2) {
            work.step()?;
            unchanged |= pair == old;
        }
        let mut minimum = SPACING;
        if index == 0 {
            minimum = minimum.min(length(&before[..2]));
        }
        if index + 2 == n {
            minimum = minimum.min(length(&before[old - 2..]));
        }
        if !unchanged && length(pair) + EPSILON < minimum {
            return Ok(false);
        }
        for other in points[index + 2..].windows(2) {
            work.step()?;
            if segments_meet(pair, other) {
                return Ok(false);
            }
        }
        if unchanged {
            continue;
        }
        for text in texts {
            work.step()?;
            if enters_inset(text.area, pair[0], pair[1]) {
                return Ok(false);
            }
        }
        let leg = ParallelLeg::from_pair(pair);
        if !wall_clearance(nodes, before, leg, work)?
            || !parallel_clearance(paths, edge, leg, work)?
        {
            return Ok(false);
        }
    }
    for (other, path) in paths.iter().enumerate() {
        if edge != other && !contacts_preserved(before, points, path, work)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(in crate::ovg_seed::flat_search) fn changed_route_is_clear(
    nodes: &[NodeGeometry],
    before: &[Point],
    points: &[Point],
    fixed_ports: bool,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    changed_route_is_clear_with_ancestors(
        nodes,
        before,
        points,
        fixed_ports,
        |_, _| Ok(false),
        work,
    )
}

fn changed_route_is_clear_with_ancestors<W: RouteScan>(
    nodes: &[NodeGeometry],
    before: &[Point],
    points: &[Point],
    fixed_ports: bool,
    ancestor: impl Fn(usize, &mut W) -> Result<bool, Error>,
    work: &mut W,
) -> Result<bool, Error> {
    let n = points.len();
    let old = before.len();
    if n < 2 || old < 2 {
        return Ok(false);
    }
    if fixed_ports
        && (points[0] != before[0]
            || points[n - 1] != before[old - 1]
            || !same_direction(before[0], before[1], points[0], points[1])
            || !same_direction(
                before[old - 2],
                before[old - 1],
                points[n - 2],
                points[n - 1],
            ))
    {
        return Ok(false);
    }

    for pair in points.windows(2) {
        let mut unchanged = false;
        for old in before.windows(2) {
            work.step()?;
            if pair == old {
                unchanged = true;
                break;
            }
        }
        if !unchanged {
            for (index, node) in nodes.iter().enumerate() {
                work.step()?;
                if node.width > 0.0
                    && node.height > 0.0
                    && !ancestor(index, work)?
                    && enters_inset(Rectangle::from(node), pair[0], pair[1])
                {
                    return Ok(false);
                }
            }
        }
    }

    Ok(true)
}

#[derive(Clone, Copy)]
pub(super) struct ParallelLeg {
    pub horizontal: bool,
    pub position: f64,
    pub range: [f64; 2],
}

impl ParallelLeg {
    pub(super) fn from_pair(pair: &[Point]) -> Self {
        let horizontal = pair[0].y == pair[1].y;
        let [a, b] = [
            coordinate(pair[0], horizontal),
            coordinate(pair[1], horizontal),
        ];
        Self {
            horizontal,
            position: coordinate(pair[0], !horizontal),
            range: [a.min(b), a.max(b)],
        }
    }

    fn on_axis(pair: &[Point], horizontal: bool) -> Option<Self> {
        if coordinate(pair[0], !horizontal) != coordinate(pair[1], !horizontal) {
            return None;
        }
        Some(Self::from_pair(pair))
    }
}

fn coordinate(point: Point, horizontal: bool) -> f64 {
    if horizontal { point.x } else { point.y }
}

fn overlaps(a: [f64; 2], b: [f64; 2]) -> bool {
    a[1].min(b[1]) - a[0].max(b[0]) > EPSILON
}

fn wall_clearance(
    nodes: &[NodeGeometry],
    before: &[Point],
    leg: ParallelLeg,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    for node in nodes {
        work.step()?;
        let [x, y] = Rectangle::from(node).limits();
        let (walls, range) = if leg.horizontal { (y, x) } else { (x, y) };
        if !overlaps(range, leg.range) {
            continue;
        }
        for wall in walls {
            let gap = (leg.position - wall).abs();
            if gap >= SPACING - EPSILON {
                continue;
            }
            let mut minimum = SPACING;
            for pair in before.windows(2) {
                work.step()?;
                if let Some(old) = ParallelLeg::on_axis(pair, leg.horizontal)
                    && (old.position - wall) * (leg.position - wall) >= 0.0
                    && overlaps(old.range, range)
                {
                    minimum = minimum.min((old.position - wall).abs());
                }
            }
            if gap + EPSILON < minimum {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

pub(super) fn parallel_clearance(
    paths: &[Vec<Point>],
    edge: usize,
    leg: ParallelLeg,
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    for (other, path) in paths.iter().enumerate() {
        if edge == other {
            continue;
        }
        for pair in path.windows(2) {
            work.step()?;
            let Some(wall) = ParallelLeg::on_axis(pair, leg.horizontal) else {
                continue;
            };
            let gap = (leg.position - wall.position).abs();
            if gap <= EPSILON || gap >= SPACING - EPSILON || !overlaps(leg.range, wall.range) {
                continue;
            }
            let mut minimum = SPACING;
            for pair in paths[edge].windows(2) {
                work.step()?;
                if let Some(old) = ParallelLeg::on_axis(pair, leg.horizontal) {
                    let old_gap = (old.position - wall.position).abs();
                    if old_gap > EPSILON && overlaps(old.range, wall.range) {
                        minimum = minimum.min(old_gap);
                    }
                }
            }
            if gap + EPSILON < minimum {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
