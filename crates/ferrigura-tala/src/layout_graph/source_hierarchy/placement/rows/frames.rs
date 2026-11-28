// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node}.go and lib/shape.

use crate::labeling::PADDING as LABEL_PADDING;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::layout_graph::{LayoutNode, Shape};
use crate::ovg_seed::D2ShapeKind;
use crate::placement::BoundsNode;
use crate::routing::LoopExtents;
use crate::{Error, Point};

const CONTAINER_PADDING: f64 = 60.0;
const NODE_GAP: f64 = 20.0;
const MAX_ICON: f64 = 64.0;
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
    let frame = &arena.ordered_graph.nodes[node];
    let state = &arena.node_state[node];
    let children = arena
        .containers(view)
        .get(&Some(node))
        .map_or(&[][..], Vec::as_slice);
    let mut margins = [0.0_f64; 4];
    let mut has_child_icon = false;
    for &child in children.iter().filter(|_| consider_children) {
        let child_record = &arena.ordered_graph.nodes[child];
        let decoration = child_record.packing_decoration;
        has_child_icon |= decoration.icon_position.is_some()
            && kind(arena, child) != D2ShapeKind::Image
            && !decoration.icon_position_fixed;
        for (side, value) in margins.iter_mut().enumerate() {
            *value = value.max(arena.node_state[child].margin[side]);
        }
    }

    let mut padding = CONTAINER_PADDING;
    let circle = kind(arena, node) == D2ShapeKind::Circle;
    let decoration = frame.packing_decoration;
    let reservable_icon = decoration
        .icon_position
        .is_some_and(|position| !decoration.icon_position_fixed || !position.outside());
    if circle {
        padding /= 4.0;
    }
    if has_child_icon || (reservable_icon && kind(arena, node) != D2ShapeKind::Image) {
        padding = MAX_ICON + 2.0 * LABEL_PADDING;
    }

    let mut spacing = [CONTAINER_PADDING; 4];
    if let Some(label) = &frame.label
        && is_inside_label(frame)
    {
        let width = label.width + 2.0 * LABEL_PADDING;
        let height = label.height + 2.0 * LABEL_PADDING;
        if let Some(side) = decoration
            .label_position
            .and_then(|position| position.container_padding_side())
        {
            let reserve = if side % 2 == 0 { width } else { height };
            spacing[side] = spacing[side].max(reserve);
        }
        accommodate(&mut spacing, 0, width, frame.width);
        accommodate(&mut spacing, 1, height, frame.height);
    }
    for side in 0..4 {
        spacing[side] = spacing[side].max(state.padding[side] + margins[side]);
        if circle {
            spacing[side] /= 4.0;
        }
        spacing[side] = spacing[side].max(state.padding[side]).max(padding);
    }

    if let [child] = children {
        reserve_centered_title(arena, view, node, *child, &mut spacing);
        fit_authored_gutters(arena, node, *child, &mut spacing);
    }
    spacing
}

fn accommodate(spacing: &mut [f64; 4], side: usize, required: f64, available: f64) {
    let minimum = required + spacing[side] + spacing[side + 2];
    if available < minimum {
        let extra = ((minimum - available) / 2.0).ceil();
        spacing[side] = spacing[side].max(extra);
        spacing[side + 2] = spacing[side + 2].max(extra);
    }
}

fn reserve_centered_title(
    arena: &GraphArena,
    view: ViewId,
    frame: usize,
    child: usize,
    spacing: &mut [f64; 4],
) {
    let container = &arena.ordered_graph.nodes[frame];
    let body = &arena.ordered_graph.nodes[child];
    let decoration = container.packing_decoration;
    let child_decoration = body.packing_decoration;
    let Some(title) = container.label.as_ref().filter(|_| {
        rectangular(kind(arena, frame))
            && decoration.icon_position.is_none()
            && decoration.label_position_fixed
            && decoration
                .label_position
                .is_some_and(|position| position.is_inside_center())
    }) else {
        return;
    };
    if !rectangular(kind(arena, child))
        || arena.node_state[child].is_container
        || body.fixed_top_left.is_some()
        || child_decoration.icon_position.is_some()
        || child_decoration.is_3d
        || child_decoration.is_multiple
        || (body.label.is_some() && !is_inside_label(body))
    {
        return;
    }

    let [width, height] = fitted_dimensions(arena, frame, [body.width, body.height], *spacing);
    let title_x = (width - title.width) / 2.0;
    let title_y = (height - title.height) / 2.0;
    let [left, top, _, bottom] = *spacing;
    if title_x >= left + body.width
        || title_x + title.width <= left
        || title_y >= top + body.height
        || title_y + title.height <= top
    {
        return;
    }
    let below_title = (title_y + title.height + LABEL_PADDING).ceil();
    let has_siblings = arena
        .containers(view)
        .get(&arena.owning_container(frame))
        .is_some_and(|items| items.len() > 1);
    let remaining = height - below_title - body.height;
    if has_siblings && remaining >= LABEL_PADDING {
        spacing[1] = below_title;
        spacing[3] = remaining;
    } else {
        spacing[1] = (body.height + bottom + title.height + 2.0 * LABEL_PADDING).max(below_title);
    }
}

fn fit_authored_gutters(arena: &GraphArena, frame: usize, child: usize, spacing: &mut [f64; 4]) {
    let container = &arena.ordered_graph.nodes[frame];
    if container.desired_width.is_none() && container.desired_height.is_none() {
        return;
    }
    let body = &arena.ordered_graph.nodes[child];
    let decoration = body.packing_decoration;
    if !rectangular(kind(arena, frame))
        || aspect_one(kind(arena, frame))
        || container.packing_decoration.icon_position.is_some()
        || !container.incident_edges.is_empty()
        || !arena.node_state[frame].nears.is_empty()
        || (container.label.is_some() && is_inside_label(container))
        || !rectangular(kind(arena, child))
        || arena.node_state[child].is_container
        || body.fixed_top_left.is_some()
        || decoration.icon_position.is_some()
        || decoration.is_3d
        || decoration.is_multiple
        || !body.incident_edges.is_empty()
        || !arena.node_state[child].nears.is_empty()
        || body.label.as_ref().is_some_and(|label| {
            !is_inside_label(body) || label.width > body.width || label.height > body.height
        })
    {
        return;
    }
    for (side, requested, size) in [
        (0, container.desired_width, body.width),
        (1, container.desired_height, body.height),
    ] {
        if let Some(requested) = requested {
            let gap = NODE_GAP.max(((requested - size) / 2.0).floor());
            spacing[side] = spacing[side].min(gap);
            spacing[side + 2] = spacing[side + 2].min(gap);
        }
    }
}

pub(in crate::layout_graph::source_hierarchy::placement) fn inside(
    arena: &GraphArena,
    node: usize,
    padding: [f64; 4],
) -> Result<Point, Error> {
    let body = &arena.ordered_graph.nodes[node];
    let mut point = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    match kind(arena, node) {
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
    [mut width, mut height]: [f64; 2],
    [left, top, right, bottom]: [f64; 4],
) -> [f64; 2] {
    let body = &arena.ordered_graph.nodes[node];
    let kind = kind(arena, node);
    if let Some(label) = &body.label
        && is_inside_label(body)
    {
        if body.desired_width.is_none() {
            width = width.max(label.width - left - right + LABEL_PADDING * 4.0);
        }
        if body.desired_height.is_none() {
            height = height.max(label.height - top - bottom + LABEL_PADDING * 4.0);
        }
    }
    let padding_x = left + right;
    let padding_y = top + bottom;
    let inner_height = height + padding_y;
    let base_width = width + padding_x;
    let [width, height] = match kind {
        D2ShapeKind::Package => [
            base_width.ceil(),
            (inner_height
                + (inner_height * PACKAGE_HEIGHT_SCALE / (1.0 - PACKAGE_HEIGHT_SCALE))
                    .min(PACKAGE_MAX_TOP))
            .ceil(),
        ],
        D2ShapeKind::StoredData => [
            (base_width + 2.0 * STORED_WEDGE).ceil(),
            inner_height.ceil(),
        ],
        D2ShapeKind::Step => [(base_width + 2.0 * STEP_WEDGE).ceil(), inner_height.ceil()],
        D2ShapeKind::Queue => [
            (3.0 * QUEUE_ARC + width + padding_x).ceil(),
            inner_height.ceil(),
        ],
        _ => [base_width.ceil(), inner_height.ceil()],
    };
    let width = body
        .desired_width
        .map_or(width, |desired| width.max(desired));
    let height = body
        .desired_height
        .map_or(height, |desired| height.max(desired));
    if aspect_one(kind) {
        [width.max(height); 2]
    } else {
        [width, height]
    }
}

pub(in crate::layout_graph::source_hierarchy::placement) fn measure_node(
    arena: &GraphArena,
    view: ViewId,
    slot: usize,
) -> Option<BoundsNode> {
    let node = arena.ordered_graph.nodes.get(slot)?;
    let state = &arena.node_state[slot];
    let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
    let loops = LoopExtents {
        left,
        top,
        right,
        bottom,
    };
    let mut bounds = BoundsNode::from_layout(
        &arena.ordered_graph,
        slot,
        state.top_left,
        [node.width, node.height],
        loops,
    )?;
    bounds.owner = arena.owning_container(slot);
    bounds.only_child = bounds.decoration.icon_position_fixed
        && arena
            .containers(view)
            .get(&bounds.owner)
            .is_some_and(|nodes| nodes.len() == 1);
    Some(bounds)
}

fn is_inside_label(node: &LayoutNode) -> bool {
    !node
        .packing_decoration
        .label_position
        .is_some_and(|position| position.outside())
}

pub(in crate::layout_graph::source_hierarchy::placement) fn is_rectangular(
    arena: &GraphArena,
    node: usize,
) -> bool {
    rectangular(kind(arena, node))
}

fn rectangular(kind: D2ShapeKind) -> bool {
    matches!(
        kind,
        D2ShapeKind::Square
            | D2ShapeKind::RealSquare
            | D2ShapeKind::Table
            | D2ShapeKind::Text
            | D2ShapeKind::Code
            | D2ShapeKind::Image
            | D2ShapeKind::Class
    )
}

fn aspect_one(kind: D2ShapeKind) -> bool {
    matches!(kind, D2ShapeKind::RealSquare | D2ShapeKind::Circle)
}

pub(in crate::layout_graph::source_hierarchy::placement) fn kind(
    arena: &GraphArena,
    node: usize,
) -> D2ShapeKind {
    arena.node_state[node].source_shape.unwrap_or_else(|| {
        match arena.ordered_graph.nodes[node].shape {
            Shape::Square => D2ShapeKind::Square,
            Shape::Diamond => D2ShapeKind::Diamond,
            Shape::Circle => D2ShapeKind::Circle,
            Shape::Oval => D2ShapeKind::Oval,
            Shape::Cylinder => D2ShapeKind::Cylinder,
            Shape::Hexagon => D2ShapeKind::Hexagon,
            Shape::Table => D2ShapeKind::Table,
        }
    })
}
