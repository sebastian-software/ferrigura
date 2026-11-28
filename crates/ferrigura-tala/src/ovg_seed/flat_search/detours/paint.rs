// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{hierarchy_fan_clearance,hierarchy_corridors}.go.

use super::super::nudge_channels::safety::RouteObstacles;
use crate::{Error, NodeGeometry, Point};

use super::{OrdinaryEdge, Rectangle, charge, length, orthogonal, step};

pub(in crate::ovg_seed::flat_search) const CORNER_RADIUS: f64 = 10.0;
pub(in crate::ovg_seed::flat_search) const MARKER_PITCH: f64 = 16.0;

pub(in crate::ovg_seed::flat_search) struct PaintObstacles<'a> {
    pub nodes: &'a [NodeGeometry],
    pub edges: &'a [OrdinaryEdge],
    labels: &'a [Rectangle],
    ignored_nodes: &'a [usize],
}

impl<'a> PaintObstacles<'a> {
    pub(in crate::ovg_seed::flat_search) fn new(
        nodes: &'a [NodeGeometry],
        edges: &'a [OrdinaryEdge],
        paths: &[Vec<Point>],
        labels: &'a [Rectangle],
        work: &mut usize,
    ) -> Result<Option<Self>, Error> {
        for (edge, path) in edges.iter().zip(paths) {
            step(work)?;
            if edge.owners[0] == edge.owners[1] || !supports_marker(edge) || !orthogonal(path) {
                return Ok(None);
            }
        }
        Ok(Some(Self {
            nodes,
            edges,
            labels,
            ignored_nodes: &[],
        }))
    }

    pub(in crate::ovg_seed::flat_search) fn without_nodes<'b>(
        &'b self,
        ignored_nodes: &'b [usize],
    ) -> PaintObstacles<'b> {
        PaintObstacles {
            nodes: self.nodes,
            edges: self.edges,
            labels: self.labels,
            ignored_nodes,
        }
    }

    pub(super) fn active_nodes(&self) -> impl Iterator<Item = (usize, &NodeGeometry)> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.ignored_nodes.contains(index))
    }

    pub(super) fn labels(&self) -> &[Rectangle] {
        self.labels
    }

    pub(in crate::ovg_seed::flat_search) fn corridor_is_clear(
        &self,
        paths: &[Vec<Point>],
        candidate: usize,
        points: &[Point],
        work: &mut usize,
    ) -> Result<bool, Error> {
        self.corridor_ignoring_moving(paths, candidate, points, &[candidate], work)
    }

    pub(in crate::ovg_seed::flat_search) fn corridor_ignoring_moving(
        &self,
        paths: &[Vec<Point>],
        candidate: usize,
        points: &[Point],
        ignored: &[usize],
        work: &mut usize,
    ) -> Result<bool, Error> {
        self.corridor(paths, candidate, points, ignored, None, work)
    }

    pub(in crate::ovg_seed::flat_search) fn hierarchy_corridor_is_clear(
        &self,
        paths: &[Vec<Point>],
        candidate: usize,
        points: &[Point],
        obstacles: RouteObstacles<'_>,
        work: &mut usize,
    ) -> Result<bool, Error> {
        self.hierarchy_corridor_ignoring_moving(
            paths,
            candidate,
            points,
            &[candidate],
            obstacles,
            work,
        )
    }

    pub(in crate::ovg_seed::flat_search) fn hierarchy_corridor_ignoring_moving(
        &self,
        paths: &[Vec<Point>],
        candidate: usize,
        points: &[Point],
        moving: &[usize],
        obstacles: RouteObstacles<'_>,
        work: &mut usize,
    ) -> Result<bool, Error> {
        self.corridor(paths, candidate, points, moving, Some(obstacles), work)
    }

    pub(in crate::ovg_seed::flat_search) fn hierarchy_strip_is_clear(
        &self,
        paths: &[Vec<Point>],
        strip: Rectangle,
        endpoints: [usize; 2],
        moving_edges: &[usize],
        obstacles: RouteObstacles<'_>,
        work: &mut usize,
    ) -> Result<bool, Error> {
        self.clear(paths, strip, endpoints, moving_edges, Some(obstacles), work)
    }

    fn corridor(
        &self,
        paths: &[Vec<Point>],
        candidate: usize,
        points: &[Point],
        ignored: &[usize],
        obstacles: Option<RouteObstacles<'_>>,
        work: &mut usize,
    ) -> Result<bool, Error> {
        let edge = &self.edges[candidate];
        let endpoints = edge.owners;
        let old = &paths[candidate];
        for (index, marker) in marker_bounds(edge, points).into_iter().enumerate() {
            let [new, old] = if index == 0 {
                [points[0], old[0]]
            } else {
                [points[points.len() - 1], old[old.len() - 1]]
            };
            let against = obstacles.map_or(endpoints, |_| [endpoints[index]; 2]);
            if new != old
                && let Some(marker) = marker
                && !self.clear(paths, marker, against, ignored, obstacles, work)?
            {
                return Ok(false);
            }
        }
        for (index, pair) in points.windows(2).enumerate() {
            let strip = shaft_bounds(pair);
            if !self.clear(paths, strip, endpoints, ignored, obstacles, work)? {
                return Ok(false);
            }
            if let Some(corner) = corner_bounds(points, index + 1)
                && !self.clear(paths, corner, endpoints, ignored, obstacles, work)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn clear(
        &self,
        paths: &[Vec<Point>],
        strip: Rectangle,
        endpoints: [usize; 2],
        ignored: &[usize],
        obstacles: Option<RouteObstacles<'_>>,
        work: &mut usize,
    ) -> Result<bool, Error> {
        for (index, node) in self.active_nodes() {
            step(work)?;
            let bounds = Rectangle::from(node);
            if !endpoints.contains(&index)
                && overlaps(bounds, strip)
                && !inside_shared_container(index, bounds, strip, endpoints, obstacles, work)?
            {
                return Ok(false);
            }
        }
        for &label in self.labels {
            step(work)?;
            if overlaps(label, strip) {
                return Ok(false);
            }
        }
        for (index, (edge, path)) in self.edges.iter().zip(paths).enumerate() {
            charge(work, path.len() + 2)?;
            if ignored.contains(&index) {
                continue;
            }
            for (leg, pair) in path.windows(2).enumerate() {
                if strip.intersects(pair[0], pair[1])
                    || corner_bounds(path, leg + 1).is_some_and(|corner| overlaps(corner, strip))
                {
                    return Ok(false);
                }
            }
            for marker in marker_bounds(edge, path).into_iter().flatten() {
                if overlaps(marker, strip) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn inside_shared_container(
    container: usize,
    bounds: Rectangle,
    strip: Rectangle,
    [from, to]: [usize; 2],
    obstacles: Option<RouteObstacles<'_>>,
    work: &mut usize,
) -> Result<bool, Error> {
    let Some(obstacles) = obstacles else {
        return Ok(false);
    };
    let [[left, right], [top, bottom]] = bounds.limits();
    let [[x, far_x], [y, far_y]] = strip.limits();
    Ok(x > left
        && far_x < right
        && y > top
        && far_y < bottom
        && obstacles.ancestor(from, container, work)?
        && (from == to || obstacles.ancestor(to, container, work)?))
}

pub(in crate::ovg_seed::flat_search) fn supports_marker(edge: &OrdinaryEdge) -> bool {
    edge.appearance
        .stroke_width
        .as_deref()
        .is_none_or(|width| width == "2")
        && edge
            .arrowheads
            .iter()
            .all(|arrow| matches!(arrow.as_str(), "" | "none" | "triangle"))
}

pub(in crate::ovg_seed::flat_search) fn shaft_bounds(pair: &[Point]) -> Rectangle {
    let [a, b] = [pair[0], pair[1]];
    Rectangle {
        x: a.x.min(b.x) - 1.0,
        y: a.y.min(b.y) - 1.0,
        width: (b.x - a.x).abs() + 2.0,
        height: (b.y - a.y).abs() + 2.0,
    }
}

pub(in crate::ovg_seed::flat_search) fn overlaps(first: Rectangle, second: Rectangle) -> bool {
    first.x < second.x + second.width
        && first.x + first.width > second.x
        && first.y < second.y + second.height
        && first.y + first.height > second.y
}

pub(in crate::ovg_seed::flat_search) fn marker_bounds(
    edge: &OrdinaryEdge,
    path: &[Point],
) -> [Option<Rectangle>; 2] {
    let last = path.len() - 1;
    [([path[0], path[1]], 0), ([path[last], path[last - 1]], 1)].map(|([tip, next], index)| {
        if edge.arrowheads[index] != "triangle" {
            return None;
        }
        let mut marker = Rectangle {
            x: tip.x,
            y: tip.y,
            width: MARKER_PITCH,
            height: MARKER_PITCH,
        };
        if next.x == tip.x {
            marker.x -= MARKER_PITCH / 2.0;
            if next.y < tip.y {
                marker.y -= MARKER_PITCH;
            }
        } else {
            marker.y -= MARKER_PITCH / 2.0;
            if next.x < tip.x {
                marker.x -= MARKER_PITCH;
            }
        }
        Some(marker)
    })
}

pub(in crate::ovg_seed::flat_search) fn corner_bounds(
    points: &[Point],
    index: usize,
) -> Option<Rectangle> {
    if index == 0 || index >= points.len() - 1 {
        return None;
    }
    let [p, c, q] = [points[index - 1], points[index], points[index + 1]];
    if p.x == q.x || p.y == q.y {
        return None;
    }
    let radius = CORNER_RADIUS;
    let short_before = index > 1 && length(&[p, c]) < 2.0 * radius;
    let short_after = index < points.len() - 2 && length(&[c, q]) < 2.0 * radius;
    if short_before || short_after {
        return Some(Rectangle {
            x: c.x - radius - 1.0,
            y: c.y - radius - 1.0,
            width: 2.0 * radius + 2.0,
            height: 2.0 * radius + 2.0,
        });
    }
    let x = if p.x < c.x || q.x < c.x {
        c.x - radius
    } else {
        c.x
    };
    let y = if p.y < c.y || q.y < c.y {
        c.y - radius
    } else {
        c.y
    };
    Some(Rectangle {
        x: x - 1.0,
        y: y - 1.0,
        width: radius + 2.0,
        height: radius + 2.0,
    })
}
