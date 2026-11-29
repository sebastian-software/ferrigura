// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/label/label.go and lib/shape.

use serde::{Deserialize, Serialize};

use crate::geometry::Box;
use crate::node_shape::{PortShape, cylinder_arc_depth};

pub(crate) mod route;
pub(crate) mod shared_segments;

pub(crate) const PADDING: f64 = 5.0;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CaptionAlignment {
    Near,
    Middle,
    Far,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CaptionPosition {
    Inside(CaptionAlignment, CaptionAlignment),
    Top(CaptionAlignment),
    Bottom(CaptionAlignment),
    Left(CaptionAlignment),
    Right(CaptionAlignment),
}

use CaptionAlignment::{Far, Middle, Near};
use CaptionPosition::{Bottom, Inside, Left, Right, Top};

impl CaptionPosition {
    pub(crate) const fn transposed(self) -> Self {
        match self {
            Inside(horizontal, vertical) => Inside(vertical, horizontal),
            Top(horizontal) => Left(horizontal),
            Bottom(horizontal) => Right(horizontal),
            Left(vertical) => Top(vertical),
            Right(vertical) => Bottom(vertical),
        }
    }

    pub(crate) const fn container_padding_side(self) -> Option<usize> {
        match self {
            Inside(_, Near) => Some(1),
            Inside(_, Far) => Some(3),
            Inside(Near, Middle) => Some(0),
            Inside(Far, Middle) => Some(2),
            _ => None,
        }
    }

    pub(crate) const fn is_inside_center(self) -> bool {
        matches!(self, Inside(Middle, Middle))
    }

    pub(crate) const fn outside(self) -> bool {
        !matches!(self, Self::Inside(..))
    }

    pub(crate) fn bounds(self, node: Box, shape: PortShape, width: f64, height: f64) -> Box {
        let [x, y] = match self {
            Self::Inside(x, y) => {
                let inner = inner_box(node, shape);
                [
                    x.coordinate(inner.x, inner.width, width),
                    y.coordinate(inner.y, inner.height, height),
                ]
            }
            Self::Top(Near) => [node.x - PADDING, node.y - (PADDING + height)],
            Self::Top(x) => [
                x.coordinate(node.x, node.width, width),
                node.y - (PADDING + height),
            ],
            Self::Bottom(x) => [
                x.coordinate(node.x, node.width, width),
                node.y + (node.height + PADDING),
            ],
            Self::Left(y) => [
                node.x - (PADDING + width),
                y.coordinate(node.y, node.height, height),
            ],
            Self::Right(y) => [
                node.x + (node.width + PADDING),
                y.coordinate(node.y, node.height, height),
            ],
        };
        Box {
            x,
            y,
            width,
            height,
        }
    }
}

impl CaptionAlignment {
    fn coordinate(self, start: f64, span: f64, size: f64) -> f64 {
        match self {
            Self::Near => start + PADDING,
            Self::Middle => (start + span / 2.0) - size / 2.0,
            Self::Far => start + (span - size - PADDING),
        }
    }
}

pub(crate) fn inner_box(body: Box, shape: PortShape) -> Box {
    let [x, y, width, height] = match shape {
        PortShape::Square | PortShape::Table(_) => [body.x, body.y, body.width, body.height],
        PortShape::Diamond => [
            body.x + body.width / 4.0,
            body.y + body.height / 4.0,
            body.width / 2.0,
            body.height / 2.0,
        ],
        PortShape::Hexagon => [
            body.x + body.width / 6.0,
            body.y + body.height / 6.0,
            body.width / 1.5,
            body.height / 1.5,
        ],
        PortShape::Circle => {
            let r = body.width / 2.0;
            let inset = (r - r * std::f64::consts::SQRT_2 / 2.0).ceil();
            ellipse_content(body, inset, inset)
        }
        PortShape::Oval => {
            let rx = body.width / 2.0;
            let ry = body.height / 2.0;
            let theta = f64::from(ry.atan2(rx) as f32);
            let (sin, cos) = theta.sin_cos();
            let r = rx * ry / ((rx * sin).powi(2) + (ry * cos).powi(2)).sqrt();
            ellipse_content(body, (rx - cos * r).ceil(), (ry - sin * r).ceil())
        }
        PortShape::Cylinder => {
            let arc = cylinder_arc_depth(body.height);
            [
                body.x,
                body.y + 2.0 * arc,
                body.width,
                body.height - 3.0 * arc,
            ]
        }
        PortShape::Step => [body.x + 35.0, body.y, body.width - 70.0, body.height],
    };
    Box {
        x: x.round(),
        y: y.round(),
        width: width.round(),
        height: height.round(),
    }
}

fn ellipse_content(body: Box, dx: f64, dy: f64) -> [f64; 4] {
    let x = body.x + dx;
    let y = body.y + dy;
    [
        x,
        y,
        body.width - 2.0 * (x - body.x),
        body.height - 2.0 * (y - body.y),
    ]
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Anchor {
    InsideMiddleLeft,
    InsideMiddleCenter,
    InsideMiddleRight,
    OutsideTopLeft,
    OutsideTopCenter,
    OutsideTopRight,
    OutsideBottomLeft,
    OutsideBottomCenter,
    OutsideBottomRight,
    UnlockedTop,
    UnlockedMiddle,
    UnlockedBottom,
}

impl Anchor {
    pub(crate) fn mirrored(self) -> Self {
        match self {
            Self::InsideMiddleLeft => Self::InsideMiddleRight,
            Self::InsideMiddleRight => Self::InsideMiddleLeft,
            Self::OutsideTopLeft => Self::OutsideBottomRight,
            Self::OutsideTopCenter => Self::OutsideBottomCenter,
            Self::OutsideTopRight => Self::OutsideBottomLeft,
            Self::OutsideBottomLeft => Self::OutsideTopRight,
            Self::OutsideBottomCenter => Self::OutsideTopCenter,
            Self::OutsideBottomRight => Self::OutsideTopLeft,
            Self::UnlockedTop => Self::UnlockedBottom,
            Self::UnlockedBottom => Self::UnlockedTop,
            Self::InsideMiddleCenter | Self::UnlockedMiddle => self,
        }
    }

    pub(crate) fn fraction_and_normal(self, percentage: f64) -> (f64, f64) {
        match self {
            Self::InsideMiddleLeft => (0.25, 0.0),
            Self::InsideMiddleCenter => (0.5, 0.0),
            Self::InsideMiddleRight => (0.75, 0.0),
            Self::OutsideTopLeft => (0.25, -1.0),
            Self::OutsideTopCenter => (0.5, -1.0),
            Self::OutsideTopRight => (0.75, -1.0),
            Self::OutsideBottomLeft => (0.25, 1.0),
            Self::OutsideBottomCenter => (0.5, 1.0),
            Self::OutsideBottomRight => (0.75, 1.0),
            Self::UnlockedTop => (percentage, -1.0),
            Self::UnlockedMiddle => (percentage, 0.0),
            Self::UnlockedBottom => (percentage, 1.0),
        }
    }
}

pub(crate) fn round_label_coordinate(value: f64) -> f64 {
    let rounded = (f64::from((value * 10_000.0) as f32) / 10_000.0).round();
    if rounded == 0.0 { 0.0 } else { rounded }
}
