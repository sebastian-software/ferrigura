// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{symmetry,obstruction_bounds}.go.

use super::super::source_mul_add;
use super::{Evaluation, ViewId};
use crate::context::Cancelled;
use crate::layout_graph::geometry::{Bounds, interval_gap, segment_intersects_box};
use crate::{Point, geometry::Box};

impl Evaluation<'_, '_> {
    pub(super) fn pair_score(
        &self,
        node: usize,
        view: ViewId,
        neighbors: &[usize],
        matched: &mut [bool],
    ) -> Result<f64, Cancelled> {
        self.poll.check()?;
        if neighbors.len() < 2 {
            return Ok(0.0);
        }
        matched.fill(false);
        let center = self.body(node);
        let axis = center_point(center);
        let [x, y] = bounds(center);
        let parent = self.raw_parent(node);
        let exact_poll = self.poll.is_exact_poll();
        let mut score = 0.0;
        for (i, &first) in neighbors.iter().enumerate() {
            self.poll.at(i)?;
            // The last neighbor has no other left to pair with.
            if matched[i] || i + 1 == neighbors.len() {
                continue;
            }
            let first_parent = self.raw_parent(first);
            let first_body = self.body(first);
            let first_area = first_body.width * first_body.height;
            let [a, b] = bounds(first_body);
            let tolerance = self.arena.view(self.view(first)).cell_size;
            let mut best = None;
            let mut best_value = 0.0;
            for (j, &second) in neighbors.iter().enumerate().skip(i + 1) {
                self.poll.at(j - i - 1)?;
                if matched[j] || first_parent != self.raw_parent(second) {
                    continue;
                }
                let second_body = self.body(second);
                let second_area = second_body.width * second_body.height;
                if first_area > 2.0 * second_area || second_area > 2.0 * first_area {
                    continue;
                }
                let [c, d] = bounds(second_body);
                let value = if mirrored(axis.x, [a, b], [c, d], tolerance) {
                    alignment_value(y, b, d)
                } else if mirrored(axis.y, [b, a], [d, c], tolerance) {
                    alignment_value(x, a, c)
                } else {
                    continue;
                };
                if !exact_poll && value <= best_value {
                    continue;
                }
                if self.obstructed(
                    [node, first, second],
                    [axis, center_point(first_body), center_point(second_body)],
                    [
                        self.children(view, parent),
                        if first_parent != parent {
                            self.children(view, first_parent)
                        } else {
                            &[]
                        },
                    ],
                )? {
                    continue;
                }
                if value > best_value {
                    best = Some(j);
                    best_value = value;
                    if value == 2.0 {
                        break;
                    }
                }
            }
            if let Some(other) = best {
                matched[i] = true;
                matched[other] = true;
                score += best_value;
            }
        }
        self.poll.check()?;
        Ok(score)
    }

    fn obstructed(
        &self,
        nodes: [usize; 3],
        points: [Point; 3],
        rows: [&[usize]; 2],
    ) -> Result<bool, Cancelled> {
        let view = self.view(nodes[0]);
        let envelope = Envelope::from_points(points);
        let [center, first, second] = points;
        for siblings in rows {
            for (index, &sibling) in siblings.iter().enumerate() {
                self.poll.at(index)?;
                if self.arena.node_state[sibling].graph != Some(view) || nodes.contains(&sibling) {
                    continue;
                }
                let Some(body) = self.arena.node_box(sibling).expect("valid obstacle slot") else {
                    continue;
                };
                let area = bounds(body);
                if envelope.excludes(area)
                    || nodes
                        .iter()
                        .any(|&node| self.arena.is_descendant_of(node, sibling))
                    || nodes
                        .iter()
                        .any(|&node| self.arena.is_descendant_of(sibling, node))
                {
                    continue;
                }
                if segment_intersects_box(Some(center), Some(first), Some(area))
                    || segment_intersects_box(Some(center), Some(second), Some(area))
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn body(&self, node: usize) -> Box {
        self.arena
            .node_box(node)
            .expect("valid symmetry node")
            .expect("positioned symmetry node")
    }
}

struct Envelope {
    limits: Bounds,
    usable: bool,
}

impl Envelope {
    fn from_points(points: [Point; 3]) -> Self {
        let mut limits = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        let mut usable = true;
        const LIMIT: f64 = f64::MAX / 8.0;
        for point in points {
            for (axis, coord) in [point.x, point.y].into_iter().enumerate() {
                usable &= (-LIMIT..=LIMIT).contains(&coord);
                limits[axis][0] = limits[axis][0].min(coord);
                limits[axis][1] = limits[axis][1].max(coord);
            }
        }
        Self { limits, usable }
    }

    fn excludes(&self, body: Bounds) -> bool {
        self.usable
            && body.iter().flatten().all(|value| value.is_finite())
            && body
                .into_iter()
                .zip(self.limits)
                .any(|([start, end], [lower, upper])| {
                    (start < lower && end < lower) || (start > upper && end > upper)
                })
    }
}

fn bounds(body: Box) -> Bounds {
    [[body.x, body.right()], [body.y, body.bottom()]]
}

fn center_point(body: Box) -> Point {
    Point {
        x: source_mul_add(body.width, 0.5, body.x),
        y: source_mul_add(body.height, 0.5, body.y),
    }
}

pub(super) fn distance(first: Box, second: Box) -> f64 {
    let [x, y] = bounds(first);
    let [a, b] = bounds(second);
    let dx = interval_gap(x, a);
    let dy = interval_gap(y, b);
    if dx == 0.0 {
        dy.abs()
    } else if dy == 0.0 {
        dx.abs()
    } else {
        source_mul_add(dy, dy, dx * dx).sqrt()
    }
}

fn alignment_value(center: [f64; 2], first: [f64; 2], second: [f64; 2]) -> f64 {
    let overlaps = |span: [f64; 2]| center[0] <= span[1] && center[1] >= span[0];
    if overlaps(first) && overlaps(second) {
        2.0
    } else {
        0.5
    }
}

fn mirrored(axis: f64, first: Bounds, second: Bounds, tolerance: f64) -> bool {
    let [[left_a, right_a], [top_a, bottom_a]] = first;
    let [[left_b, right_b], [top_b, bottom_b]] = second;
    if left_a == left_b {
        return false;
    }
    let compatible = |right, left| {
        axis > right && axis < left && ((left - axis) - (axis - right)).abs() <= tolerance
    };
    if (left_a > left_b && !compatible(right_b, left_a))
        || (left_a < left_b && !compatible(right_a, left_b))
    {
        return false;
    }
    ((top_a + bottom_a) / 2.0 - (top_b + bottom_b) / 2.0).abs() <= tolerance
}
