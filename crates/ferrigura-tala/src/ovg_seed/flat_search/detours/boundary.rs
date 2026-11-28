// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ordinary_detours,hierarchy_corridors,hierarchy_fan_clearance}.go.

use crate::{Error, NodeGeometry, Point};

use super::paint::{MARKER_PITCH, PaintObstacles};
use super::{Rectangle, changed_route_is_clear, charge, length, orthogonal, segments_meet};

/// Geometry policy for one node already positioned by the layout candidate.
#[derive(Clone, Copy)]
pub struct DetourNode {
    pub parent: Option<usize>,
    pub container: bool,
    pub rectangular: bool,
    pub visible: bool,
    /// The node already uses a hierarchy or tree route.
    pub ranked: bool,
}

/// Structural metadata associated with a closed ordinary polyline inventory.
#[derive(Clone, Copy)]
pub struct DetourPolicy<'a> {
    pub nodes: &'a [DetourNode],
    /// Table column attachments and other routes owned by different policies.
    pub fixed_edges: &'a [bool],
}

impl DetourPolicy<'_> {
    pub(super) fn valid(self, num_nodes: usize, num_edges: usize) -> bool {
        if self.nodes.len() != num_nodes || self.fixed_edges.len() != num_edges {
            return false;
        }
        for node in self.nodes {
            let mut remaining = num_nodes;
            let mut parent = node.parent;
            while let Some(index) = parent {
                let Some(ancestor) = self.nodes.get(index) else {
                    return false;
                };
                if !ancestor.container || remaining == 0 {
                    return false;
                }
                parent = ancestor.parent;
                remaining -= 1;
            }
        }
        true
    }

    fn encloses(self, ancestor: usize, owner: usize) -> bool {
        let mut parent = self.nodes[owner].parent;
        while let Some(node) = parent {
            if node == ancestor {
                return true;
            }
            parent = self.nodes[node].parent;
        }
        false
    }
}

pub(super) fn repair_boundary_detour(
    paint: &PaintObstacles<'_>,
    policy: DetourPolicy<'_>,
    paths: &[Vec<Point>],
    index: usize,
    work: &mut usize,
) -> Result<Option<Vec<Point>>, Error> {
    let data = &paint.edges[index];
    let mut ancestors = Vec::new();
    for (owner, data_node) in policy.nodes.iter().enumerate() {
        charge(work, 1 + 2 * paint.nodes.len())?;
        if !data.owners.contains(&owner)
            && data_node.container
            && data.owners.iter().any(|&end| policy.encloses(owner, end))
        {
            if !data_node.visible || !data_node.rectangular {
                return Ok(None);
            }
            ancestors.push(owner);
        }
    }
    let current = &paths[index];
    let Some(old) = ancestors
        .iter()
        .map(|&owner| wall_transitions(current, Rectangle::from(&paint.nodes[owner])))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    let paint = paint.without_nodes(&ancestors);
    let obstacles: Vec<_> = paint.active_nodes().map(|(_, body)| body.clone()).collect();

    for (wall, (&owner, &old_count)) in ancestors.iter().zip(&old).enumerate() {
        if old_count < 2 {
            continue;
        }
        let body = Rectangle::from(&paint.nodes[owner]);
        for at in 1..current.len() - 2 {
            let [p, q] = [current[at], current[at + 1]];
            let x_axis = p.x == q.x;
            let [lower, upper] = interval(body, x_axis);
            let lane = coordinate(p, x_axis);
            if (lower..=upper).contains(&lane) {
                continue;
            }
            charge(work, 1 + obstacles.len() + paint.labels().len())?;
            let bands = bands(&obstacles, paint.labels(), [p, q], body, x_axis);
            for adjacent in bands.windows(2) {
                charge(work, 1 + ancestors.len() * current.len())?;
                if (adjacent[1] - adjacent[0]).abs() < MARKER_PITCH {
                    continue;
                }
                let middle = ((adjacent[1] + adjacent[0]) / 2.0).round();
                let mut candidate = current.clone();
                candidate[at] = on_axis(p, x_axis, middle);
                candidate[at + 1] = on_axis(q, x_axis, middle);
                if !orthogonal(&candidate) || length(&candidate) >= length(current) {
                    continue;
                }
                let improved =
                    ancestors
                        .iter()
                        .zip(&old)
                        .enumerate()
                        .all(|(at, (&ancestor, &prior))| {
                            let shape = Rectangle::from(&paint.nodes[ancestor]);
                            wall_transitions(&candidate, shape)
                                .is_some_and(|new| new <= prior && (at != wall || new < prior))
                        });
                if improved && corridor_clear(&paint, &obstacles, paths, index, &candidate, work)? {
                    return Ok(Some(candidate));
                }
            }
        }
    }
    Ok(None)
}

fn wall_transitions(points: &[Point], node: Rectangle) -> Option<usize> {
    let mut count = 0;
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let horizontal = a.y == b.y;
        let [left, right] = interval(node, horizontal);
        let [near, far] = interval(node, !horizontal);
        let track = coordinate(a, !horizontal);
        let [start, end] = sorted([coordinate(a, horizontal), coordinate(b, horizontal)]);
        if track < near || track > far || end < left || start > right {
            continue;
        }
        if track == near
            || track == far
            || [start, end].iter().any(|end| *end == left || *end == right)
        {
            return None;
        }
        count +=
            usize::from(start < left && left < end) + usize::from(start < right && right < end);
    }
    Some(count)
}

fn bands(
    obstacles: &[NodeGeometry],
    labels: &[Rectangle],
    [from, to]: [Point; 2],
    shape: Rectangle,
    x_axis: bool,
) -> Vec<f64> {
    let [lower, upper] = interval(shape, x_axis);
    let [from_cross, to_cross] = sorted([coordinate(from, !x_axis), coordinate(to, !x_axis)]);
    let mut bands = vec![lower, upper];
    for obstacle in obstacles
        .iter()
        .map(Rectangle::from)
        .chain(labels.iter().copied())
    {
        let [start, end] = interval(obstacle, !x_axis);
        if from_cross <= end && start <= to_cross {
            bands.extend(interval(obstacle, x_axis).map(|edge| upper.min(lower.max(edge))));
        }
    }
    bands.sort_by(f64::total_cmp);
    bands.dedup_by(|first, second| *first == *second);
    if coordinate(from, x_axis) > upper {
        bands.reverse();
    }
    bands
}

fn corridor_clear(
    paint: &PaintObstacles<'_>,
    obstacles: &[NodeGeometry],
    paths: &[Vec<Point>],
    index: usize,
    candidate: &[Point],
    work: &mut usize,
) -> Result<bool, Error> {
    let current = &paths[index];
    let endpoints = |size| [[0, 1], [size - 1, size - 2]];
    let occupied = |path: &[Point], [tip, next]: [usize; 2]| {
        (path[tip].x - path[next].x).hypot(path[tip].y - path[next].y)
    };
    for (at, (before, after)) in endpoints(current.len())
        .into_iter()
        .zip(endpoints(candidate.len()))
        .enumerate()
    {
        let arrow = &paint.edges[index].arrowheads[at];
        if !arrow.is_empty()
            && arrow != "none"
            && occupied(candidate, after) < 20.0_f64.min(occupied(current, before))
        {
            return Ok(false);
        }
    }
    for (index, first) in candidate.windows(2).enumerate() {
        if candidate
            .windows(2)
            .skip(index + 2)
            .any(|other| segments_meet(first, other))
        {
            return Ok(false);
        }
    }
    if !changed_route_is_clear(obstacles, current, candidate, true, work)? {
        return Ok(false);
    }
    paint.corridor_is_clear(paths, index, candidate, work)
}

fn interval(rect: Rectangle, x_axis: bool) -> [f64; 2] {
    rect.limits()[usize::from(!x_axis)]
}

fn sorted([a, b]: [f64; 2]) -> [f64; 2] {
    [a.min(b), a.max(b)]
}

fn coordinate(point: Point, x_axis: bool) -> f64 {
    if x_axis { point.x } else { point.y }
}

fn on_axis(mut point: Point, x_axis: bool, coordinate: f64) -> Point {
    if x_axis {
        point.x = coordinate;
    } else {
        point.y = coordinate;
    }
    point
}
