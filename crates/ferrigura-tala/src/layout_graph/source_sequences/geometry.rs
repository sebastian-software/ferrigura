// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/sequences.go and
// internal/layoutgraph/sequence.go.

use serde::{Deserialize, Serialize};

use crate::Point;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::node_shape::{STEP_WEDGE_WIDTH, step_wedge_width};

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

pub(super) fn step_width(step: &StepBody) -> f64 {
    if step.desired_width.is_none() && step.width <= STEP_WEDGE_WIDTH {
        2.0 * STEP_WEDGE_WIDTH
    } else {
        step.width
    }
}

/// Equalizes visible step heights and determines the initial vessel geometry.
/// The original positions remain authoritative until the vessel is moved.
pub fn build_sequence_geometry(steps: &mut [StepBody]) -> SequenceGeometry {
    let mut height = 0.0;
    for step in &mut *steps {
        step.width = step_width(step);
        height = go_max(height, step.height);
    }
    for step in &mut *steps {
        step.height = height;
    }

    let mut vessel = SequenceGeometry {
        top_left: None,
        width: 0.0,
        height: 0.0,
    };
    vessel.sync(steps);
    vessel.top_left = steps.iter().try_fold(
        Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        },
        |min, body| {
            body.top_left.map(|point| Point {
                x: go_min(min.x, point.x),
                y: go_min(min.y, point.y),
            })
        },
    );
    vessel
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_advance_uses_clamped_step_wedge() {
        for (width, expected) in [
            (-1.0, 0.0),
            (0.0, 0.0),
            (10.0, 5.0),
            (STEP_WEDGE_WIDTH, STEP_WEDGE_WIDTH / 2.0),
            (100.0, 100.0 - STEP_WEDGE_WIDTH),
        ] {
            assert_eq!(sequence_advance(width), expected);
        }
    }
}
