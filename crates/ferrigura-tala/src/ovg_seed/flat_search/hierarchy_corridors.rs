// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/hierarchy_corridors.go.

use crate::{Error, NodeGeometry, Point};

use super::detours::paint::{MARKER_PITCH, PaintObstacles};
use super::nudge_channels::safety::{RouteObstacles, same_direction};
use super::shortcut::geometry::candidate_safe;
use super::shortcut::{EPSILON, INPUT_LIMIT, SPACING, length, orthogonal};
use super::{PositionedText, Rectangle, step};
use crate::layout_graph::route_port::is_u_shaped;

#[derive(Clone, Copy)]
pub(crate) struct HierarchyRouteNode {
    pub(crate) group: Option<usize>,
    pub(crate) tree: bool,
    pub(crate) automatic_port: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct HierarchyRoutes<'a> {
    pub(crate) obstacles: RouteObstacles<'a>,
    pub(crate) labeled_edges: &'a [bool],
    pub(crate) nodes: &'a [HierarchyRouteNode],
    pub(crate) incident: &'a [Vec<usize>],
}

impl HierarchyRoutes<'_> {
    fn valid_inventory(self, paths: &[Vec<Point>]) -> bool {
        let RouteObstacles { nodes, edges, .. } = self.obstacles;
        self.obstacles.has_valid_inventory()
            && edges.len() == paths.len()
            && edges.len() == self.labeled_edges.len()
            && nodes.len() == self.nodes.len()
            && nodes.len() == self.incident.len()
            && edges
                .iter()
                .all(|edge| edge.owners.iter().all(|&owner| owner < nodes.len()))
            && self.incident.iter().enumerate().all(|(owner, slots)| {
                slots.iter().all(|&slot| {
                    edges
                        .get(slot)
                        .is_some_and(|edge| edge.owners.contains(&owner))
                })
            })
    }

    fn free_edge(self, index: usize) -> bool {
        let edge = &self.obstacles.edges[index];
        let [from, to] = edge.owners;
        !edge.invisible
            && !self.labeled_edges[index]
            && from != to
            && self.nodes[from].group.is_some()
            && self.nodes[from].group == self.nodes[to].group
    }
}

mod fan;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use fan::refine_hierarchy_fan_ports;

pub(crate) fn refine_hierarchy_corridors(
    input: HierarchyRoutes<'_>,
    paths: &mut [Vec<Point>],
    texts: &[PositionedText],
    work: &mut usize,
) -> Result<(), Error> {
    match refine(input, paths, texts, work) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

fn refine(
    input: HierarchyRoutes<'_>,
    paths: &mut [Vec<Point>],
    texts: &[PositionedText],
    work: &mut usize,
) -> Result<(), Error> {
    let HierarchyRoutes {
        obstacles,
        nodes: metadata,
        incident,
        ..
    } = input;
    let RouteObstacles {
        nodes,
        edges,
        parents,
        ..
    } = obstacles;
    if nodes.len() > INPUT_LIMIT
        || edges.len() > INPUT_LIMIT
        || paths.iter().map(Vec::len).sum::<usize>() > INPUT_LIMIT
    {
        return Ok(());
    }
    if !input.valid_inventory(paths) {
        return Err(Error::InvalidGraph);
    }
    let eligible = |index: usize, points: &[Point]| {
        let [from, to] = edges[index].owners;
        (3..=4).contains(&points.len())
            && input.free_edge(index)
            && !metadata[from].tree
            && !metadata[to].tree
            && parents.get(from) == parents.get(to)
    };
    if !paths
        .iter()
        .enumerate()
        .any(|(index, path)| eligible(index, path))
    {
        return Ok(());
    }
    let label_boxes: Vec<_> = texts.iter().map(|text| text.area).collect();
    let Some(paint) = PaintObstacles::new(nodes, edges, paths, &label_boxes, work)? else {
        return Ok(());
    };
    let mut staged = paths.to_vec();
    for (index, edge) in edges.iter().enumerate() {
        step(work)?;
        let old = &staged[index];
        if !eligible(index, old) {
            continue;
        }
        let [from, to] = edge.owners;
        let candidates = if old.len() == 3 {
            shorten_shared_exit(
                obstacles,
                &staged,
                index,
                &incident[from],
                metadata[from],
                work,
            )?
            .into_iter()
            .collect()
        } else if is_u_shaped(old) {
            contract_exterior_lane(nodes, old, work)?
                .into_iter()
                .collect()
        } else if metadata[from].automatic_port && metadata[to].automatic_port {
            straight_lanes(&nodes[from], &nodes[to], old)
        } else {
            Vec::new()
        };
        for points in candidates {
            let last = points.len() - 1;
            let prior = old.len() - 1;
            if !orthogonal(&points)
                || length(&points) >= length(old) - EPSILON
                || !same_direction(old[0], old[1], points[0], points[1])
                || !same_direction(old[prior - 1], old[prior], points[last - 1], points[last])
                || !candidate_safe(obstacles, index, &staged, &points, texts, false, work)?
                || !paint.hierarchy_corridor_is_clear(&staged, index, &points, obstacles, work)?
            {
                continue;
            }
            staged[index] = points;
            break;
        }
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

fn coordinate(point: Point, x_axis: bool) -> f64 {
    if x_axis { point.x } else { point.y }
}

fn at_coordinate(mut point: Point, x_axis: bool, value: f64) -> Point {
    if x_axis {
        point.x = value;
    } else {
        point.y = value;
    }
    point
}

fn side_range(node: &NodeGeometry, x_axis: bool) -> [f64; 2] {
    Rectangle::from(node).limits()[usize::from(!x_axis)]
}

fn can_slide(node: &NodeGeometry, point: Point, x_axis: bool, lane: f64) -> bool {
    let [lo, hi] = side_range(node, x_axis);
    let faces = side_range(node, !x_axis);
    faces.contains(&coordinate(point, !x_axis))
        && lane >= lo + MARKER_PITCH / 2.0
        && lane <= hi - MARKER_PITCH / 2.0
}

fn straight_lanes(from: &NodeGeometry, to: &NodeGeometry, points: &[Point]) -> Vec<Vec<Point>> {
    let [p, q] = [points[0], points[3]];
    let x_axis = p.x == points[1].x;
    let [a, b] = side_range(from, x_axis);
    let [c, d] = side_range(to, x_axis);
    let (lo, hi) = (a.max(c), b.min(d));
    if lo >= hi {
        return Vec::new();
    }
    [
        coordinate(p, x_axis),
        coordinate(q, x_axis),
        ((lo + hi) / 2.0).round(),
    ]
    .into_iter()
    .filter(|&lane| can_slide(from, p, x_axis, lane) && can_slide(to, q, x_axis, lane))
    .map(|lane| {
        vec![
            at_coordinate(p, x_axis, lane),
            at_coordinate(q, x_axis, lane),
        ]
    })
    .collect()
}

fn contract_exterior_lane(
    nodes: &[NodeGeometry],
    points: &[Point],
    work: &mut usize,
) -> Result<Option<Vec<Point>>, Error> {
    let x_axis = points[0].x != points[1].x;
    let first = coordinate(points[1], x_axis);
    let sign = 1.0_f64.copysign(first - coordinate(points[0], x_axis));
    let [u, v] = [
        coordinate(points[1], !x_axis),
        coordinate(points[2], !x_axis),
    ];
    let mut outer = f64::NEG_INFINITY;
    for node in nodes {
        step(work)?;
        let [lo, hi] = side_range(node, !x_axis);
        if lo <= u.max(v) && hi >= u.min(v) {
            let [lo, hi] = side_range(node, x_axis);
            outer = outer.max((sign * lo).max(sign * hi));
        }
    }
    let lane = sign * (outer + SPACING);
    if lane.is_infinite() || sign * (first - lane) <= EPSILON {
        return Ok(None);
    }
    Ok(Some(vec![
        points[0],
        at_coordinate(points[1], x_axis, lane),
        at_coordinate(points[2], x_axis, lane),
        points[3],
    ]))
}

fn shorten_shared_exit(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    index: usize,
    incident: &[usize],
    node: HierarchyRouteNode,
    work: &mut usize,
) -> Result<Option<Vec<Point>>, Error> {
    let before = &paths[index];
    let edge = &obstacles.edges[index];
    let [from, to] = edge.owners;
    let stem = length(&before[..2]);
    if !node.automatic_port || !unmarked(&edge.arrowheads[0]) || stem < SPACING {
        return Ok(None);
    }
    let mut sharing = false;
    for &other in incident {
        step(work)?;
        if other == index {
            continue;
        }
        let route = &paths[other];
        let neighbor = &obstacles.edges[other];
        if neighbor.owners[1] == from && route.last() == before.first() {
            return Ok(None);
        }
        if neighbor.owners[0] != from || route.first() != before.first() {
            continue;
        }
        if sharing
            || neighbor.owners[1] == to
            || neighbor.owners[0] == neighbor.owners[1]
            || !unmarked(&neighbor.arrowheads[0])
            || !same_direction(before[0], before[1], route[0], route[1])
            || length(&route[..2]) <= stem
        {
            return Ok(None);
        }
        sharing = true;
    }
    let x_axis = before[0].x == before[1].x;
    let lane = coordinate(before[0], x_axis)
        + SPACING.copysign(coordinate(before[2], x_axis) - coordinate(before[1], x_axis));
    if !sharing || !can_slide(&obstacles.nodes[from], before[0], x_axis, lane) {
        return Ok(None);
    }
    Ok(Some(vec![
        at_coordinate(before[0], x_axis, lane),
        at_coordinate(before[1], x_axis, lane),
        before[2],
    ]))
}

fn unmarked(arrow: &str) -> bool {
    matches!(arrow, "" | "none")
}

#[cfg(test)]
mod tests;
