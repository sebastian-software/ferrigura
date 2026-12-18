// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go and lib/geo/math.go.

use crate::geometry::GO_MATH_NAN;
pub(crate) use crate::geometry::{go_max, go_min, placement_precision_compare};
use crate::{NodeGeometry, Point, geometry::Box};

// Source: internal/layoutgraph/geometry_policy.go.
pub(crate) const NODE_GAP: f64 = 20.0;

pub(crate) mod crossings;

/// An edge route indexed from the endpoint being inspected.
#[derive(Clone, Copy)]
pub(crate) struct RouteEndpoint {
    pub(crate) edge: usize,
    pub(crate) reverse: bool,
}

impl RouteEndpoint {
    pub(crate) fn index(self, length: usize, offset: usize) -> usize {
        if self.reverse {
            length - 1 - offset
        } else {
            offset
        }
    }

    pub(crate) fn point(self, path: &[Point], offset: usize) -> Point {
        path[self.index(path.len(), offset)]
    }

    pub(crate) fn nearest(self, path: &[Point]) -> [Point; 2] {
        [self.point(path, 0), self.point(path, 1)]
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn remove_bends(self, path: &mut Vec<Point>) {
        path.drain(self.bend_range(path.len()));
    }

    pub(crate) fn bend_range(self, path_len: usize) -> std::ops::Range<usize> {
        let first = self.index(path_len, if self.reverse { 2 } else { 1 });
        first..first + 2
    }
}

pub(crate) type Bounds = [[f64; 2]; 2];

#[derive(Clone, Copy, Default)]
pub(crate) struct LoopExtents {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl LoopExtents {
    pub(crate) fn clearance(
        self,
        other_extents: Self,
        body: &NodeGeometry,
        point: Point,
        other: &NodeGeometry,
    ) -> f64 {
        let (self_x, other_x) = if point.x + body.width < other.x {
            (self.right, other_extents.left)
        } else if other.x + other.width < point.x {
            (self.left, other_extents.right)
        } else {
            (0.0, 0.0)
        };
        let (self_y, other_y) = if point.y + body.height < other.y {
            (self.bottom, other_extents.top)
        } else if other.y + other.height < point.y {
            (self.top, other_extents.bottom)
        } else {
            (0.0, 0.0)
        };
        self_x.max(self_y) + other_x.max(other_y)
    }
}

/// The source grid follows the largest side until it reaches three times
/// the smallest side. Use the pinned Go float ordering on raw dimensions.
pub(crate) fn cell_size(dimensions: impl IntoIterator<Item = (f64, f64)>) -> f64 {
    let mut shortest = f64::INFINITY;
    let mut longest = f64::NEG_INFINITY;
    for (width, height) in dimensions {
        shortest = go_min(shortest, go_min(width, height));
        longest = go_max(longest, go_max(width, height));
    }
    let cell = if longest < 3.0 * shortest {
        longest
    } else {
        3.0 * shortest / 2.0
    };
    go_max(cell.ceil(), 10.0)
}

/// Validates the raw geometry, including both computed far edges, before a
/// fitted frame or a placement candidate can use it.
pub(crate) fn finite_positioned_box(top_left: Option<Point>, width: f64, height: f64) -> bool {
    top_left.is_some_and(|Point { x, y }| {
        [x, y, width, height, x + width, y + height]
            .into_iter()
            .all(f64::is_finite)
            && width >= 0.0
            && height >= 0.0
    })
}

/// Tests direct intersection between the open interiors of node bodies.
pub(crate) fn exact_overlap(a: &NodeGeometry, b: &NodeGeometry) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// Tests open box interiors after allowing the specified strict clearance.
pub(crate) fn boxes_overlap(first: Box, second: Box, padding: f64) -> bool {
    if first.x >= second.right() + padding || second.x >= first.right() + padding {
        return false;
    }
    first.y < second.bottom() + padding && second.y < first.bottom() + padding
}

/// Checks containment including shared box boundaries.
pub(crate) fn box_covers(outer: Box, inner: Box) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

/// Shortest Euclidean distance between the closed axis intervals of two boxes.
pub(crate) fn bounds_distance([x, y]: Bounds, [u, v]: Bounds) -> f64 {
    let x_gap = interval_gap(x, u);
    let y_gap = interval_gap(y, v);
    if x_gap == 0.0 {
        return y_gap.abs();
    }
    if y_gap == 0.0 {
        return x_gap.abs();
    }
    (x_gap * x_gap + y_gap * y_gap).sqrt()
}

/// Placement distance adds the source's small center-alignment tie break.
pub(crate) fn positioned_box_distance(
    first: Point,
    first_size: [f64; 2],
    second: Point,
    second_size: [f64; 2],
) -> f64 {
    let bounds = |point: Point, [width, height]: [f64; 2]| {
        [[point.x, point.x + width], [point.y, point.y + height]]
    };
    let center = |start, length| start + length / 2.0;
    let center_x = (center(first.x, first_size[0]) - center(second.x, second_size[0])).abs()
        / (first_size[0] + second_size[0]);
    let center_y = (center(first.y, first_size[1]) - center(second.y, second_size[1])).abs()
        / (first_size[1] + second_size[1]);
    bounds_distance(bounds(first, first_size), bounds(second, second_size))
        + (1.0 / 20.0) * go_min(center_x, center_y)
}

pub(in crate::layout_graph) fn interval_gap(
    [start, end]: [f64; 2],
    [other_start, other_end]: [f64; 2],
) -> f64 {
    if end < other_start {
        other_start - end
    } else if other_end < start {
        start - other_end
    } else {
        0.0
    }
}

/// Positive for a clockwise turn and negative for a counter-clockwise turn.
pub(crate) fn orientation(p: Point, q: Point, r: Point) -> f64 {
    let pq_x = q.x - p.x;
    let pq_y = q.y - p.y;
    let pr_x = r.x - p.x;
    let pr_y = r.y - p.y;
    pq_y * pr_x - pq_x * pr_y
}

pub(crate) fn segments_intersect(a: Point, b: Point, c: Point, d: Point) -> bool {
    intersections(a, b, c, d, orientation)
}

pub(crate) fn source_segments_intersect(a: Point, b: Point, c: Point, d: Point) -> bool {
    intersections(a, b, c, d, source_orientation)
}

/// Go fuses the subtraction with the second product on ARM64.
pub(crate) fn source_orientation(p: Point, q: Point, r: Point) -> f64 {
    source_difference_of_products(q.y - p.y, r.x - p.x, q.x - p.x, r.y - p.y)
}

pub(crate) fn source_difference_of_products(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let first = a * b;
    if cfg!(target_arch = "aarch64") {
        (-c).mul_add(d, first)
    } else {
        first - c * d
    }
}

fn intersections(
    a: Point,
    b: Point,
    c: Point,
    d: Point,
    orientation: impl Fn(Point, Point, Point) -> f64,
) -> bool {
    let [abc, abd, cda, cdb] = [
        orientation(a, b, c),
        orientation(a, b, d),
        orientation(c, d, a),
        orientation(c, d, b),
    ];
    if abc == 0.0 && abd == 0.0 && cda == 0.0 && cdb == 0.0 {
        return intervals_overlap([a.x, b.x], [c.x, d.x])
            && intervals_overlap([a.y, b.y], [c.y, d.y]);
    }
    straddles(abc, abd) && straddles(cda, cdb)
}

fn intervals_overlap([a, b]: [f64; 2], [c, d]: [f64; 2]) -> bool {
    go_min(a, b) <= go_max(c, d) && go_min(c, d) <= go_max(a, b)
}

fn straddles(a: f64, b: f64) -> bool {
    a == 0.0 || b == 0.0 || (a < 0.0) != (b < 0.0)
}

/// The padded overlap predicate accepts a segment touching a corner.
pub(crate) fn box_overlaps_line(area: Box, first: Point, second: Point, padding: f64) -> bool {
    box_overlaps_line_by(area, first, second, padding, segments_intersect)
}

pub(crate) fn source_box_overlaps_line(
    area: Box,
    first: Point,
    second: Point,
    padding: f64,
) -> bool {
    box_overlaps_line_by(area, first, second, padding, source_segments_intersect)
}

fn box_overlaps_line_by(
    area: Box,
    first: Point,
    second: Point,
    padding: f64,
    intersects: impl Fn(Point, Point, Point, Point) -> bool,
) -> bool {
    let left = area.x - padding;
    let right = area.right() + padding;
    let top = area.y - padding;
    let bottom = area.bottom() + padding;
    if (first.x < left && second.x < left)
        || (first.x > right && second.x > right)
        || (first.y < top && second.y < top)
        || (first.y > bottom && second.y > bottom)
    {
        return false;
    }
    let contains = |p: Point| left <= p.x && p.x <= right && top <= p.y && p.y <= bottom;
    if contains(first) || contains(second) {
        return true;
    }
    let corners = [
        Point { x: left, y: top },
        Point { x: right, y: top },
        Point {
            x: right,
            y: bottom,
        },
        Point { x: left, y: bottom },
    ];
    corners.into_iter().enumerate().any(|(index, point)| {
        intersects(point, corners[(index + 1) % corners.len()], first, second)
    })
}

/// Intersects the line between two box centers with their rectangular borders.
pub(crate) fn rectangle_centerline(from: Box, to: Box) -> [Point; 2] {
    let center = |body: Box| Point {
        x: body.x + body.width / 2.0,
        y: body.y + body.height / 2.0,
    };
    let [first, second] = [center(from), center(to)];
    [
        intersect_border(from, first, second),
        intersect_border(to, second, first),
    ]
}

fn intersect_border(body: Box, center: Point, target: Point) -> Point {
    let dx = target.x - center.x;
    let dy = target.y - center.y;
    let mut distance = f64::INFINITY;
    for (start, end, origin, delta) in [
        (body.x, body.right(), center.x, dx),
        (body.y, body.bottom(), center.y, dy),
    ] {
        if delta > 0.0 {
            distance = go_min(distance, (end - origin) / delta);
        } else if delta < 0.0 {
            distance = go_min(distance, (start - origin) / delta);
        }
    }
    if distance == f64::INFINITY || distance <= 0.0 {
        return center;
    }
    let project = |delta, origin| {
        if cfg!(target_arch = "aarch64") {
            distance.mul_add(delta, origin)
        } else {
            origin + distance * delta
        }
    };
    Point {
        x: project(dx, center.x),
        y: project(dy, center.y),
    }
}

/// Tests whether a route crosses or overlaps a node box. A single-point
/// tangency only counts if the point is an endpoint of the route segment.
// Preserve Go's comparisons if finite inputs overflow during the calculation.
#[allow(clippy::manual_range_contains)]
pub(crate) fn source_segment_intersection(
    u0: Point,
    u1: Point,
    v0: Point,
    v1: Point,
) -> Option<Point> {
    let [ux, uy] = [u1.x - u0.x, u1.y - u0.y];
    let [vx, vy] = [v1.x - v0.x, v1.y - v0.y];
    let [dx, dy] = [v0.x - u0.x, v0.y - u0.y];
    let denominator = source_difference_of_products(uy, vx, ux, vy);
    if denominator == 0.0 {
        return None;
    }
    let s = source_difference_of_products(vx, dy, vy, dx) / denominator;
    let t = source_difference_of_products(ux, dy, uy, dx) / denominator;
    if s < 0.0 || s > 1.0 || t < 0.0 || t > 1.0 {
        return None;
    }
    Some(Point {
        x: u0.x + (s * ux).round(),
        y: u0.y + (s * uy).round(),
    })
}

pub(crate) fn segment_intersects_box(
    first: Option<Point>,
    second: Option<Point>,
    bounds: Option<Bounds>,
) -> bool {
    let (Some(first), Some(second), Some([[mut left, mut right], [mut top, mut bottom]])) =
        (first, second, bounds)
    else {
        return false;
    };
    if left > right {
        std::mem::swap(&mut left, &mut right);
    }
    if top > bottom {
        std::mem::swap(&mut top, &mut bottom);
    }
    if [left, right, top, bottom].into_iter().any(f64::is_nan) {
        return false;
    }
    segment_intersects_normalized_box(first, second, left, right, top, bottom)
}

/// Tests whether `[first, second]` intersects a box whose bounds are already
/// normalized (`left <= right`, `top <= bottom`) and non-NaN.
#[inline]
pub(crate) fn segment_intersects_normalized_box(
    first: Point,
    second: Point,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
) -> bool {
    if (first.x < left && second.x < left)
        || (first.x > right && second.x > right)
        || (first.y < top && second.y < top)
        || (first.y > bottom && second.y > bottom)
    {
        return false;
    }
    let contains = |p: Point| left <= p.x && p.x <= right && top <= p.y && p.y <= bottom;
    if contains(first) || contains(second) {
        return true;
    }

    if first.y == second.y && first.y.is_finite() {
        // Horizontal finite segment: the rejection above guarantees `top <= first.y <= bottom`,
        // so the Y slab is a no-op and only the X slab can clip the segment.
        let delta = second.x - first.x;
        if delta == 0.0 {
            return left <= first.x && first.x <= right;
        }
        let mut one = (left - first.x) / delta;
        let mut two = (right - first.x) / delta;
        if one > two {
            std::mem::swap(&mut one, &mut two);
        }
        return go_max(0.0, one) < go_min(1.0, two);
    }
    if first.x == second.x && first.x.is_finite() {
        // Vertical finite segment: symmetric to the horizontal case.
        let delta = second.y - first.y;
        if delta == 0.0 {
            return top <= first.y && first.y <= bottom;
        }
        let mut one = (top - first.y) / delta;
        let mut two = (bottom - first.y) / delta;
        if one > two {
            std::mem::swap(&mut one, &mut two);
        }
        return go_max(0.0, one) < go_min(1.0, two);
    }

    let mut enter = 0.0;
    let mut exit = 1.0;
    for (start, end, min, max) in [
        (first.x, second.x, left, right),
        (first.y, second.y, top, bottom),
    ] {
        let delta = end - start;
        if delta == 0.0 {
            if !(min <= start && start <= max) {
                return false;
            }
            continue;
        }
        let mut one = (min - start) / delta;
        let mut two = (max - start) / delta;
        if one > two {
            std::mem::swap(&mut one, &mut two);
        }
        enter = go_max(enter, one);
        exit = go_min(exit, two);
        if !matches!(
            enter.partial_cmp(&exit),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        ) {
            return false;
        }
    }
    enter < exit
}

#[cfg(test)]
mod tests;

// Go math.Hypot uses a scaled norm and fuses the sum on arm64.
pub(crate) fn source_hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return GO_MATH_NAN;
    }
    let (major, minor) = if x < y { (y, x) } else { (x, y) };
    if major == 0.0 {
        return 0.0;
    }
    let ratio = minor / major;
    let squared = if cfg!(target_arch = "aarch64") {
        ratio.mul_add(ratio, 1.0)
    } else {
        1.0 + ratio * ratio
    };
    major * squared.sqrt()
}
