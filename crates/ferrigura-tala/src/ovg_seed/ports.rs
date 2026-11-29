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

mod kind;
pub use kind::{D2ShapeKind, PositionedD2Shape};
mod source;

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
    /// A SQL table with one horizontal port on each side of every row.
    Table(u16),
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
            Shape::Table => Self::Table(0),
        }
    }
}

impl PortShape {
    /// Returns the number of column rows attached to this policy.
    #[must_use]
    pub fn table_columns(self) -> u16 {
        match self {
            Self::Table(columns) => columns,
            _ => 0,
        }
    }

    /// Replaces a table's row count. Other shapes have no column ports.
    pub fn set_table_columns(&mut self, columns: u16) {
        if matches!(self, Self::Table(_)) {
            *self = Self::Table(columns);
        }
    }

    /// Returns a validated table row's left or right base port index.
    #[must_use]
    pub fn table_port_index(self, side: PortSide, column: u16) -> Option<usize> {
        let Self::Table(columns) = self else {
            return None;
        };
        let count = columns.max(1);
        if column >= count {
            return None;
        }
        let column = usize::from(column);
        match side {
            PortSide::Left => Some(3 + column),
            PortSide::Right => Some(6 + usize::from(count) + column),
            PortSide::Top | PortSide::Bottom => None,
        }
    }

    pub(super) fn side_counts(self) -> [usize; 4] {
        match self {
            Self::Diamond => [1; 4],
            Self::Step => [3, 3, 3, 1],
            Self::Table(columns) => [
                3,
                usize::from(columns.max(1)),
                3,
                usize::from(columns.max(1)),
            ],
            _ => [3; 4],
        }
    }

    pub(super) fn center_slots(self) -> Option<[usize; 4]> {
        Some(match self {
            Self::Diamond => [0, 1, 2, 3],
            Self::Step => [1, 4, 7, 9],
            Self::Table(0) => [1, 3, 5, 7],
            Self::Table(_) => return None,
            _ => [1, 4, 7, 10],
        })
    }

    pub(super) fn port_indices(
        self,
        orientation: super::slingshot::Orientation,
    ) -> impl Iterator<Item = usize> {
        use super::slingshot::Orientation::*;
        let sides: &[usize] = match orientation {
            TopLeft => &[0, 1],
            TopRight => &[0, 3],
            BottomLeft => &[2, 1],
            BottomRight => &[2, 3],
            Top => &[0],
            Left => &[1],
            Bottom => &[2],
            Right => &[3],
            Overlap => &[],
        };
        let counts = self.side_counts();
        sides.iter().flat_map(move |&side| {
            let start = counts[..side].iter().sum::<usize>();
            start..start + counts[side]
        })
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
        .flat_map(|(group, side)| group.values().map(move |relative| (relative, side)))
        .enumerate()
        .map(move |(index, ([x, y], side))| {
            let mirror = centers.and_then(|centers| {
                centers
                    .iter()
                    .position(|&center| center == index)
                    .map(|side| centers[(side + 2) % 4])
            });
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

/// Looks up a SQL row port without traversing the other side or the top and bottom ports.
#[must_use]
pub fn positioned_table_column_port(
    shape: PortShape,
    node: &NodeGeometry,
    side: PortSide,
    column: u16,
) -> Option<Point> {
    shape.table_port_index(side, column)?;
    let x = if side == PortSide::Left { 0.0 } else { 1.0 };
    let y = if shape.table_columns() == 0 {
        0.5
    } else {
        let row_height = 1.0 / (f64::from(shape.table_columns()) + 1.0);
        let mut center = row_height + row_height / 2.0;
        for _ in 0..column {
            center += row_height;
        }
        relative_point([x, (center * 10_000.0).round() / 10_000.0])[1]
    };
    Some(Point {
        x: node.x + (node.width * x).round(),
        y: node.y + (node.height * y).round(),
    })
}

pub(crate) enum Group {
    Fixed { points: [[f64; 2]; 4], len: usize },
    TableRows { x: f64, columns: u16 },
}

impl Group {
    fn all(points: [[f64; 2]; 3]) -> Self {
        Self::fixed(points)
    }

    fn single(point: [f64; 2]) -> Self {
        Self::fixed([point])
    }

    fn fixed<const N: usize>(points: [[f64; 2]; N]) -> Self {
        let mut slots = [[0.0; 2]; 4];
        slots[..N].copy_from_slice(&points.map(relative_point));
        Self::Fixed {
            points: slots,
            len: N,
        }
    }

    pub(crate) fn values(self) -> impl Iterator<Item = [f64; 2]> {
        let (points, len, rows) = match self {
            Self::Fixed { points, len } => (points, len, None),
            Self::TableRows { x, columns } => ([[0.0; 2]; 4], 0, Some((x, columns))),
        };
        let row_ports = rows
            .into_iter()
            .flat_map(|(x, columns)| source_table_row_ports(x, usize::from(columns)));
        points.into_iter().take(len).chain(row_ports)
    }
}

pub(crate) fn source_table_row_ports(x: f64, columns: usize) -> impl Iterator<Item = [f64; 2]> {
    let height = 1.0 / (columns as f64 + 1.0);
    let mut center = height + height / 2.0;
    (0..columns).map(move |_| {
        let rounded = (center * 10_000.0).round() / 10_000.0;
        center += height;
        relative_point([x, rounded])
    })
}

fn relative_point(position: [f64; 2]) -> [f64; 2] {
    // D2 stores port percentages at three decimal places before multiplying
    // by measured node dimensions and applying the final pixel rounding.
    position.map(|value| {
        let scaled = value * 1000.0;
        // The amd64 Go conversion returns the integer minimum for NaN or
        // out-of-range input. arm64 uses the saturating instructions.
        let truncated = if cfg!(target_arch = "x86_64")
            && !(i64::MIN as f64..-(i64::MIN as f64)).contains(&scaled)
        {
            i64::MIN
        } else {
            scaled as i64
        };
        truncated as f64 / 1000.0
    })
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
        PortShape::Table(0) => [
            Group::all(top),
            Group::single([0.0, 0.5]),
            Group::all(bottom),
            Group::single([1.0, 0.5]),
        ],
        PortShape::Table(columns) => [
            Group::all(top),
            Group::TableRows { x: 0.0, columns },
            Group::all(bottom),
            Group::TableRows { x: 1.0, columns },
        ],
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

pub(crate) const STEP_WEDGE_WIDTH: f64 = 35.0;

pub(crate) fn step_wedge_width(width: f64) -> f64 {
    if width <= STEP_WEDGE_WIDTH {
        width / 2.0
    } else {
        STEP_WEDGE_WIDTH
    }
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
