// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{node,edge_abduction}.go.

use serde::Deserialize;

use crate::Point;

/// A descendant body measured relative to its enclosing placement frame.
#[derive(Clone, Copy, Deserialize)]
pub struct RelativeBody {
    pub id: i64,
    pub position: Point,
    pub width: f64,
    pub height: f64,
}

impl RelativeBody {
    // The full pipeline bounds the graph extent after placement. A fitted
    // descendant can already exceed the measurement limit when layout repeats.
    pub(crate) fn has_valid_geometry(self) -> bool {
        self.position.x.is_finite()
            && self.position.y.is_finite()
            && self.width.is_finite()
            && self.width >= 0.0
            && self.height.is_finite()
            && self.height >= 0.0
    }
}

/// Authored endpoints temporarily rebound to frame indices for local placement.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameAbduction {
    pub from: usize,
    pub to: usize,
    pub original_from: Option<RelativeBody>,
    pub original_to: Option<RelativeBody>,
}

#[derive(Deserialize)]
pub struct FrameDescendant {
    pub owner: usize,
    pub parent: i64,
    pub body: RelativeBody,
    pub neighbors: Vec<i64>,
}
