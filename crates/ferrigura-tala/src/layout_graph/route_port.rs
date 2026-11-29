// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/swap_ports.go.

use std::cmp::Ordering;

use crate::Point;

#[derive(Clone, Copy)]
pub(crate) enum PortSide {
    Top,
    Bottom,
    Left,
    Right,
}

impl PortSide {
    pub(crate) const ALL: [Self; 4] = [Self::Top, Self::Bottom, Self::Left, Self::Right];

    pub(crate) fn from_segment(port: Point, next: Point) -> Self {
        if port.x < next.x {
            Self::Right
        } else if port.x > next.x {
            Self::Left
        } else if port.y < next.y {
            Self::Bottom
        } else {
            Self::Top
        }
    }

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Top => 0,
            Self::Bottom => 1,
            Self::Left => 2,
            Self::Right => 3,
        }
    }

    pub(crate) fn vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    pub(crate) fn parallel(self, point: Point) -> f64 {
        if self.vertical() { point.x } else { point.y }
    }

    pub(crate) fn with_parallel(self, point: Point, value: f64) -> Point {
        if self.vertical() {
            Point { x: value, ..point }
        } else {
            Point { y: value, ..point }
        }
    }

    pub(crate) fn intersects(self, [p1, p2, p3]: [Point; 3], [q1, q2, q3]: [Point; 3]) -> bool {
        match self {
            Self::Top => p2.y < q2.y && q3.x < p1.x || q2.y < p2.y && p3.x > q1.x,
            Self::Bottom => p2.y > q2.y && q3.x < p1.x || q2.y > p2.y && p3.x > q1.x,
            Self::Left => p2.x < q2.x && q3.y < p1.y || q2.x < p2.x && p3.y > q1.y,
            Self::Right => p2.x > q2.x && q3.y < p1.y || q2.x > p2.x && p3.y > q1.y,
        }
    }
}

pub(crate) fn is_l_shaped(points: &[Point]) -> bool {
    if let &[start, bend, end] = points {
        (start.x == bend.x) == (bend.y == end.y)
    } else {
        false
    }
}

pub(crate) fn is_s_shaped(points: &[Point]) -> bool {
    points.len() == 4 && !is_u_shaped(points)
}

pub(crate) fn is_u_shaped(points: &[Point]) -> bool {
    let &[start, first, second, end] = points else {
        return false;
    };
    let sign = |value: f64| value.partial_cmp(&0.0).unwrap_or(Ordering::Equal);
    if start.x == first.x {
        first.y == second.y && sign(start.y - first.y) == sign(end.y - second.y)
    } else {
        first.x == second.x && sign(start.x - first.x) == sign(end.x - second.x)
    }
}

pub(crate) fn s_to_l_bend([start, first, _, end]: [Point; 4]) -> Point {
    if start.x == first.x {
        Point {
            x: first.x,
            y: end.y,
        }
    } else {
        Point {
            x: end.x,
            y: first.y,
        }
    }
}
