// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/labeling/{model,placement,guard}.go,
// internal/nodeshape/policy.go, and lib/label/label.go.

use crate::layout_graph::{Label, LayoutGraph};
use crate::ovg_seed::{PortShape, cylinder_arc_depth};
use crate::{Error, Point};

use super::{Box, PADDING, overlaps, spend};

#[derive(Clone, Copy)]
pub(super) struct NodeCaption {
    pub area: Box,
    position: Position,
    shape: PortShape,
}

impl NodeCaption {
    pub(super) fn outside(self) -> bool {
        self.position.outside()
    }

    pub(super) fn bounds(self, body: Box) -> Box {
        self.position
            .bounds(body, self.shape, self.area.width, self.area.height)
    }
}

#[derive(Clone, Copy)]
enum Alignment {
    Near,
    Middle,
    Far,
}

#[derive(Clone, Copy)]
enum Position {
    Inside(Alignment, Alignment),
    Top(Alignment),
    Bottom(Alignment),
    Left(Alignment),
    Right(Alignment),
}

use Alignment::{Far, Middle, Near};
use Position::{Bottom, Inside, Left, Right, Top};

const SQUARE_PREFERENCES: [&[Position]; 3] = [
    &[
        Inside(Middle, Middle),
        Inside(Middle, Near),
        Inside(Middle, Far),
        Inside(Near, Near),
        Inside(Far, Near),
        Inside(Near, Far),
        Inside(Far, Far),
        Top(Middle),
        Bottom(Middle),
    ],
    &[
        Inside(Near, Middle),
        Inside(Far, Middle),
        Top(Near),
        Top(Far),
        Bottom(Near),
        Bottom(Far),
    ],
    &[
        Left(Middle),
        Right(Middle),
        Left(Near),
        Left(Far),
        Right(Near),
        Right(Far),
    ],
];

const CONTAINER_PREFERENCES: [&[Position]; 3] = [
    &[
        Inside(Middle, Near),
        Top(Middle),
        Inside(Middle, Far),
        Bottom(Middle),
        Inside(Near, Near),
        Inside(Far, Near),
        Inside(Near, Far),
        Inside(Far, Far),
        Inside(Middle, Middle),
    ],
    &[
        Top(Near),
        Top(Far),
        Bottom(Near),
        Bottom(Far),
        Inside(Near, Middle),
        Inside(Far, Middle),
    ],
    SQUARE_PREFERENCES[2],
];

const ROUND_GOOD: &[Position] = &[Inside(Middle, Middle), Top(Middle), Bottom(Middle)];
const ROUND_OK: &[Position] = &[
    Inside(Middle, Near),
    Inside(Middle, Far),
    Inside(Near, Middle),
    Inside(Far, Middle),
];
const OUTSIDE_MIDDLE_SIDES: &[Position] = &[Left(Middle), Right(Middle)];
const OUTSIDE_CORNER_SIDES: &[Position] = &[Left(Near), Left(Far), Right(Near), Right(Far)];
const OUTSIDE_CORNERS: &[Position] = &[
    Top(Near),
    Top(Far),
    Bottom(Near),
    Bottom(Far),
    Left(Near),
    Left(Far),
    Right(Near),
    Right(Far),
];
const INSIDE_CORNERS: &[Position] = &[
    Inside(Near, Near),
    Inside(Far, Near),
    Inside(Near, Far),
    Inside(Far, Far),
];
const ROUND_PREFERENCES: &[&[Position]] = &[
    ROUND_GOOD,
    ROUND_OK,
    &[
        Inside(Near, Near),
        Inside(Far, Near),
        Inside(Near, Far),
        Inside(Far, Far),
        Left(Middle),
        Right(Middle),
    ],
    OUTSIDE_CORNERS,
];
const OVAL_PREFERENCES: &[&[Position]] = &[
    ROUND_GOOD,
    ROUND_OK,
    OUTSIDE_MIDDLE_SIDES,
    &[
        Inside(Near, Near),
        Inside(Far, Near),
        Inside(Near, Far),
        Inside(Far, Far),
        Top(Near),
        Top(Far),
        Bottom(Near),
        Bottom(Far),
        Left(Near),
        Left(Far),
        Right(Near),
        Right(Far),
    ],
];
const DIAMOND_PREFERENCES: &[&[Position]] = &[
    &[Inside(Middle, Middle)],
    &[
        Inside(Middle, Near),
        Inside(Middle, Far),
        Inside(Near, Middle),
        Inside(Far, Middle),
        Top(Middle),
        Bottom(Middle),
        Left(Middle),
        Right(Middle),
    ],
    INSIDE_CORNERS,
    OUTSIDE_CORNERS,
];
const CYLINDER_PREFERENCES: &[&[Position]] = &[
    ROUND_GOOD,
    &[
        Inside(Middle, Near),
        Inside(Middle, Far),
        Inside(Near, Middle),
        Inside(Far, Middle),
        Inside(Near, Near),
        Inside(Far, Near),
        Inside(Near, Far),
        Inside(Far, Far),
        Left(Middle),
        Right(Middle),
        Top(Near),
        Top(Far),
        Bottom(Near),
        Bottom(Far),
    ],
    OUTSIDE_CORNER_SIDES,
];
const STEP_PREFERENCES: &[&[Position]] = &[
    &[Inside(Middle, Middle)],
    &[
        Inside(Middle, Near),
        Inside(Middle, Far),
        Inside(Near, Middle),
        Inside(Far, Middle),
        Inside(Far, Near),
        Inside(Far, Far),
        Top(Middle),
        Bottom(Middle),
        Top(Near),
        Bottom(Near),
    ],
    &[
        Inside(Near, Near),
        Inside(Near, Far),
        Right(Middle),
        Left(Near),
        Left(Far),
    ],
    &[Left(Middle), Top(Far), Bottom(Far), Right(Near), Right(Far)],
];

fn preferences(shape: PortShape) -> &'static [&'static [Position]] {
    match shape {
        PortShape::Square | PortShape::Table(_) => &SQUARE_PREFERENCES,
        PortShape::Circle | PortShape::Hexagon => ROUND_PREFERENCES,
        PortShape::Oval => OVAL_PREFERENCES,
        PortShape::Diamond => DIAMOND_PREFERENCES,
        PortShape::Cylinder => CYLINDER_PREFERENCES,
        PortShape::Step => STEP_PREFERENCES,
    }
}

pub(crate) fn initialized_caption(
    node: Box,
    shape: PortShape,
    label: &Label,
    container: bool,
) -> Box {
    let positions = if container {
        &CONTAINER_PREFERENCES
    } else {
        preferences(shape)
    };
    positions[0][0].bounds(node, shape, label.width, label.height)
}

impl Position {
    const fn outside(self) -> bool {
        !matches!(self, Self::Inside(..))
    }

    fn bounds(self, node: Box, shape: PortShape, width: f64, height: f64) -> Box {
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

impl Alignment {
    fn coordinate(self, start: f64, span: f64, size: f64) -> f64 {
        match self {
            Self::Near => start + PADDING,
            Self::Middle => (start + span / 2.0) - size / 2.0,
            Self::Far => start + (span - size - PADDING),
        }
    }
}

pub(super) fn place(
    nodes: &[Box],
    labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    fixed: &[Box],
    remaining: &mut u32,
    topology: Option<&LayoutGraph>,
    shapes: Option<&[PortShape]>,
) -> Result<Vec<Option<NodeCaption>>, Error> {
    let mut reserved = fixed.to_vec();
    let mut result = Vec::with_capacity(nodes.len());
    for (owner, label) in labels.iter().enumerate() {
        spend(remaining, 1)?;
        let Some(label) = label else {
            result.push(None);
            continue;
        };
        let node = nodes[owner];
        let shape = shapes.map_or(PortShape::Square, |shapes| shapes[owner]);
        let obstacles = Obstacles {
            owner,
            nodes,
            paths,
            reserved: &reserved,
            topology,
        };
        let mut best: Option<(Position, Box, usize)> = None;
        let mut best_score = usize::MAX;
        let preferences = if topology.is_some_and(|graph| !graph.nodes[owner].children.is_empty()) {
            &CONTAINER_PREFERENCES[..]
        } else {
            preferences(shape)
        };
        for (tier, positions) in preferences.iter().enumerate() {
            let mut tied = Vec::new();
            for &position in *positions {
                spend(remaining, 1)?;
                let area = position.bounds(node, shape, label.width, label.height);
                if !position.outside() && !covers(inner_box(node, shape), pad(area, PADDING)) {
                    continue;
                }
                let score = obstacles.score(area, remaining)?;
                if score < best_score {
                    best = Some((position, area, tier));
                    best_score = score;
                    tied.clear();
                    if position.outside() {
                        tied.push((position, area));
                    }
                } else if score == best_score
                    && position.outside()
                    && best.is_some_and(|(p, _, old_tier)| p.outside() && tier == old_tier)
                {
                    tied.push((position, area));
                }
            }
            if tied.len() > 1 {
                let mut tiebreak_score = usize::MAX;
                for (position, area) in tied {
                    let double =
                        position.bounds(node, shape, label.width * 2.0, label.height * 2.0);
                    let score = obstacles.score(double, remaining)?;
                    if score < tiebreak_score {
                        best = Some((position, area, tier));
                        tiebreak_score = score;
                    }
                }
            }
        }
        let (position, area, _) = best.ok_or(Error::InvalidGraph)?;
        reserved.push(area);
        result.push(Some(NodeCaption {
            area,
            position,
            shape,
        }));
    }
    Ok(result)
}

struct Obstacles<'a> {
    owner: usize,
    nodes: &'a [Box],
    paths: &'a [Vec<Point>],
    reserved: &'a [Box],
    topology: Option<&'a LayoutGraph>,
}

impl Obstacles<'_> {
    fn overlaps_body(&self, area: Box, body: Box, index: usize) -> bool {
        if !overlaps(area, body, PADDING) {
            return false;
        }
        if index == self.owner {
            return !covers(body, area);
        }
        self.topology.is_none_or(|graph| {
            let parent = graph.nodes[index].parent;
            parent == graph.nodes[self.owner].parent
                || parent == Some(self.owner)
                || (graph.is_ancestor_of(index, self.owner) && !covers(body, area))
        })
    }

    fn score(&self, area: Box, remaining: &mut u32) -> Result<usize, Error> {
        let mut score = 0;
        for (index, &body) in self.nodes.iter().enumerate() {
            spend(remaining, 1)?;
            if self.overlaps_body(area, body, index) {
                score += 1;
            }
        }
        for points in self.paths {
            spend(remaining, points.len())?;
            for pair in points.windows(2) {
                if intersects_box(area, pair[0], pair[1], PADDING - 1.0) {
                    score += 1;
                }
            }
        }
        spend(remaining, self.reserved.len())?;
        score += 2 * self
            .reserved
            .iter()
            .filter(|&&other| overlaps(area, other, PADDING))
            .count();
        Ok(score)
    }
}

fn inner_box(body: Box, shape: PortShape) -> Box {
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

fn covers(outer: Box, inner: Box) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

fn pad(body: Box, clearance: f64) -> Box {
    Box {
        x: body.x - clearance,
        y: body.y - clearance,
        width: body.width + 2.0 * clearance,
        height: body.height + 2.0 * clearance,
    }
}

fn intersects_box(area: Box, a: Point, b: Point, padding: f64) -> bool {
    let bounds = [
        area.x - padding,
        area.y - padding,
        area.right() + padding,
        area.bottom() + padding,
    ];
    if [a, b]
        .into_iter()
        .any(|p| bounds[0] <= p.x && p.x <= bounds[2] && bounds[1] <= p.y && p.y <= bounds[3])
    {
        return true;
    }
    let [left, top, right, bottom] = bounds;
    let corners = [
        Point { x: left, y: top },
        Point { x: right, y: top },
        Point {
            x: right,
            y: bottom,
        },
        Point { x: left, y: bottom },
    ];
    corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .any(|(&p, &q)| intersects(p, q, a, b))
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    let turn = |p: Point, q: Point, r: Point| (q.y - p.y) * (r.x - p.x) - (q.x - p.x) * (r.y - p.y);
    let [abc, abd, cda, cdb] = [turn(a, b, c), turn(a, b, d), turn(c, d, a), turn(c, d, b)];
    if [abc, abd, cda, cdb].into_iter().all(|side| side == 0.0) {
        return a.x.min(b.x) <= c.x.max(d.x)
            && c.x.min(d.x) <= a.x.max(b.x)
            && a.y.min(b.y) <= c.y.max(d.y)
            && c.y.min(d.y) <= a.y.max(b.y);
    }
    let straddles = |p: f64, q: f64| p == 0.0 || q == 0.0 || (p < 0.0) != (q < 0.0);
    straddles(abc, abd) && straddles(cda, cdb)
}
