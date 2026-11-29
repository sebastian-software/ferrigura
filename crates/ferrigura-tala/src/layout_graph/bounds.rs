// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go.

use super::{
    LayoutGraph, PackingDecoration, Shape,
    geometry::{LoopExtents, go_max, go_min},
};
use crate::geometry::Box;
use crate::label_geometry::PADDING;
use crate::limits::WorkError;
use crate::node_shape::PortShape;
use crate::{Error, Point};

#[derive(Clone, Copy)]
pub(crate) struct BoundsNode {
    pub top_left: Option<Point>,
    pub width: f64,
    pub height: f64,
    pub shape: Shape,
    pub owner: Option<usize>,
    pub fixed_origin: Option<Point>,
    pub loop_extents: LoopExtents,
    pub label_size: Option<Point>,
    pub decoration: PackingDecoration,
    pub only_child: bool,
}

impl BoundsNode {
    pub(crate) fn from_layout(
        graph: &LayoutGraph,
        index: usize,
        top_left: Option<Point>,
        [width, height]: [f64; 2],
        loop_extents: LoopExtents,
    ) -> Option<Self> {
        let source = graph.nodes.get(index)?;
        let owner = source.parent;
        let decoration = source.packing_decoration;
        let only_child = decoration.icon_position_fixed
            && owner
                .map_or(&graph.roots, |parent| &graph.nodes[parent].children)
                .len()
                == 1;
        Some(Self {
            top_left,
            width,
            height,
            shape: source.shape,
            owner,
            fixed_origin: top_left.and_then(|position| source.fixed_origin(position)),
            loop_extents,
            label_size: source.label.as_ref().map(|label| Point {
                x: label.width,
                y: label.height,
            }),
            decoration,
            only_child,
        })
    }

    pub(crate) fn outside_icon_reserve(self) -> f64 {
        if self.decoration.icon_position_fixed && self.only_child {
            painted_outside_icon_size(self.width, self.height)
        } else {
            64.0
        }
    }
}

pub(crate) fn painted_outside_icon_size(width: f64, height: f64) -> f64 {
    let side = go_min(width, height);
    go_min(go_min(side, go_max(32.0, 0.5 * side)), 64.0).ceil()
}

#[derive(Debug)]
pub(crate) enum BoundsError {
    Unplaced,
    ContainerCycle,
    Work(WorkError),
}

impl From<WorkError> for BoundsError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl BoundsError {
    pub(crate) fn into_layout_error(self) -> Error {
        match self {
            Self::Unplaced | Self::ContainerCycle => Error::InvalidGraph,
            Self::Work(error) => error.into_layout_error(),
        }
    }
}

pub(crate) type Corners = (Point, Point);
pub(crate) type Measure = Result<Corners, BoundsError>;

const POSITIVE_INFINITY: Point = Point {
    x: f64::INFINITY,
    y: f64::INFINITY,
};
const NEGATIVE_INFINITY: Point = Point {
    x: f64::NEG_INFINITY,
    y: f64::NEG_INFINITY,
};

pub(crate) const EMPTY_CORNERS: Corners = (NEGATIVE_INFINITY, POSITIVE_INFINITY);
pub(crate) const INITIAL_CORNERS: Corners = (POSITIVE_INFINITY, NEGATIVE_INFINITY);

pub(crate) fn include_corners((min, max): &mut Corners, (start, end): Corners) {
    min.x = go_min(min.x, start.x);
    min.y = go_min(min.y, start.y);
    max.x = go_max(max.x, end.x);
    max.y = go_max(max.y, end.y);
}

pub(crate) fn include_body((min, max): &mut Corners, node: BoundsNode) {
    let Some(position) = node.top_left else {
        return;
    };
    // A NaN body edge does not disqualify any peer from the boundary.
    if position.x < min.x {
        min.x = position.x;
    }
    if position.y < min.y {
        min.y = position.y;
    }
    let right = position.x + node.width;
    let bottom = position.y + node.height;
    if right > max.x {
        max.x = right;
    }
    if bottom > max.y {
        max.y = bottom;
    }
}

/// Measures source bounding boxes without applying a fixed-origin translation.
pub(crate) fn bounding_box_values(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
) -> Measure {
    projected_bounds(indices, &node_at, true).map(|(bounds, _)| bounds)
}

/// Measures one node without the surrounding peers' decoration space.
pub(crate) fn node_bounding_box_values(node: BoundsNode) -> Measure {
    node_bounds_with_peers(node, None::<fn() -> Measure>, true)
}

/// Graph-owned unmetered fixed geometry. Owner lookup includes supplied ancestors.
pub(crate) fn fixed_bounding_box_values(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
) -> Measure {
    fixed_bounds_with_rounding(indices, node_at, true)
}

pub(crate) fn unrounded_fixed_bounding_box_values(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
) -> Measure {
    fixed_bounds_with_rounding(indices, node_at, false)
}

fn fixed_bounds_with_rounding(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
    round_dimensions: bool,
) -> Measure {
    let (mut bounds, has_fixed) = projected_bounds(indices, &node_at, round_dimensions)?;
    if has_fixed && let Some(origin) = fixed_origin(indices, &node_at, || Ok(()))? {
        bounds.0 = origin;
    }
    Ok(bounds)
}

fn projected_bounds(
    indices: &[usize],
    node_at: &impl Fn(usize) -> Option<BoundsNode>,
    round_dimensions: bool,
) -> Result<(Corners, bool), BoundsError> {
    if indices.is_empty() {
        return Ok((EMPTY_CORNERS, false));
    }
    let mut bounds = INITIAL_CORNERS;
    let mut extrema = None;
    let mut has_fixed = false;
    for &index in indices {
        let node = node_at(index).ok_or(BoundsError::Unplaced)?;
        let corners = node_bounds_with_peers(
            node,
            Some(|| {
                Ok(*extrema.get_or_insert_with(|| {
                    let mut body = INITIAL_CORNERS;
                    for &peer in indices {
                        if let Some(node) = node_at(peer) {
                            include_body(&mut body, node);
                        }
                    }
                    body
                }))
            }),
            round_dimensions,
        )?;
        include_corners(&mut bounds, corners);
        has_fixed |= node.fixed_origin.is_some();
    }
    Ok((bounds, has_fixed))
}

pub(crate) fn node_bounds_with_peers(
    node: BoundsNode,
    measure_extrema: Option<impl FnOnce() -> Measure>,
    round_dimensions: bool,
) -> Measure {
    let position = node.top_left.ok_or(BoundsError::Unplaced)?;
    let body = Box {
        x: position.x,
        y: position.y,
        width: node.width,
        height: node.height,
    };
    let right = body.x + body.width;
    let bottom = body.y + body.height;
    let mut min = position;
    let mut max = if round_dimensions {
        Point {
            x: right.round(),
            y: bottom.round(),
        }
    } else {
        Point {
            x: right,
            y: bottom,
        }
    };
    if node.decoration.is_3d {
        // The upstream hexagon adjustment divides the integer constant.
        min.y -= if node.shape == Shape::Hexagon {
            7.0
        } else {
            15.0
        };
        max.x += 15.0;
    } else if node.decoration.is_multiple {
        min.y -= 10.0;
        max.x += 10.0;
    }

    min.x -= node.loop_extents.left;
    min.y -= node.loop_extents.top;
    max.x += node.loop_extents.right;
    max.y += node.loop_extents.bottom;

    let Some(measure_extrema) = measure_extrema else {
        return Ok((min, max));
    };
    if let Some((label, size)) = node.decoration.label_position.zip(node.label_size)
        && label.outside()
    {
        let (first, last) = measure_extrema()?;
        // Outside placement always uses the full body box.
        let label = label.bounds(body, PortShape::Square, size.x, size.y);
        let padding = |interior| if interior { 2.0 * PADDING } else { PADDING };
        if label.x < min.x {
            min.x = (label.x - padding(first.x < position.x)).floor();
        }
        if label.y < min.y {
            min.y = (label.y - padding(first.y < position.y)).floor();
        }
        if label.x + size.x > max.x {
            max.x = (label.x + size.x + padding(last.x > right)).ceil();
        }
        if label.y + size.y > max.y {
            max.y = (label.y + size.y + padding(last.y > bottom)).ceil();
        }
    }
    if let Some(icon) = node.decoration.icon_position
        && icon.outside()
    {
        let size = node.outside_icon_reserve();
        let icon = icon.bounds(body, PortShape::Square, size, size);
        let padding = 2.0 * PADDING;
        min.x = go_min(min.x, (icon.x - padding).floor());
        min.y = go_min(min.y, (icon.y - padding).floor());
        max.x = go_max(max.x, (icon.x + size + padding).ceil());
        max.y = go_max(max.y, (icon.y + size + padding).ceil());
    }
    Ok((min, max))
}

pub(crate) fn fixed_origin(
    indices: &[usize],
    node_at: &impl Fn(usize) -> Option<BoundsNode>,
    mut step: impl FnMut() -> Result<(), BoundsError>,
) -> Result<Option<Point>, BoundsError> {
    let mut owner = None;
    let mut shallowest = usize::MAX;
    for &index in indices {
        step()?;
        let Some(container) = node_at(index).and_then(|node| node.owner) else {
            owner = None;
            break;
        };
        let level = container_level(container, node_at, &mut step)?;
        if level < shallowest {
            owner = Some(container);
            shallowest = level;
        }
    }
    for &index in indices {
        step()?;
        let node = node_at(index).ok_or(BoundsError::Unplaced)?;
        if node.owner == owner && node.fixed_origin.is_some() {
            return Ok(node.fixed_origin);
        }
    }
    Ok(None)
}

fn container_level(
    container: usize,
    node_at: &impl Fn(usize) -> Option<BoundsNode>,
    step: &mut impl FnMut() -> Result<(), BoundsError>,
) -> Result<usize, BoundsError> {
    let mut stack = [0; 16];
    let mut overflow = Vec::new();
    let mut level = 0;
    let mut next = Some(container);
    while let Some(current) = next {
        step()?;
        let visited = level.min(stack.len());
        if stack[..visited].contains(&current) || overflow.contains(&current) {
            return Err(BoundsError::ContainerCycle);
        }
        if let Some(entry) = stack.get_mut(level) {
            *entry = current;
        } else {
            overflow.push(current);
        }
        level += 1;
        next = node_at(current).and_then(|node| node.owner);
    }
    Ok(level)
}
