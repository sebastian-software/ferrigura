// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node}.go and lib/shape.

use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::node_shape::D2ShapeKind;
use crate::{Error, Point};

const PACKAGE_HEIGHT_SCALE: f64 = 0.2;
const PACKAGE_MAX_TOP: f64 = 55.0;
const STORED_WEDGE: f64 = 15.0;
const STEP_WEDGE: f64 = 35.0;
const QUEUE_ARC: f64 = 24.0;

pub(in crate::layout_graph::source_hierarchy::placement) fn container_padding(
    arena: &GraphArena,
    view: ViewId,
    node: usize,
    consider_children: bool,
) -> [f64; 4] {
    let [top, right, bottom, left] = arena.container_padding(view, Some(node), consider_children);
    [left, top, right, bottom]
}

pub(in crate::layout_graph::source_hierarchy::placement) fn inside(
    arena: &GraphArena,
    node: usize,
    padding: [f64; 4],
) -> Result<Point, Error> {
    let body = &arena.ordered_graph.nodes[node];
    let mut point = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    match arena.source_shape_kind(node) {
        D2ShapeKind::Package => {
            point.y += (body.height * PACKAGE_HEIGHT_SCALE).min(PACKAGE_MAX_TOP)
        }
        D2ShapeKind::StoredData => point.x += STORED_WEDGE,
        D2ShapeKind::Queue => point.x += QUEUE_ARC.min(body.width / 2.0),
        D2ShapeKind::Step => point.x += STEP_WEDGE,
        _ => {}
    }
    let [left, top, right, bottom] = padding;
    let half_x = (left + right) / 2.0;
    let half_y = (top + bottom) / 2.0;
    Ok(Point {
        x: (point.x + half_x).round() - (half_x.round() - left),
        y: (point.y + half_y).round() - (half_y.round() - top),
    })
}

pub(in crate::layout_graph::source_hierarchy::placement) fn fitted_dimensions(
    arena: &GraphArena,
    node: usize,
    dimensions: [f64; 2],
    [left, top, right, bottom]: [f64; 4],
) -> [f64; 2] {
    arena.fitted_dimensions(node, dimensions, [top, right, bottom, left])
}
