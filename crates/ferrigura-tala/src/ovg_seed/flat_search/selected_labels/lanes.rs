// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{selected_label_clearance,hierarchy_fan_clearance}.go.

use crate::{Error, NodeGeometry, Point};

use super::super::detours::paint::{CORNER_RADIUS, MARKER_PITCH, overlaps};
use super::super::nudge_channels::safety::same_direction;
use super::super::shortcut::bends;
use super::{
    OrdinaryEdge, Rectangle, SelectedNodeText, SelectedRouteLabels, SelectedRouteText, step,
};

const LABEL_PADDING: f64 = 5.0;

pub(super) fn loop_corners(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    labels: SelectedRouteLabels,
    index: usize,
    path: &[Point],
) -> Vec<Vec<Point>> {
    let owner = edges[index].owners[0];
    if path.len() != 5
        || bends(path) != 3
        || (!labels.main && !labels.endpoints.into_iter().any(|present| present))
        || edges
            .iter()
            .enumerate()
            .any(|(i, edge)| i != index && edge.owners == [owner; 2])
    {
        return Vec::new();
    }
    let node = &nodes[owner];
    let center = Point {
        x: node.x + node.width / 2.0,
        y: node.y + node.height / 2.0,
    };
    let mut candidates = Vec::new();
    for [flip_x, flip_y] in [[false, true], [true, false], [true, true]] {
        let path = path
            .iter()
            .map(|point| Point {
                x: if flip_x {
                    2.0 * center.x - point.x
                } else {
                    point.x
                },
                y: if flip_y {
                    2.0 * center.y - point.y
                } else {
                    point.y
                },
            })
            .collect::<Vec<_>>();
        candidates.push(path.clone());
        for (end, present) in labels.endpoints.into_iter().enumerate() {
            if !present {
                continue;
            }
            let (first, elbow) = terminal(path.len(), end);
            let axis = if path[first].y == path[elbow].y {
                Axis::X
            } else {
                Axis::Y
            };
            let elbow_lane = axis.coordinate(path[elbow]);
            let lane =
                elbow_lane + CORNER_RADIUS.copysign(elbow_lane - axis.coordinate(path[first]));
            let mut extended = path.clone();
            extended[elbow] = axis.move_to(path[elbow], lane);
            extended[2] = axis.move_to(path[2], lane);
            candidates.push(extended);
        }
    }
    candidates
}

pub(super) fn port_lanes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    node_text: &[Option<SelectedNodeText>],
    edge_text: &[SelectedRouteText],
    index: usize,
    path: &[Point],
    work: &mut usize,
) -> Result<Vec<Vec<Point>>, Error> {
    let mut candidates = Vec::new();
    for (end, owner) in edges[index].owners.into_iter().enumerate() {
        step(work)?;
        let node = &nodes[owner];
        let (first, second) = terminal(path.len(), end);
        let tip = path[first];
        let next = path[second];
        let Some(axis) = endpoint_face_axis(node, tip, next) else {
            continue;
        };
        let slot = axis.coordinate(tip);
        let mut slots = Vec::new();
        if let Some(label) = node_text[owner].filter(|label| label.outside) {
            let [low, high] = axis.range(label.area);
            let opposite = axis.other();
            let [p_low, p_high] = opposite.range(label.area);
            let a = opposite.coordinate(tip);
            let b = opposite.coordinate(next);
            if slot >= low - MARKER_PITCH / 2.0
                && slot <= high + MARKER_PITCH / 2.0
                && a.min(b) < p_high
                && a.max(b) > p_low
            {
                slots.extend([
                    low - MARKER_PITCH / 2.0 - 1.0,
                    high + MARKER_PITCH / 2.0 + 1.0,
                ]);
            }
        }
        if let Some(own) = edge_text[index].endpoints[end] {
            let [a, b] = axis.range(own);
            for (i, other) in edges.iter().enumerate() {
                step(work)?;
                if i == index || other.owners[0] == other.owners[1] {
                    continue;
                }
                let Some(other_end) = other.owners.iter().position(|node| *node == owner) else {
                    continue;
                };
                if let Some(text) = edge_text[i].endpoints[other_end]
                    && overlaps(own, text)
                {
                    let [low, high] = axis.range(text);
                    slots.extend([
                        slot + low - b - LABEL_PADDING,
                        slot + high - a + LABEL_PADDING,
                    ]);
                }
            }
        }
        slots.sort_by(f64::total_cmp);
        slots.dedup_by(|a, b| a == b);
        for slot in slots {
            step(work)?;
            let lane = slot.round();
            if !axis.can_fit(node, lane) {
                continue;
            }
            let mut points = path.to_vec();
            points[first] = axis.move_to(tip, lane);
            points[second] = axis.move_to(next, lane);
            if points.len() == 2 {
                let other = &nodes[edges[index].owners[1 - end]];
                let Some(other_axis) = endpoint_face_axis(other, points[second], points[first])
                else {
                    continue;
                };
                if !other_axis.can_fit(other, lane) {
                    continue;
                }
            } else {
                let next_index = 2 * second - first;
                if !same_direction(
                    path[second],
                    path[next_index],
                    points[second],
                    points[next_index],
                ) {
                    continue;
                }
            }
            candidates.push(points);
        }
    }
    Ok(candidates)
}

fn terminal(len: usize, end: usize) -> (usize, usize) {
    if end == 0 { (0, 1) } else { (len - 1, len - 2) }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn coordinate(self, point: Point) -> f64 {
        match self {
            Self::X => point.x,
            Self::Y => point.y,
        }
    }

    fn move_to(self, mut point: Point, lane: f64) -> Point {
        match self {
            Self::X => point.x = lane,
            Self::Y => point.y = lane,
        }
        point
    }

    fn other(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::X,
        }
    }

    fn range(self, area: Rectangle) -> [f64; 2] {
        let [x, y] = area.limits();
        match self {
            Self::X => x,
            Self::Y => y,
        }
    }

    fn can_fit(self, node: &NodeGeometry, lane: f64) -> bool {
        let [low, high] = self.range(Rectangle::from(node));
        lane >= low + MARKER_PITCH / 2.0 && lane <= high - MARKER_PITCH / 2.0
    }
}

fn endpoint_face_axis(node: &NodeGeometry, tip: Point, next: Point) -> Option<Axis> {
    if tip.x == next.x
        && ((tip.y == node.y && next.y < tip.y)
            || (tip.y == node.y + node.height && next.y > tip.y))
    {
        Some(Axis::X)
    } else if tip.y == next.y
        && ((tip.x == node.x && next.x < tip.x) || (tip.x == node.x + node.width && next.x > tip.x))
    {
        Some(Axis::Y)
    } else {
        None
    }
}
