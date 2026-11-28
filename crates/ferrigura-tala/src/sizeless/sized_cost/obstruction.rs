// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/obstruction_bounds.go.

use super::Bounds;
use crate::Point;

/// Conservative bounds around the straight, bent, and midpoint routes used
/// by placement scoring. Touching boxes still require the segment predicate.
#[derive(Clone, Copy, Default)]
pub(in crate::sizeless) struct ObstructionBounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    usable: bool,
}

impl ObstructionBounds {
    pub(in crate::sizeless) fn new(body: Option<Bounds>) -> Self {
        let Some(body) = body else {
            return Self::default();
        };
        const LIMIT: f64 = f64::MAX / 8.0;
        Self {
            left: builtin_min(body.left, body.right),
            top: builtin_min(body.top, body.bottom),
            right: builtin_max(body.left, body.right),
            bottom: builtin_max(body.top, body.bottom),
            usable: [body.left, body.top, body.right, body.bottom]
                .into_iter()
                .all(|value| (-LIMIT..=LIMIT).contains(&value)),
        }
    }

    pub(in crate::sizeless) fn including(self, other: Self) -> Self {
        Self {
            left: builtin_min(self.left, other.left),
            top: builtin_min(self.top, other.top),
            right: builtin_max(self.right, other.right),
            bottom: builtin_max(self.bottom, other.bottom),
            usable: self.usable && other.usable,
        }
    }

    pub(super) fn excludes(self, body: Option<Bounds>) -> bool {
        let Some(body) = body.filter(|_| self.usable) else {
            return false;
        };
        let Bounds {
            left,
            top,
            right,
            bottom,
        } = body;
        if ![left, top, right, bottom].into_iter().all(f64::is_finite) {
            return false;
        }
        (left < self.left && right < self.left)
            || (left > self.right && right > self.right)
            || (top < self.top && bottom < self.top)
            || (top > self.bottom && bottom > self.bottom)
    }

    /// Evaluates the raw geometry read from a placement snapshot.
    pub(in crate::sizeless) fn excludes_geometry(
        self,
        origin: Option<Point>,
        width: f64,
        height: f64,
    ) -> bool {
        self.excludes(origin.map(|origin| Bounds::rectangle(origin, width, height)))
    }
}

// The source's built-in min/max propagate NaN, unlike Rust's f64 methods.
fn builtin_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

fn builtin_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

#[cfg(test)]
mod tests;
