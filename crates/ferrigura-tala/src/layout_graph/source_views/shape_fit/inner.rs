// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/shape and internal/layoutgraph/node.go.

use super::{
    CALLOUT_TIP_HEIGHT, CLOUD_TALL_BOUNDARY, CLOUD_WIDE_BOUNDARY, PAGE_CORNER_WIDTH,
    PAGE_SHORT_HEIGHT, PERSON_SHOULDER, go_min,
    inside::{arc_depth, circle_placement, oval_placement},
    shape_mul_add,
};
use crate::{Point, geometry::Box, ovg_seed::D2ShapeKind};

impl D2ShapeKind {
    pub(crate) fn rounded_inner_box(self, body: Box) -> Box {
        let Box {
            mut x,
            mut y,
            mut width,
            mut height,
        } = body;
        match self {
            Self::Queue => {
                let arc = arc_depth(width);
                x += arc;
                width = shape_mul_add(-3.0, arc, width);
            }
            Self::Cylinder => {
                let arc = arc_depth(height);
                y = shape_mul_add(2.0, arc, y);
                height = shape_mul_add(-3.0, arc, height);
            }
            Self::Person => {
                let shoulder = PERSON_SHOULDER * width;
                x += shoulder;
                width = shape_mul_add(-2.0, shoulder, width);
            }
            Self::Step | Self::StoredData | Self::Parallelogram => {
                let inset = match self {
                    Self::Step => 35.0,
                    Self::StoredData => 15.0,
                    _ => 26.0,
                };
                x += inset;
                width -= 2.0 * inset;
            }
            Self::Cloud => {
                let ratio = width / height;
                let (offset_x, offset_y, scale_x, scale_y) = if ratio > CLOUD_WIDE_BOUNDARY {
                    (0.085, 0.409, 0.819, 0.548)
                } else if ratio < CLOUD_TALL_BOUNDARY {
                    (0.228, 0.179, 0.549, 0.820)
                } else {
                    (0.167, 0.335, 0.663, 0.663)
                };
                x += (offset_x * width).ceil();
                y += (offset_y * height).ceil();
                width *= scale_x;
                height *= scale_y;
            }
            Self::Callout => {
                height -= if height < 2.0 * CALLOUT_TIP_HEIGHT {
                    height / 2.0
                } else {
                    CALLOUT_TIP_HEIGHT
                };
            }
            Self::C4Person => {
                let radius = width * 0.22;
                let body_top = shape_mul_add(radius, 0.8, radius);
                let horizontal = width * 0.05;
                let vertical = height * 0.03;
                x += horizontal;
                y += body_top + vertical;
                width = shape_mul_add(-2.0, horizontal, width);
                height = shape_mul_add(-2.0, vertical, height - body_top);
            }
            Self::Diamond | Self::Hexagon => {
                let divisor = if self == Self::Diamond { 2.0 } else { 1.5 };
                let inset = if self == Self::Diamond { 4.0 } else { 6.0 };
                x += width / inset;
                y += height / inset;
                width /= divisor;
                height /= divisor;
            }
            Self::Page => {
                if height < PAGE_SHORT_HEIGHT {
                    width -= PAGE_CORNER_WIDTH;
                }
            }
            Self::Document => height = height * 14.0 / 18.925,
            Self::Package => {
                let header = go_min(55.0, height * 0.2);
                y += header;
                height -= header;
            }
            Self::Circle | Self::Oval => {
                let origin = Point { x, y };
                let point = if self == Self::Circle {
                    circle_placement(origin, width, 0.0, 0.0)
                } else {
                    oval_placement(origin, width, height, 0.0, 0.0)
                };
                width = shape_mul_add(-2.0, point.x - x, width);
                height = shape_mul_add(-2.0, point.y - y, height);
                x = point.x;
                y = point.y;
            }
            Self::Square
            | Self::RealSquare
            | Self::Table
            | Self::Class
            | Self::Text
            | Self::Code
            | Self::Image => {}
        }
        Box {
            x: x.round(),
            y: y.round(),
            width: width.round(),
            height: height.round(),
        }
    }
}
