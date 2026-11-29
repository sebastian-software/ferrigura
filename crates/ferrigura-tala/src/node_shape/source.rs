// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/nodeshape/{policy,shape,snappoints}.go.

use super::{
    D2ShapeKind, Group, PortShape, SIDE_FRACTIONS, cylinder_arc_depth, mid_curve, relative_ports,
};

impl D2ShapeKind {
    pub(crate) fn source_snap_ports(
        self,
        width: f64,
        height: f64,
        columns: u16,
    ) -> ([Group; 4], &'static [usize]) {
        use D2ShapeKind::*;
        let centers: &'static [usize] = match self {
            Table if columns != 0 => &[],
            Table => &[1, 3, 5, 7],
            Step => &[1, 4, 7, 9],
            Diamond => &[0, 1, 2, 3],
            Package => &[0, 1, 4, 7, 10],
            Callout => &[1, 4, 8, 11],
            Cloud | Person => &[1, 3, 6, 8],
            C4Person => &[0, 2, 5, 7],
            _ => &[1, 4, 7, 10],
        };
        let groups = match self {
            Square | RealSquare | Page | Class | Text | Code | Image | Circle => {
                relative_ports(PortShape::Square, width, height)
            }
            Cylinder => relative_ports(PortShape::Cylinder, width, height),
            Step => relative_ports(PortShape::Step, width, height),
            Diamond => relative_ports(PortShape::Diamond, width, height),
            Oval => relative_ports(PortShape::Oval, width, height),
            Hexagon => relative_ports(PortShape::Hexagon, width, height),
            Table => relative_ports(PortShape::Table(columns), width, height),
            Parallelogram => parallelogram(width),
            Document => document(width, height),
            Queue => queue(width, height),
            Package => package(width, height),
            Callout => callout(width, height),
            StoredData => stored_data(width, height),
            Cloud => [
                Group::all([[0.16, 0.368], [0.378, 0.155], [0.815, 0.328]]),
                Group::fixed([[0.0, 0.7], [0.066, 0.935]]),
                horizontal(1.0),
                Group::fixed([[1.0, 0.7], [0.95, 0.89]]),
            ],
            Person => [
                Group::all([[0.21, 0.122], [0.5, 0.0], [0.79, 0.122]]),
                Group::fixed([[0.135, 0.35], [0.08, 0.75]]),
                Group::all([[0.25, 0.985], [0.5, 1.0], [0.75, 0.985]]),
                Group::fixed([[0.865, 0.35], [0.92, 0.75]]),
            ],
            C4Person => [
                Group::single([0.5, 0.0]),
                vertical(0.0, [0.45, 0.65, 0.85]),
                horizontal(1.0),
                vertical(1.0, [0.45, 0.65, 0.85]),
            ],
        };
        (groups, centers)
    }
}

fn horizontal(y: f64) -> Group {
    Group::all(SIDE_FRACTIONS.map(|x| [x, y]))
}

fn vertical(x: f64, positions: [f64; 3]) -> Group {
    Group::all(positions.map(|y| [x, y]))
}

fn parallelogram(width: f64) -> [Group; 4] {
    let wedge = if width < 26.0 { width / 2.0 } else { 26.0 };
    let inside = (width - wedge) / width;
    let left = [
        (wedge / 2.0 + wedge) / 2.0 / width,
        wedge / 2.0 / width,
        wedge / 2.0 / 2.0 / width,
    ];
    let [first, middle, last] = SIDE_FRACTIONS;
    [
        Group::all(SIDE_FRACTIONS.map(|x| [wedge / width + inside * x, 0.0])),
        Group::all([[left[0], first], [left[1], middle], [left[2], last]]),
        Group::all(SIDE_FRACTIONS.map(|x| [inside * x, 1.0])),
        Group::all([
            [inside + left[0], first],
            [inside + left[1], middle],
            [inside + left[2], last],
        ]),
    ]
}

fn document(width: f64, height: f64) -> [Group; 4] {
    let baseline = height * (16.3 / 18.925);
    let upper = height * (19.8 / 18.925);
    let lower = height * (12.8 / 18.925);
    let center = width / 2.0;
    [
        horizontal(0.0),
        vertical(0.0, SIDE_FRACTIONS),
        Group::all([
            mid_curve(
                [
                    [0.0, baseline],
                    [width / 6.0, upper],
                    [width / 3.0, upper],
                    [center, baseline],
                ],
                width,
                height,
            ),
            [center / width, baseline / height],
            mid_curve(
                [
                    [center, baseline],
                    [width * 2.0 / 3.0, lower],
                    [width * 5.0 / 6.0, lower],
                    [width, baseline],
                ],
                width,
                height,
            ),
        ]),
        vertical(1.0, SIDE_FRACTIONS),
    ]
}

fn queue(width: f64, height: f64) -> [Group; 4] {
    let arc = cylinder_arc_depth(width);
    let control = height * 0.45;
    let center = height / 2.0;
    let along = SIDE_FRACTIONS.map(|x| arc / width + ((width - arc * 2.0) / width) * x);
    [
        Group::all(along.map(|x| [x, 0.0])),
        Group::all([
            mid_curve(
                [[arc, 0.0], [0.0, 0.0], [0.0, control], [0.0, center]],
                width,
                height,
            ),
            [0.0, 0.5],
            mid_curve(
                [
                    [0.0, center],
                    [0.0, height - control],
                    [0.0, height],
                    [arc, height],
                ],
                width,
                height,
            ),
        ]),
        Group::all(along.map(|x| [x, 1.0])),
        Group::all([
            mid_curve(
                [
                    [width - arc, 0.0],
                    [width, 0.0],
                    [width, control],
                    [width, center],
                ],
                width,
                height,
            ),
            [1.0, 0.5],
            mid_curve(
                [
                    [width, center],
                    [width, height - control],
                    [width, height],
                    [width - arc, height],
                ],
                width,
                height,
            ),
        ]),
    ]
}

fn package(width: f64, height: f64) -> [Group; 4] {
    let header_width = if width < 100.0 {
        width * 0.5
    } else {
        (width * 0.5).clamp(50.0, 150.0)
    };
    let header_height = if height < 68.0 {
        height * 0.2
    } else {
        (height * 0.2).clamp(34.0, 55.0)
    };
    let left = header_width / width;
    let top = header_height / height;
    let sides = SIDE_FRACTIONS.map(|y| top + (1.0 - top) * y);
    [
        Group::all([
            [left * 0.33, 0.0],
            [left * 0.66, 0.0],
            [left + (1.0 - left) * 0.5, top],
        ]),
        vertical(0.0, sides),
        horizontal(1.0),
        vertical(1.0, sides),
    ]
}

fn callout(width: f64, height: f64) -> [Group; 4] {
    let tip_width = if width < 60.0 { width / 2.0 } else { 30.0 };
    let tip_height = if height < 90.0 { height / 2.0 } else { 45.0 };
    let bottom = (height - tip_height) / height;
    let sides = SIDE_FRACTIONS.map(|y| bottom * y);
    [
        horizontal(0.0),
        vertical(0.0, sides),
        Group::fixed([
            [0.5 * 0.33, bottom],
            [0.5 * 0.66, bottom],
            [0.5, 1.0],
            [1.0 - ((width / 2.0 - tip_width) / width) * 0.5, bottom],
        ]),
        vertical(1.0, sides),
    ]
}

fn stored_data(width: f64, height: f64) -> [Group; 4] {
    let wedge = if width < 15.0 { width / 2.0 } else { 15.0 };
    let horizontal_control = wedge * 0.27;
    let vertical_control = height * 0.27;
    let center = height / 2.0;
    let right = width - wedge;
    let side_width = right / width;
    let start = 1.0 - side_width;
    let along = SIDE_FRACTIONS.map(|x| start + x * side_width);
    [
        Group::all(along.map(|x| [x, 0.0])),
        Group::all([
            mid_curve(
                [
                    [wedge, 0.0],
                    [wedge - horizontal_control, 0.0],
                    [0.0, vertical_control],
                    [0.0, center],
                ],
                width,
                height,
            ),
            [0.0, 0.5],
            mid_curve(
                [
                    [wedge, height],
                    [wedge - horizontal_control, height],
                    [0.0, height - vertical_control],
                    [0.0, center],
                ],
                width,
                height,
            ),
        ]),
        Group::all(along.map(|x| [x, 1.0])),
        Group::all([
            mid_curve(
                [
                    [width, 0.0],
                    [width - horizontal_control, 0.0],
                    [right, vertical_control],
                    [right, center],
                ],
                width,
                height,
            ),
            [side_width, 0.5],
            mid_curve(
                [
                    [right, center],
                    [right, height - vertical_control],
                    [width - horizontal_control, height],
                    [width, height],
                ],
                width,
                height,
            ),
        ]),
    ]
}
