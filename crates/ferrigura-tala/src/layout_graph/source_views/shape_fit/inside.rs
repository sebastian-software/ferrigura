// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/shape and internal/layoutgraph/node.go.

use super::{
    ARC_DEPTH, CLOUD_TALL_BOUNDARY, CLOUD_WIDE_BOUNDARY, PERSON_SHOULDER, SQRT_2,
    go_math::source_oval_direction, go_min, shape_mul_add,
};
use crate::{Point, geometry::Box, ovg_seed::D2ShapeKind};

impl D2ShapeKind {
    /// Rounded content box used when positioning node captions and icons.
    pub(crate) fn label_inner_box(self, body: Box) -> Box {
        let inner = self.unrounded_label_inner_box(body);
        Box {
            x: inner.x.round(),
            y: inner.y.round(),
            width: inner.width.round(),
            height: inner.height.round(),
        }
    }

    /// Shape geometry used by the renderer after truncating the outer body.
    pub(crate) fn unrounded_label_inner_box(self, body: Box) -> Box {
        let mut inner = body;
        match self {
            Self::Circle | Self::Oval => {
                let origin = Point {
                    x: body.x,
                    y: body.y,
                };
                let offset = if self == Self::Circle {
                    circle_placement(origin, body.width, 0.0, 0.0)
                } else {
                    oval_placement(origin, body.width, body.height, 0.0, 0.0)
                };
                inner.width = shape_mul_add(-2.0, offset.x - body.x, body.width);
                inner.height = shape_mul_add(-2.0, offset.y - body.y, body.height);
                inner.x = offset.x;
                inner.y = offset.y;
            }
            Self::Cloud => {
                let ratio = body.width / body.height;
                let (x, y, width, height) = if ratio > CLOUD_WIDE_BOUNDARY {
                    (0.085, 0.409, 0.819, 0.548)
                } else if ratio < CLOUD_TALL_BOUNDARY {
                    (0.228, 0.179, 0.549, 0.820)
                } else {
                    (0.167, 0.335, 0.663, 0.663)
                };
                inner.x += (body.width * x).ceil();
                inner.y += (body.height * y).ceil();
                inner.width *= width;
                inner.height *= height;
            }
            Self::Diamond => {
                inner.x = shape_mul_add(body.width, 0.25, body.x);
                inner.y = shape_mul_add(body.height, 0.25, body.y);
                inner.width /= 2.0;
                inner.height /= 2.0;
            }
            Self::Hexagon => {
                inner.x += body.width / 6.0;
                inner.y += body.height / 6.0;
                inner.width /= 1.5;
                inner.height /= 1.5;
            }
            Self::Parallelogram | Self::StoredData | Self::Step => {
                let wedge = match self {
                    Self::Parallelogram => 26.0,
                    Self::StoredData => 15.0,
                    _ => 35.0,
                };
                inner.x += wedge;
                inner.width -= 2.0 * wedge;
            }
            Self::Document => inner.height = body.height * 14.0 / 18.925,
            Self::Cylinder => {
                let arc = arc_depth(body.height);
                inner.y = shape_mul_add(2.0, arc, body.y);
                inner.height = shape_mul_add(-3.0, arc, body.height);
            }
            Self::Queue => {
                let arc = arc_depth(body.width);
                inner.x += arc;
                inner.width = shape_mul_add(-3.0, arc, body.width);
            }
            Self::Page if body.height < super::PAGE_SHORT_HEIGHT => {
                inner.width -= super::PAGE_CORNER_WIDTH;
            }
            Self::Package => {
                let top = go_min(55.0, body.height * 0.2);
                inner.y += top;
                inner.height -= top;
            }
            Self::Callout => inner.height -= go_min(super::CALLOUT_TIP_HEIGHT, body.height / 2.0),
            Self::Person => {
                let shoulder = PERSON_SHOULDER * body.width;
                inner.x += shoulder;
                inner.width = shape_mul_add(-2.0, shoulder, body.width);
            }
            Self::C4Person => {
                let radius = body.width * 0.22;
                let top = shape_mul_add(radius, 0.8, radius);
                let x_padding = body.width * 0.05;
                let y_padding = body.height * 0.03;
                inner.x += x_padding;
                inner.y += top + y_padding;
                inner.width = shape_mul_add(-2.0, x_padding, body.width);
                inner.height = shape_mul_add(-2.0, y_padding, body.height - top);
            }
            _ => {}
        }
        inner
    }

    pub(crate) fn inside_placement(
        self,
        origin: Point,
        [width, height]: [f64; 2],
        [content_width, content_height]: [f64; 2],
        [top, right, bottom, left]: [f64; 4],
    ) -> Point {
        let pad_x = left + right;
        let pad_y = top + bottom;
        let position = match self {
            Self::Circle => {
                let mut position = circle_placement(origin, width, pad_x, pad_y);
                let inner = circle_placement(origin, width, 0.0, 0.0);
                let inner_width = width - 2.0 * (inner.x - origin.x);
                let inner_height = height - 2.0 * (inner.y - origin.y);
                let total_width = content_width + pad_x;
                let total_height = content_height + pad_y;
                if inner_width > total_width {
                    position.x += (inner_width - total_width) / 2.0;
                }
                if inner_height > total_height {
                    position.y += (inner_height - total_height) / 2.0;
                }
                position
            }
            Self::Oval => oval_placement(origin, width, height, pad_x, pad_y),
            Self::Cloud => {
                let ratio = (content_width + pad_x) / (content_height + pad_y);
                let (x, y) = if ratio > CLOUD_WIDE_BOUNDARY {
                    (0.085, 0.409)
                } else if ratio < CLOUD_TALL_BOUNDARY {
                    (0.228, 0.179)
                } else {
                    (0.167, 0.335)
                };
                Point {
                    x: origin.x + shape_mul_add(width, x, pad_x / 2.0).ceil(),
                    y: origin.y + shape_mul_add(height, y, pad_y / 2.0).ceil(),
                }
            }
            _ => {
                let mut inner = origin;
                match self {
                    Self::Hexagon => {
                        inner.x += width / 6.0;
                        inner.y += height / 6.0;
                    }
                    Self::Diamond => {
                        inner.x += width / 4.0;
                        inner.y += height / 4.0;
                    }
                    Self::Parallelogram => inner.x += 26.0,
                    Self::StoredData => inner.x += 15.0,
                    Self::Step => inner.x += 35.0,
                    Self::Cylinder => inner.y += 2.0 * arc_depth(height),
                    Self::Queue => inner.x += arc_depth(width),
                    Self::Package => inner.y += go_min(55.0, height * 0.2),
                    Self::Person => inner.x += PERSON_SHOULDER * width,
                    Self::C4Person => {
                        let radius = width * 0.22;
                        let body_top = shape_mul_add(radius, 0.8, radius);
                        inner.x = shape_mul_add(width, 0.05, inner.x);
                        inner.y += body_top + height * 0.03;
                    }
                    _ => {}
                }
                Point {
                    x: inner.x + pad_x / 2.0,
                    y: inner.y + pad_y / 2.0,
                }
            }
        };
        Point {
            x: position.x.round() - ((pad_x / 2.0).round() - left),
            y: position.y.round() - ((pad_y / 2.0).round() - top),
        }
    }
}

pub(super) fn arc_depth(extent: f64) -> f64 {
    if extent < 2.0 * ARC_DEPTH {
        extent / 2.0
    } else {
        ARC_DEPTH
    }
}

pub(super) fn circle_placement(origin: Point, width: f64, pad_x: f64, pad_y: f64) -> Point {
    let radius = width / 2.0;
    let half_length = radius * SQRT_2 / 2.0;
    Point {
        x: origin.x + (radius - half_length + pad_x / 2.0).ceil(),
        y: origin.y + (radius - half_length + pad_y / 2.0).ceil(),
    }
}

pub(super) fn oval_placement(
    origin: Point,
    width: f64,
    height: f64,
    pad_x: f64,
    pad_y: f64,
) -> Point {
    let rx = width / 2.0;
    let ry = height / 2.0;
    let [sin, cos] = source_oval_direction(ry, rx);
    let x = rx * sin;
    let y = ry * cos;
    let radius = rx * ry / shape_mul_add(x, x, y * y).sqrt();
    Point {
        x: origin.x + shape_mul_add(-cos, radius - pad_x / 2.0, rx).ceil(),
        y: origin.y + shape_mul_add(-sin, radius - pad_y / 2.0, ry).ceil(),
    }
}
