// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/ordinary_detours.go.

use crate::{Error, NodeGeometry, Point};

use super::super::grid::charge;
use super::shortcut::geometry::{changed_route_is_clear, segments_meet};
use super::shortcut::{bends, length, orthogonal};
use super::{OrdinaryEdge, Rectangle, step};
use crate::node_shape::SIDE_FRACTIONS;

mod boundary;
pub use boundary::{DetourNode, DetourPolicy};
pub(super) mod paint;
use paint::{CORNER_RADIUS, PaintObstacles};

const CHANNEL_SPACING: f64 = 40.0;
const ADMISSION_LIMIT: usize = 256;

/// Repairs crossed undirected doglegs on the selected, flat rectangular layout.
/// The label flags include any authored edge or endpoint captions.
/// The boxes include visible node text and the edge captions' rendered ink.
/// The selected-route aggregate quality check belongs to the caller.
/// # Errors
/// Returns invalid graph for mismatched input. Oversized and exhausted optional
/// stages leave all paths unchanged.
pub fn refine_ordinary_detours(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    painted_label_boxes: &[Rectangle],
    work: &mut usize,
) -> Result<(), Error> {
    match detour_stage(
        nodes,
        edges,
        paths,
        labeled_edges,
        painted_label_boxes,
        None,
        work,
    ) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

/// Repairs unnecessary wall crossings and crossed ordinary doglegs in a
/// positioned drawing with rectangular container geometry.
///
/// The paths and rendered text boxes must belong to the same closed polyline
/// inventory. The optional stage commits all paths together.
/// # Errors
/// Returns invalid graph for inconsistent path or policy metadata.
pub fn refine_ordinary_detours_with_policy(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    painted_label_boxes: &[Rectangle],
    policy: DetourPolicy<'_>,
    work: &mut usize,
) -> Result<(), Error> {
    match detour_stage(
        nodes,
        edges,
        paths,
        labeled_edges,
        painted_label_boxes,
        Some(policy),
        work,
    ) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

fn detour_stage(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled_edges: &[bool],
    painted_label_boxes: &[Rectangle],
    policy: Option<DetourPolicy<'_>>,
    work: &mut usize,
) -> Result<(), Error> {
    if nodes.len() > ADMISSION_LIMIT
        || edges.len() > ADMISSION_LIMIT
        || paths.len() > ADMISSION_LIMIT
        || paths.iter().map(Vec::len).sum::<usize>() > ADMISSION_LIMIT
    {
        return Ok(());
    }
    if edges.len() != paths.len()
        || edges.len() != labeled_edges.len()
        || policy.is_some_and(|policy| !policy.valid(nodes.len(), edges.len()))
        || edges
            .iter()
            .flat_map(|edge| edge.owners)
            .any(|owner| owner >= nodes.len())
    {
        return Err(Error::InvalidGraph);
    }
    let enclosed = |edge: &OrdinaryEdge| {
        policy.is_some_and(|policy| {
            edge.owners
                .iter()
                .any(|&owner| policy.nodes[owner].parent.is_some())
        })
    };
    let eligible = |index: usize, points: &[Point]| {
        let edge = &edges[index];
        if edge.owners[0] == edge.owners[1]
            || edge.invisible
            || labeled_edges[index]
            || policy.is_some_and(|policy| {
                policy.fixed_edges[index]
                    || edge.owners.iter().any(|&owner| policy.nodes[owner].ranked)
            })
        {
            return false;
        }
        if enclosed(edge) {
            return (4..=6).contains(&points.len());
        }
        points.len() == 4
            && edge
                .arrowheads
                .iter()
                .all(|arrow| arrow.is_empty() || arrow == "none")
            && policy.is_none_or(|policy| {
                edge.owners.iter().all(|&owner| {
                    let node = policy.nodes[owner];
                    !node.container && node.rectangular && node.visible
                })
            })
    };
    if !paths
        .iter()
        .enumerate()
        .any(|(index, path)| eligible(index, path))
    {
        return Ok(());
    }
    let Some(obstacles) = PaintObstacles::new(nodes, edges, paths, painted_label_boxes, work)?
    else {
        return Ok(());
    };
    let mut staged = paths.to_vec();
    for index in 0..staged.len() {
        if !eligible(index, &staged[index]) {
            continue;
        }
        let proposal = if let Some(policy) = policy.filter(|_| enclosed(&edges[index])) {
            boundary::repair_boundary_detour(&obstacles, policy, &staged, index, work)?
        } else if bends(&staged[index]) == 2 {
            repair_crossed_dogleg(&obstacles, &staged, index, work)?
        } else {
            None
        };
        if let Some(proposal) = proposal {
            staged[index] = proposal;
        }
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

fn repair_crossed_dogleg(
    obstacles: &PaintObstacles<'_>,
    paths: &[Vec<Point>],
    index: usize,
    work: &mut usize,
) -> Result<Option<Vec<Point>>, Error> {
    let current = &paths[index];
    let owners = obstacles.edges[index].owners;
    let mut crossings = 0;
    for (other_index, other) in obstacles.edges.iter().enumerate() {
        charge(work, current.len() * paths[other_index].len())?;
        if !other.invisible
            && other_index != index
            && !other.owners.iter().any(|node| owners.contains(node))
            && cross_on_straight_runs(current, &paths[other_index])
        {
            crossings += 1;
        }
    }
    if crossings < 2 {
        return Ok(None);
    }
    let original_length = length(current);
    let mut best_length = original_length + (2.0 * CHANNEL_SPACING).min(original_length / 3.0);
    let mut best = None;
    for face in [Face::Left, Face::Right, Face::Top, Face::Bottom] {
        let from = &obstacles.nodes[owners[0]];
        let to = &obstacles.nodes[owners[1]];
        let [mut low, mut high] = face.range(from);
        for node in obstacles.nodes {
            let bounds = face.range(node);
            low = low.min(bounds[0]);
            high = high.max(bounds[1]);
        }
        let lane = if face.is_negative() {
            low - CHANNEL_SPACING / 2.0
        } else {
            high + CHANNEL_SPACING / 2.0
        };
        for p in face.ports(from) {
            for q in face.ports(to) {
                let points = [p, face.move_to_lane(p, lane), face.move_to_lane(q, lane), q];
                let candidate_length = length(&points);
                if !orthogonal(&points)
                    || candidate_length >= best_length
                    || segments_meet(&points[..2], &points[2..])
                {
                    continue;
                }
                if changed_route_is_clear(obstacles.nodes, current, &points, false, work)?
                    && obstacles.corridor_is_clear(paths, index, &points, work)?
                {
                    best = Some(points.to_vec());
                    best_length = candidate_length;
                }
            }
        }
    }
    Ok(best)
}

#[derive(Clone, Copy)]
enum Face {
    Left,
    Right,
    Top,
    Bottom,
}

impl Face {
    fn is_negative(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }

    fn range(self, node: &NodeGeometry) -> [f64; 2] {
        let [x, y] = Rectangle::from(node).limits();
        match self {
            Self::Left | Self::Right => x,
            Self::Top | Self::Bottom => y,
        }
    }

    fn ports(self, node: &NodeGeometry) -> [Point; 3] {
        SIDE_FRACTIONS.map(|fraction| {
            let [x, y] = match self {
                Self::Left => [0.0, fraction],
                Self::Right => [1.0, fraction],
                Self::Top => [fraction, 0.0],
                Self::Bottom => [fraction, 1.0],
            };
            Point {
                x: node.x + (node.width * x).round(),
                y: node.y + (node.height * y).round(),
            }
        })
    }

    fn move_to_lane(self, mut point: Point, lane: f64) -> Point {
        match self {
            Self::Left | Self::Right => point.x = lane,
            Self::Top | Self::Bottom => point.y = lane,
        }
        point
    }
}

fn cross_on_straight_runs(first: &[Point], second: &[Point]) -> bool {
    let clearance = 2.0 * CORNER_RADIUS;
    first.windows(2).any(|a| {
        second.windows(2).any(|b| {
            let [mut a, mut b] = [a, b];
            if (a[0].x == a[1].x) == (b[0].x == b[1].x) {
                return false;
            }
            if a[0].x == a[1].x {
                std::mem::swap(&mut a, &mut b);
            }
            a[0].x.min(a[1].x) + clearance < b[0].x
                && b[0].x < a[0].x.max(a[1].x) - clearance
                && b[0].y.min(b[1].y) + clearance < a[0].y
                && a[0].y < b[0].y.max(b[1].y) - clearance
        })
    })
}

#[cfg(test)]
mod tests;
