// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/labeling/{model,placement,guard}.go,
// internal/nodeshape/policy.go, and lib/label/label.go.

use crate::label_geometry::{
    CaptionAlignment as Alignment, CaptionPosition as Position, inner_box,
};
use crate::layout_graph::{Label, LayoutGraph, geometry::box_overlaps_line};
use crate::node_shape::PortShape;
use crate::{Error, Point};

use super::{Box, LabelWork, PADDING, is_descendant_of, overlaps};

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

pub(super) fn place(
    nodes: &[Box],
    labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    fixed: &[Box],
    work: &mut LabelWork<'_>,
    topology: Option<&LayoutGraph>,
    shapes: Option<&[PortShape]>,
) -> Result<Vec<Option<NodeCaption>>, Error> {
    let mut reserved = fixed.to_vec();
    let mut result = Vec::with_capacity(nodes.len());
    for (owner, label) in labels.iter().enumerate() {
        work.add(1)?;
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
                work.add(1)?;
                let area = position.bounds(node, shape, label.width, label.height);
                if !position.outside() && !covers(inner_box(node, shape), pad(area, PADDING)) {
                    continue;
                }
                let score = obstacles.score(area, work)?;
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
                    let score = obstacles.score(double, work)?;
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
    fn overlaps_body(
        &self,
        area: Box,
        body: Box,
        index: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<bool, Error> {
        if !overlaps(area, body, PADDING) {
            return Ok(false);
        }
        if index == self.owner {
            return Ok(!covers(body, area));
        }
        if let Some(graph) = self.topology {
            let parent = graph.nodes[index].parent;
            return Ok(parent == graph.nodes[self.owner].parent
                || parent == Some(self.owner)
                || (is_descendant_of(graph, self.owner, index, work)? && !covers(body, area)));
        }
        Ok(true)
    }

    fn score(&self, area: Box, work: &mut LabelWork<'_>) -> Result<usize, Error> {
        let mut score = 0;
        for (index, &body) in self.nodes.iter().enumerate() {
            work.add(1)?;
            if self.overlaps_body(area, body, index, work)? {
                score += 1;
            }
        }
        for points in self.paths {
            work.add(1)?;
            for pair in points.windows(2) {
                work.add(1)?;
                if box_overlaps_line(area, pair[0], pair[1], PADDING - 1.0) {
                    score += 1;
                }
            }
        }
        for &other in self.reserved {
            work.add(1)?;
            if overlaps(area, other, PADDING) {
                score += 2;
            }
        }
        Ok(score)
    }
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
