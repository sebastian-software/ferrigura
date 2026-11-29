// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/shape (GetDimensionsToFit and LimitAR).

mod go_math;
pub(super) use go_math::atan2 as source_atan2;
mod inner;
mod inside;

use std::f64::consts::SQRT_2;

use crate::layout_graph::geometry::{go_max, go_min};
use crate::node_shape::D2ShapeKind;

const ARC_DEPTH: f64 = 24.0;
const CALLOUT_TIP_HEIGHT: f64 = 45.0;
const PAGE_CORNER_WIDTH: f64 = 20.8164;
const PAGE_CORNER_HEIGHT: f64 = 20.348;
// Source Go constant expressions are evaluated before conversion to float64.
const PAGE_SHORT_HEIGHT: f64 = 61.044;
const PERSON_SHOULDER: f64 = 202.0 / 683.0;
const PERSON_INNER_WIDTH: f64 = 279.0 / 683.0;
const CLOUD_WIDE_BOUNDARY: f64 = 1367.0 / 1096.0;
const CLOUD_TALL_BOUNDARY: f64 = 1369.0 / 1640.0;

impl D2ShapeKind {
    pub(crate) fn dimensions_to_fit(
        self,
        [width, height]: [f64; 2],
        [padding_x, padding_y]: [f64; 2],
    ) -> [f64; 2] {
        let (padded_width, padded_height) = (width + padding_x, height + padding_y);
        let [outer_width, outer_height] = match self {
            Self::Square | Self::Class | Self::Table | Self::Text | Self::Code | Self::Image => {
                [padded_width, padded_height]
            }
            Self::RealSquare => [go_max(padded_width, padded_height); 2],
            Self::Circle => [SQRT_2 * go_max(padded_width, padded_height); 2],
            Self::Diamond => [2.0 * padded_width, 2.0 * padded_height],
            Self::Hexagon => [1.5 * padded_width, 1.5 * padded_height],
            Self::Parallelogram => [padded_width + 2.0 * 26.0, padded_height],
            Self::StoredData => [padded_width + 2.0 * 15.0, padded_height],
            Self::Step => [padded_width + 2.0 * 35.0, padded_height],
            Self::Cylinder => [padded_width, padded_height + 3.0 * ARC_DEPTH],
            Self::Queue => [3.0 * ARC_DEPTH + width + padding_x, padded_height],
            Self::Document => [padded_width, padded_height * 18.925 / 14.0],
            Self::Cloud => cloud(padded_width, padded_height),
            Self::Page => page(padded_width, padded_height),
            Self::Package => {
                let top = padded_height * 0.2 / 0.8;
                [padded_width, padded_height + go_min(top, 55.0)]
            }
            Self::Callout => {
                let height = if padded_height < CALLOUT_TIP_HEIGHT {
                    padded_height * 2.0
                } else {
                    padded_height + CALLOUT_TIP_HEIGHT
                };
                [padded_width, height]
            }
            Self::Oval => {
                let [sin, cos] = go_math::source_oval_direction(height, width);
                let width = shape_mul_add(padding_x, cos, width);
                let height = shape_mul_add(padding_y, sin, height);
                return limit_aspect_ratio(
                    [(SQRT_2 * width).ceil(), (SQRT_2 * height).ceil()],
                    3.0,
                );
            }
            Self::Person => {
                let shoulder = padded_width * PERSON_SHOULDER / PERSON_INNER_WIDTH;
                limit_aspect_ratio([padded_width + 2.0 * shoulder, padded_height], 1.5)
            }
            Self::C4Person => c4_person(padded_width, padded_height),
        };
        [outer_width.ceil(), outer_height.ceil()]
    }
}

fn cloud(width: f64, height: f64) -> [f64; 2] {
    let ratio = width / height;
    let [inner_width, inner_height] = if ratio > CLOUD_WIDE_BOUNDARY {
        [0.819, 0.548]
    } else if ratio < CLOUD_TALL_BOUNDARY {
        [0.549, 0.820]
    } else {
        [0.663, 0.663]
    };
    [width / inner_width, height / inner_height]
}

fn page(mut width: f64, height: f64) -> [f64; 2] {
    if height < PAGE_SHORT_HEIGHT {
        width += PAGE_CORNER_WIDTH;
    }
    [
        go_max(width, 2.0 * PAGE_CORNER_WIDTH),
        go_max(height, PAGE_CORNER_HEIGHT),
    ]
}

fn c4_person(width: f64, height: f64) -> [f64; 2] {
    let width = width / 0.9;
    let radius = width * 0.22;
    let body_top = shape_mul_add(radius, 0.8, radius);
    let mut height = shape_mul_add(width, 0.06, height + body_top);
    let minimum_height = width * 0.95;
    if height < minimum_height {
        height = minimum_height;
    }
    limit_aspect_ratio([width, height], 1.5)
}

fn limit_aspect_ratio([mut width, mut height]: [f64; 2], limit: f64) -> [f64; 2] {
    if width > limit * height {
        height = (width / limit).round();
    } else if height > limit * width {
        width = (height / limit).round();
    }
    [width, height]
}

fn shape_mul_add(a: f64, b: f64, c: f64) -> f64 {
    // The pinned Go ARM64 compiler fuses these expressions before shape rounding.
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}
