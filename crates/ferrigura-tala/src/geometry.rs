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
