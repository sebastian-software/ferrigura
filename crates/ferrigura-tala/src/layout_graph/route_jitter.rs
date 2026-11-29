// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{dejitter,tuning}.go and lib/geo/math.go.

use crate::Point;

const JITTER_THRESHOLD: f64 = 80.0;
const SIGN_FLIP_PADDING: f64 = 5.0;

#[derive(Clone, Copy)]
pub(crate) struct Endpoint {
    pub(crate) edge: usize,
    pub(crate) reverse: bool,
}

impl Endpoint {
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

    pub(crate) fn remove_bends(self, path: &mut Vec<Point>) {
        path.drain(self.bend_range(path.len()));
    }

    pub(crate) fn bend_range(self, path_len: usize) -> std::ops::Range<usize> {
        let first = self.index(path_len, if self.reverse { 2 } else { 1 });
        first..first + 2
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ShiftAxis {
    Horizontal,
    Vertical,
}

impl ShiftAxis {
    fn opposite(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    pub(crate) fn coordinate(self, point: Point) -> f64 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    pub(crate) fn shifted(self, mut point: Point, amount: f64) -> Point {
        match self {
            Self::Horizontal => point.x += amount,
            Self::Vertical => point.y += amount,
        }
        point
    }

    pub(crate) fn is_tangent(self, first: Point, next: Point) -> bool {
        let vertical = first.x == next.x;
        match self {
            Self::Horizontal => vertical,
            Self::Vertical => !vertical,
        }
    }
}

pub(crate) fn jitter(endpoint: Endpoint, path: &[Point]) -> Option<(ShiftAxis, f64)> {
    if path.len() < 4 {
        return None;
    }
    let [port, first, second, ahead] = [0, 1, 2, 3].map(|i| endpoint.point(path, i));
    if distance(first, second) > JITTER_THRESHOLD {
        return None;
    }
    let axis = if first.y == second.y {
        ShiftAxis::Horizontal
    } else {
        ShiftAxis::Vertical
    };
    let across = axis.opposite();
    let (start, end, lane) = (
        across.coordinate(port),
        across.coordinate(ahead),
        across.coordinate(first),
    );
    if (start > lane && end > lane) || (start < lane && end < lane) {
        return None;
    }
    let delta = axis.coordinate(second) - axis.coordinate(first);
    (delta != 0.0).then(|| (axis, delta.round()))
}

fn distance(first: Point, second: Point) -> f64 {
    let dx = first.x - second.x;
    let dy = first.y - second.y;
    if first.x == second.x {
        dy.abs()
    } else if first.y == second.y {
        dx.abs()
    } else if cfg!(target_arch = "aarch64") {
        dy.mul_add(dy, dx * dx).sqrt()
    } else {
        (dx * dx + dy * dy).sqrt()
    }
}

pub(crate) fn padded_shift(amount: f64) -> f64 {
    if amount < 0.0 {
        amount - SIGN_FLIP_PADDING
    } else {
        amount + SIGN_FLIP_PADDING
    }
}

pub(crate) fn flips(before: f64, pivot: f64, delta: f64) -> bool {
    (before < pivot && before + delta > pivot) || (before > pivot && before + delta < pivot)
}
