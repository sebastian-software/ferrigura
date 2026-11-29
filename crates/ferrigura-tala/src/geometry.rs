// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/geo/box.go, lib/geo/orientation.go, and
// internal/layoutgraph/node.go.

use serde::{Deserialize, Serialize};

use crate::NodeGeometry;

/// An axis-aligned box in diagram coordinates.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Box {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Box {
    pub(crate) const fn right(self) -> f64 {
        self.x + self.width
    }

    pub(crate) const fn bottom(self) -> f64 {
        self.y + self.height
    }

    pub(crate) fn valid(self) -> bool {
        [
            self.x,
            self.y,
            self.width,
            self.height,
            self.right(),
            self.bottom(),
        ]
        .into_iter()
        .all(f64::is_finite)
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

/// Relative position of two axis-aligned boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    TopLeft,
    Top,
    TopRight,
    Left,
    Overlap,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Orientation {
    /// Finds the orientation of the first rectangle relative to the second.
    #[must_use]
    pub fn between(source: &NodeGeometry, target: &NodeGeometry) -> Self {
        let bounds = |node: &NodeGeometry| Box {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        };
        Self::between_boxes(bounds(source), bounds(target))
    }

    pub(crate) fn between_boxes(source: Box, target: Box) -> Self {
        let left = source.right() < target.x;
        let right = target.right() < source.x;
        let top = source.bottom() < target.y;
        let bottom = target.bottom() < source.y;
        match (top, bottom, left, right) {
            (true, _, true, _) => Self::TopLeft,
            (true, _, _, true) => Self::TopRight,
            (true, _, _, _) => Self::Top,
            (_, true, true, _) => Self::BottomLeft,
            (_, true, _, true) => Self::BottomRight,
            (_, true, _, _) => Self::Bottom,
            (_, _, _, true) => Self::Right,
            (_, _, true, _) => Self::Left,
            _ => Self::Overlap,
        }
    }

    pub(crate) const fn is_diagonal(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }
}

// Go's ARM64 compiler fuses these expressions.
pub(crate) fn source_mul_add(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

// Rust's min/max ignore a single NaN. Go propagates it unless the selected
// infinity dominates the comparison. Its zero ties preserve the ordered signs.
pub(crate) const GO_MATH_NAN: f64 = f64::from_bits(0x7ff8_0000_0000_0001);

fn go_extremum_nan(first: f64, second: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        // Go's FMIN/FMAX receives the second argument as its first operand.
        // Signaling NaNs take precedence and are quieted, retaining their bits.
        const QUIET: u64 = 1 << 51;
        let operands = [second, first];
        let value = operands
            .into_iter()
            .find(|value| value.is_nan() && value.to_bits() & QUIET == 0)
            .unwrap_or_else(|| if second.is_nan() { second } else { first });
        f64::from_bits(value.to_bits() | QUIET)
    } else {
        GO_MATH_NAN
    }
}

pub(crate) fn go_min(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY || b == f64::NEG_INFINITY {
        f64::NEG_INFINITY
    } else if a.is_nan() || b.is_nan() {
        go_extremum_nan(a, b)
    } else if a == 0.0 && b == 0.0 {
        f64::from_bits(a.to_bits() | b.to_bits())
    } else {
        a.min(b)
    }
}

pub(crate) fn go_max(a: f64, b: f64) -> f64 {
    if a == f64::INFINITY || b == f64::INFINITY {
        f64::INFINITY
    } else if a.is_nan() || b.is_nan() {
        go_extremum_nan(a, b)
    } else if a == 0.0 && b == 0.0 {
        f64::from_bits(a.to_bits() & b.to_bits())
    } else {
        a.max(b)
    }
}

/// Cardinal side used by a source herd assignment.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HerdSide {
    Top,
    Right,
    Bottom,
    Left,
}

/// A scalar boundary on one side of a herd's placement box.
#[derive(Clone, Copy)]
pub(crate) struct HerdFence {
    pub(crate) side: HerdSide,
    pub(crate) coordinate: f64,
}

impl HerdSide {
    pub(crate) const ORDERED: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }

    pub(crate) fn can_use_both(self, [width, height]: [f64; 2]) -> bool {
        match self {
            Self::Top | Self::Bottom => width >= 2.0 * height,
            Self::Left | Self::Right => height >= 2.0 * width,
        }
    }
}

pub(crate) fn placement_precision_compare(a: f64, b: f64) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if (a - b).abs() < 0.0001 {
        Ordering::Equal
    } else if a < b {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}
