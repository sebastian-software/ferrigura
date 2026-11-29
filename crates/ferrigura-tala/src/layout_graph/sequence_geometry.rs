// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/sequence.go.

use serde::{Deserialize, Serialize};

use crate::Point;
use crate::geometry::go_max;
use crate::node_shape::step_wedge_width;

/// Measured step geometry at the sequence grouping boundary.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepBody {
    pub top_left: Option<Point>,
    pub width: f64,
    pub height: f64,
    pub desired_width: Option<f64>,
}

/// The vessel's dimensions and any initial position supplied by its members.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceGeometry {
    pub top_left: Option<Point>,
    pub width: f64,
    pub height: f64,
}

/// Returns the advance between the first point of two neighboring steps.
pub fn sequence_advance(width: f64) -> f64 {
    if width <= 0.0 {
        0.0
    } else {
        width - step_wedge_width(width)
    }
}

impl SequenceGeometry {
    /// Resizes the vessel and repacks its steps at its current origin.
    pub fn sync(&mut self, steps: &mut [StepBody]) {
        let mut offset = 0.0;
        self.width = 0.0;
        self.height = 0.0;
        for step in &*steps {
            self.width = go_max(self.width, offset + go_max(0.0, step.width));
            offset += sequence_advance(step.width);
            self.height = go_max(self.height, go_max(0.0, step.height));
        }
        if let Some(mut position) = self.top_left {
            for step in steps {
                step.top_left = Some(position);
                position.x += sequence_advance(step.width);
            }
        }
    }
}
