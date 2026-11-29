// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{shortcut_routes,port_interior_balance}.go.

use super::contacts::{contacts_preserved, segments_meet};
use super::{EPSILON, Error, GraphArena, Point, SPACING, SourceRouteGuard, ViewId, segment_length};
use crate::{
    geometry::Box,
    simplify::{enters_box, same_direction},
};

impl GraphArena {
    pub(super) fn shortcut_geometry_safe(
        &self,
        view: ViewId,
        edge: usize,
        after: &[Point],
        labels: &[Box],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        self.shortcut_geometry_safe_with_ports(view, edge, after, labels, true, work)
    }

    pub(in crate::layout_graph::source_views::route_stage) fn shortcut_geometry_safe_with_ports(
        &self,
        view: ViewId,
        edge: usize,
        after: &[Point],
        labels: &[Box],
        fixed_ports: bool,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let before = self.shortcut_points(edge);
        if !self.changed_shortcut_route_is_clear(
            &self.view(view).nodes,
            edge,
            before,
            after,
            fixed_ports,
            work,
        )? {
            return Ok(false);
        }
        for (i, leg) in after.windows(2).enumerate() {
            let [a, b] = [leg[0], leg[1]];
            let mut minimum = SPACING;
            let mut unchanged = false;
            for old in before.windows(2) {
                work.step()?;
                unchanged |= leg == old;
            }
            if i == 0 {
                minimum = minimum.min(segment_length(before[0], before[1]));
            }
            if i + 2 == after.len() {
                minimum = minimum.min(segment_length(
                    before[before.len() - 2],
                    before[before.len() - 1],
                ));
            }
            if !unchanged && segment_length(a, b) + EPSILON < minimum {
                return Ok(false);
            }
            for other in after[i + 2..].windows(2) {
                work.step()?;
                if segments_meet(leg, other) {
                    return Ok(false);
                }
            }
            if unchanged {
                continue;
            }
            for &label in labels {
                work.step()?;
                if enters_box(label, a, b) {
                    return Ok(false);
                }
            }
            let leg = Projection::new(a, b);
            if !self.shortcut_wall_clearance(view, before, leg, work)?
                || !self.shortcut_parallel_clearance(view, edge, leg, work)?
            {
                return Ok(false);
            }
        }
        for &other in &self.view(view).edges {
            if other != edge
                && !contacts_preserved(before, after, self.shortcut_points(other), work)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(in crate::layout_graph::source_views::route_stage) fn changed_shortcut_route_is_clear(
        &self,
        nodes: &[usize],
        edge: usize,
        before: &[Point],
        after: &[Point],
        fixed_ports: bool,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let ([first, next, ..], [candidate_first, candidate_next, ..]) = (before, after) else {
            return Ok(false);
        };
        let ([.., previous, last], [.., candidate_previous, candidate_last]) = (before, after)
        else {
            unreachable!("both paths have two points");
        };
        if fixed_ports
            && (first != candidate_first
                || last != candidate_last
                || !same_direction(*first, *next, *candidate_first, *candidate_next)
                || !same_direction(*previous, *last, *candidate_previous, *candidate_last))
        {
            return Ok(false);
        }
        for leg in after.windows(2) {
            let mut unchanged = false;
            for original in before.windows(2) {
                work.step()?;
                if leg == original {
                    unchanged = true;
                    break;
                }
            }
            if unchanged {
                continue;
            }
            let [a, b] = [leg[0], leg[1]];
            if (a.x != b.x && a.y != b.y) || self.simplify_hits_nodes_in(nodes, edge, a, b, work)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn shortcut_wall_clearance(
        &self,
        view: ViewId,
        before: &[Point],
        leg: Projection,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        for &node in &self.view(view).nodes {
            work.step()?;
            let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            let (range, walls) = if leg.horizontal {
                (
                    Range {
                        lo: body.x,
                        hi: body.right(),
                    },
                    [body.y, body.bottom()],
                )
            } else {
                (
                    Range {
                        lo: body.y,
                        hi: body.bottom(),
                    },
                    [body.x, body.right()],
                )
            };
            if !range.overlaps(leg.range) {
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
                    if let Some(prior) = Projection::parallel(leg.horizontal, pair) {
                        if (prior.position - wall) * (leg.position - wall) < 0.0 {
                            continue;
                        }
                        if prior.range.overlaps(range) {
                            minimum = minimum.min((prior.position - wall).abs());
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

    pub(super) fn shortcut_parallel_clearance(
        &self,
        view: ViewId,
        edge: usize,
        leg: Projection,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let before = self.shortcut_points(edge);
        for &other in &self.view(view).edges {
            if edge == other {
                continue;
            }
            for pair in self.shortcut_points(other).windows(2) {
                work.step()?;
                let Some(peer) = Projection::parallel(leg.horizontal, pair) else {
                    continue;
                };
                if !peer.range.overlaps(leg.range) {
                    continue;
                }
                let gap = (leg.position - peer.position).abs();
                if gap <= EPSILON || gap >= SPACING - EPSILON {
                    continue;
                }
                let mut minimum = SPACING;
                for prior in before.windows(2) {
                    work.step()?;
                    if let Some(prior) = Projection::parallel(leg.horizontal, prior) {
                        let old_gap = (prior.position - peer.position).abs();
                        if old_gap > EPSILON && prior.range.overlaps(peer.range) {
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
}

#[derive(Clone, Copy)]
pub(super) struct Projection {
    horizontal: bool,
    position: f64,
    range: Range,
}

impl Projection {
    pub(super) fn new(a: Point, b: Point) -> Self {
        let horizontal = a.y == b.y;
        Self {
            horizontal,
            position: coordinate(a, !horizontal),
            range: Range::new(coordinate(a, horizontal), coordinate(b, horizontal)),
        }
    }

    fn parallel(horizontal: bool, pair: &[Point]) -> Option<Self> {
        if coordinate(pair[0], !horizontal) == coordinate(pair[1], !horizontal) {
            return Some(Self {
                horizontal,
                position: coordinate(pair[0], !horizontal),
                range: Range::new(
                    coordinate(pair[0], horizontal),
                    coordinate(pair[1], horizontal),
                ),
            });
        }
        None
    }
}

#[derive(Clone, Copy)]
struct Range {
    lo: f64,
    hi: f64,
}

impl Range {
    fn new(a: f64, b: f64) -> Self {
        Self {
            lo: a.min(b),
            hi: a.max(b),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.hi.min(other.hi) - self.lo.max(other.lo) > EPSILON
    }
}

pub(super) fn coordinate(point: Point, horizontal: bool) -> f64 {
    if horizontal { point.x } else { point.y }
}
