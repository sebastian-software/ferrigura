// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/quality/score.go.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

/// Penalty and exact area tie-breaker for a completed layout.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct LayoutScore {
    pub penalty: f64,
    pub area: f64,
}

impl LayoutScore {
    pub fn compare(self, other: Self) -> Ordering {
        compare_number(self.penalty, other.penalty, false)
            .then_with(|| compare_number(self.area, other.area, true))
    }
}

fn compare_number(left: f64, right: f64, nonnegative: bool) -> Ordering {
    let valid = |value: f64| value.is_finite() && (!nonnegative || value >= 0.0);
    match (valid(left), valid(right)) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => Ordering::Equal,
        (true, true) => {
            if left < right {
                Ordering::Less
            } else if left > right {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        }
    }
}
