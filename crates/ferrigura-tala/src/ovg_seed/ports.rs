// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/nodeshape/{policy,snappoints}.go, internal/layoutgraph/node.go,
// lib/shape/shape_step.go and lib/geo/bezier.go.

use crate::layout_graph::Shape;
use crate::{NodeGeometry, Point};

use super::SIDE_FRACTIONS;

/// The routing port policy of a supported positioned node type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortShape {
    Square,
    Diamond,
    Circle,
    Oval,
    Cylinder,
    Hexagon,
    Step,
}

impl From<Shape> for PortShape {
    fn from(shape: Shape) -> Self {
        match shape {
            Shape::Square => Self::Square,
            Shape::Diamond => Self::Diamond,
            Shape::Circle => Self::Circle,
            Shape::Oval => Self::Oval,
            Shape::Cylinder => Self::Cylinder,
            Shape::Hexagon => Self::Hexagon,
        }
    }
}

impl PortShape {
    pub(super) fn side_counts(self) -> [usize; 4] {
        match self {
            Self::Diamond => [1; 4],
            Self::Step => [3, 3, 3, 1],
            _ => [3; 4],
        }
    }

    pub(super) fn center_slots(self) -> [usize; 4] {
        match self {
            Self::Diamond => [0, 1, 2, 3],
            Self::Step => [1, 4, 7, 9],
            _ => [1, 4, 7, 10],
        }
    }

    pub(super) fn port_count(self) -> usize {
        self.side_counts().into_iter().sum()
    }
}

/// The side a snap port belongs to even when its rounded location is shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortSide {
    Top,
    Left,
    Bottom,
    Right,
}

impl PortSide {
    pub(super) fn flag(self) -> u8 {
        match self {
            Self::Top => 1,
            Self::Left => 2,
            Self::Bottom => 4,
            Self::Right => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapePort {
    pub point: Point,
    pub side: PortSide,
    pub center: bool,
    /// Index of the mirrored base port in the same shape's ordered inventory.
    pub mirror: Option<usize>,
}

/// Returns the shape's base ports in D2's top, left, bottom, and right order.
/// Coincident coordinates retain all authored side roles until OVG insertion.
pub fn positioned_shape_ports(
    shape: PortShape,
    node: &NodeGeometry,
) -> impl Iterator<Item = ShapePort> {
    let centers = shape.center_slots();
    relative_ports(shape, node.width, node.height)
        .into_iter()
        .zip([
            PortSide::Top,
            PortSide::Left,
            PortSide::Bottom,
            PortSide::Right,
        ])
        .flat_map(|(group, side)| {
            group
                .points
                .into_iter()
                .take(group.len)
                .map(move |relative| (relative, side))
        })
        .enumerate()
        .map(move |(index, ([x, y], side))| {
            let mirror = centers
                .iter()
                .position(|&center| center == index)
                .map(|side| centers[(side + 2) % 4]);
            ShapePort {
                point: Point {
                    x: node.x + (node.width * x).round(),
                    y: node.y + (node.height * y).round(),
                },
                side,
                center: mirror.is_some(),
                mirror,
            }
        })
}

struct Group {
    points: [[f64; 2]; 3],
    len: usize,
}

impl Group {
    fn all(points: [[f64; 2]; 3]) -> Self {
        Self {
            points: points.map(relative_point),
            len: 3,
        }
    }

    fn single(point: [f64; 2]) -> Self {
        Self {
            points: [relative_point(point); 3],
            len: 1,
        }
    }
}

fn relative_point(position: [f64; 2]) -> [f64; 2] {
    // D2 stores port percentages at three decimal places before multiplying
    // by measured node dimensions and applying the final pixel rounding.
    position.map(|value| (value * 1000.0).trunc() / 1000.0)
}

fn relative_ports(shape: PortShape, width: f64, height: f64) -> [Group; 4] {
    let [first, middle, last] = SIDE_FRACTIONS;
    let top = SIDE_FRACTIONS.map(|fraction| [fraction, 0.0]);
    let bottom = SIDE_FRACTIONS.map(|fraction| [fraction, 1.0]);
    match shape {
        PortShape::Square | PortShape::Circle => [
            top,
            SIDE_FRACTIONS.map(|fraction| [0.0, fraction]),
            bottom,
            SIDE_FRACTIONS.map(|fraction| [1.0, fraction]),
        ]
        .map(Group::all),
        PortShape::Diamond => {
            [[middle, 0.0], [0.0, middle], [middle, 1.0], [1.0, middle]].map(Group::single)
        }
        PortShape::Hexagon => [
            top,
            [[0.125, first], [0.0, middle], [0.125, last]],
            bottom,
            [[0.875, first], [1.0, middle], [0.875, last]],
        ]
        .map(Group::all),
        PortShape::Oval => [
            [[first, 0.066], [middle, 0.0], [last, 0.066]],
            [[0.066, first], [0.0, middle], [0.066, last]],
            [[first, 0.934], [middle, 1.0], [last, 0.934]],
            [[0.934, first], [1.0, middle], [0.934, last]],
        ]
        .map(Group::all),
        PortShape::Cylinder => cylinder(width, height),
        PortShape::Step => {
            let wedge = step_wedge_width(width);
            let inner = (width - wedge) / width;
            [
                Group::all(SIDE_FRACTIONS.map(|fraction| [inner * fraction, 0.0])),
                Group::all([
                    [wedge / width / 2.0, first],
                    [wedge / width, middle],
                    [wedge / width / 2.0, last],
                ]),
                Group::all(SIDE_FRACTIONS.map(|fraction| [inner * fraction, 1.0])),
                Group::single([1.0, middle]),
            ]
        }
    }
}

pub(super) fn step_wedge_width(width: f64) -> f64 {
    if width <= 35.0 { width / 2.0 } else { 35.0 }
}

pub(crate) fn cylinder_arc_depth(height: f64) -> f64 {
    if height < 48.0 { height / 2.0 } else { 24.0 }
}

fn cylinder(width: f64, height: f64) -> [Group; 4] {
    let depth = cylinder_arc_depth(height);
    let left = width * 0.45;
    let right = width - left;
    let center = width / 2.0;
    let upper_left = mid_curve(
        [[0.0, depth], [0.0, 0.0], [left, 0.0], [center, 0.0]],
        width,
        height,
    );
    let upper_right = mid_curve(
        [[center, 0.0], [right, 0.0], [width, 0.0], [width, depth]],
        width,
        height,
    );
    let bottom_right = mid_curve(
        [
            [width, height - depth],
            [width, height],
            [right, height],
            [center, height],
        ],
        width,
        height,
    );
    let bottom_left = mid_curve(
        [
            [center, height],
            [left, height],
            [0.0, height],
            [0.0, height - depth],
        ],
        width,
        height,
    );
    let vertical = SIDE_FRACTIONS
        .map(|fraction| depth / height + ((height - depth * 2.0) / height) * fraction);
    [
        [upper_left, [0.5, 0.0], upper_right],
        vertical.map(|y| [0.0, y]),
        [bottom_left, [0.5, 1.0], bottom_right],
        vertical.map(|y| [1.0, y]),
    ]
    .map(Group::all)
}

fn mid_curve(points: [[f64; 2]; 4], width: f64, height: f64) -> [f64; 2] {
    [0, 1].map(|axis| {
        let [p0, p1, p2, p3] = points.map(|point| point[axis]);
        (p3 * 0.125 + (3.0 * p2 * 0.25) * 0.5 + (3.0 * p1 * 0.5) * 0.25 + p0 * 0.125)
            / [width, height][axis]
    })
}

#[cfg(test)]
mod tests;
