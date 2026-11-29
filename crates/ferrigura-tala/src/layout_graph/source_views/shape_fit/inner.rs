// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/shape and internal/layoutgraph/node.go (InnerBox).

use super::{
    CALLOUT_TIP_HEIGHT, CLOUD_TALL_BOUNDARY, CLOUD_WIDE_BOUNDARY, PAGE_CORNER_WIDTH,
    PAGE_SHORT_HEIGHT, PERSON_SHOULDER, go_min,
    inside::{arc_depth, circle_placement, oval_placement},
    shape_mul_add,
};
use crate::{Point, ovg_seed::D2ShapeKind, quality::Box};

impl D2ShapeKind {
    pub(crate) fn rounded_inner_box(self, outer: Box) -> Box {
        let Box {
            x,
            y,
            width,
            height,
        } = outer;
        let origin = Point { x, y };
        let [x, y, w, h] = match self {
            Self::Square
            | Self::RealSquare
            | Self::Table
            | Self::Class
            | Self::Code
            | Self::Text
            | Self::Image => [x, y, width, height],
            Self::Circle | Self::Oval => {
                let point = if self == Self::Circle {
                    circle_placement(origin, width, 0.0, 0.0)
                } else {
                    oval_placement(origin, width, height, 0.0, 0.0)
                };
                [
                    point.x,
                    point.y,
                    width - 2.0 * (point.x - x),
                    height - 2.0 * (point.y - y),
                ]
            }
            Self::Diamond => [x + width / 4.0, y + height / 4.0, width / 2.0, height / 2.0],
            Self::Hexagon => [x + width / 6.0, y + height / 6.0, width / 1.5, height / 1.5],
            Self::Cylinder => {
                let arc = arc_depth(height);
                [x, y + 2.0 * arc, width, height - 3.0 * arc]
            }
            Self::Queue => {
                let arc = arc_depth(width);
                [x + arc, y, width - 3.0 * arc, height]
            }
            Self::Parallelogram => [x + 26.0, y, width - 52.0, height],
            Self::StoredData => [x + 15.0, y, width - 30.0, height],
            Self::Step => [x + 35.0, y, width - 70.0, height],
            Self::Page => {
                let reduction = if height < PAGE_SHORT_HEIGHT {
                    PAGE_CORNER_WIDTH
                } else {
                    0.0
                };
                [x, y, width - reduction, height]
            }
            Self::Package => {
                let top = go_min(55.0, height * 0.2);
                [x, y + top, width, height - top]
            }
            Self::Document => [x, y, width, height * 14.0 / 18.925],
            Self::Callout => [
                x,
                y,
                width,
                height - go_min(CALLOUT_TIP_HEIGHT, height / 2.0),
            ],
            Self::Person => {
                let shoulder = PERSON_SHOULDER * width;
                [x + shoulder, y, width - shoulder * 2.0, height]
            }
            Self::C4Person => {
                let radius = width * 0.22;
                let top = shape_mul_add(radius, 0.8, radius);
                let [pad_x, pad_y] = [width * 0.05, height * 0.03];
                [
                    x + pad_x,
                    y + (top + pad_y),
                    width - pad_x * 2.0,
                    height - top - pad_y * 2.0,
                ]
            }
            Self::Cloud => {
                let ratio = width / height;
                let [left, top, w, h] = if ratio > CLOUD_WIDE_BOUNDARY {
                    [0.085, 0.409, 0.819, 0.548]
                } else if ratio < CLOUD_TALL_BOUNDARY {
                    [0.228, 0.179, 0.549, 0.820]
                } else {
                    [0.167, 0.335, 0.663, 0.663]
                };
                [
                    x + (width * left).ceil(),
                    y + (height * top).ceil(),
                    width * w,
                    height * h,
                ]
            }
        };
        Box {
            x: x.round(),
            y: y.round(),
            width: w.round(),
            height: h.round(),
        }
    }
}
