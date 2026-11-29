// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{frame_clearance,decoration_clearance}.go.

use super::*;
use crate::layout_graph::source_views::{decorations::outside_position, label_geometry::LabelHost};

pub(super) struct DecorationBoxes {
    node: usize,
    pub(super) body: Box,
    pub(super) caption: Option<Box>,
    pub(super) icon: Option<Box>,
}

impl GraphArena {
    pub(crate) fn clear_source_isolated_frame_decoration(
        &mut self,
        view: ViewId,
        source: &SourcePolishAuthored,
    ) {
        let graph = self.view(view);
        if source.nodes.len() != 2
            || !source.edges.is_empty()
            || graph.nodes.len() != 2
            || graph.is_root_hierarchy
        {
            return;
        }
        let containers = self.containers(view);
        let Some([frame]) = containers.get(&None).map(Vec::as_slice) else {
            return;
        };
        let Some([child]) = containers.get(&Some(*frame)).map(Vec::as_slice) else {
            return;
        };
        let (frame, child) = (*frame, *child);
        let rectangular = |node| {
            matches!(
                self.source_shape_kind(node),
                D2ShapeKind::Square | D2ShapeKind::RealSquare
            )
        };
        let oval = matches!(
            self.source_shape_kind(frame),
            D2ShapeKind::Oval | D2ShapeKind::Circle
        );
        if !(rectangular(frame) || oval)
            || !rectangular(child)
            || self.node_state[frame].force_hierarchy
            || self.node_state[child].force_hierarchy
            || self.icon_position(child).is_some()
            || source.nodes.iter().any(|node| {
                node.near
                    || node.pinned
                    || node.partial_pin
                    || node.decorated
                    || node.icon_style
                    || node.nonplain_caption
            })
        {
            return;
        }
        let Some(child_paint) = self.rendered_polish_decorations(child) else {
            return;
        };
        let Some(frame_paint) = self.rendered_polish_decorations(frame) else {
            return;
        };
        let content = child_paint
            .caption
            .map_or(child_paint.body, |caption| union(child_paint.body, caption));
        let (frame_caption, frame_icon) = (self.label_position(frame), self.icon_position(frame));
        let child_decoration = self.ordered_graph.nodes[child].packing_decoration;
        let delta = if frame_caption.is_none()
            && frame_icon.is_none()
            && child_decoration.label_position_fixed
            && self
                .label_position(child)
                .is_some_and(|position| !outside_position(position))
            && let Some(caption) = child_paint.caption
        {
            if frame_contains(
                frame_paint.body,
                caption,
                Point { x: 0.0, y: 0.0 },
                oval,
                0.0,
            ) {
                return;
            }
            let center = box_center(frame_paint.body);
            let content_center = box_center(content);
            let x = (center.x - content_center.x).round();
            let y = (center.y - content_center.y).round();
            [Point { x, y: 0.0 }, Point { x: 0.0, y }, Point { x, y }]
                .into_iter()
                .find(|&delta| frame_contains(frame_paint.body, content, delta, oval, NODE_GAP))
        } else {
            let frame_decoration = self.ordered_graph.nodes[frame].packing_decoration;
            let mut obstacle = None;
            if frame_caption.is_some_and(|position| !outside_position(position)) {
                if !frame_decoration.label_position_fixed {
                    return;
                }
                obstacle = frame_paint.caption;
            }
            if frame_icon.is_some_and(|position| !outside_position(position)) {
                if obstacle.is_some() || !frame_decoration.icon_position_fixed {
                    return;
                }
                obstacle = frame_paint.icon;
            }
            let Some(obstacle) = obstacle else {
                return;
            };
            if !boxes_overlap(obstacle, child_paint.body, 0.0)
                && !child_paint
                    .caption
                    .is_some_and(|caption| boxes_overlap(obstacle, caption, 0.0))
            {
                return;
            }
            let mut best = None;
            let mut best_distance = f64::INFINITY;
            for delta in [
                Point {
                    x: 0.0,
                    y: (obstacle.bottom() + PADDING - content.y).ceil(),
                },
                Point {
                    x: 0.0,
                    y: (obstacle.y - PADDING - content.y - content.height).floor(),
                },
                Point {
                    x: (obstacle.right() + PADDING - content.x).ceil(),
                    y: 0.0,
                },
                Point {
                    x: (obstacle.x - PADDING - content.x - content.width).floor(),
                    y: 0.0,
                },
            ] {
                let distance = delta.x.abs() + delta.y.abs();
                if distance < best_distance
                    && frame_contains(frame_paint.body, content, delta, oval, NODE_GAP)
                {
                    best = Some(delta);
                    best_distance = distance;
                }
            }
            best
        };
        if let Some(delta) = delta
            && let Some(point) = &mut self.node_state[child].top_left
        {
            if delta.x != 0.0 {
                point.x = child_paint.body.x + delta.x;
            }
            if delta.y != 0.0 {
                point.y = child_paint.body.y + delta.y;
            }
        }
    }

    pub(crate) fn clear_source_crowded_captions(
        &mut self,
        view: ViewId,
        source: &SourcePolishAuthored,
    ) {
        const MAX_OBJECTS: usize = 16;
        let graph = self.view(view);
        if !graph.edges.is_empty()
            || !(2..=MAX_OBJECTS).contains(&graph.nodes.len())
            || source.nodes.len() > MAX_OBJECTS
            || graph.is_root_hierarchy
            || source.outer_container_double_border
        {
            return;
        }
        let fixed_icon = |arena: &Self, node| {
            arena.has_polish_icon(node)
                && arena.ordered_graph.nodes[node]
                    .packing_decoration
                    .icon_position_fixed
        };
        let movable = |arena: &Self, node: usize| {
            !arena.node_state[node].is_container
                && !arena.ordered_graph.nodes[node]
                    .packing_decoration
                    .label_position_fixed
                && arena.label_position(node).is_some_and(outside_position)
        };
        if !graph
            .nodes
            .iter()
            .any(|&node| self.node_state[node].sequence.is_some() || fixed_icon(self, node))
            || !graph.nodes.iter().any(|&node| movable(self, node))
            || source
                .nodes
                .iter()
                .any(|node| node.decorated || node.icon_style)
        {
            return;
        }
        let mut items = Vec::with_capacity(graph.nodes.len());
        let mut envelope = PixelBox::default();
        for &node in &graph.nodes {
            let body = &self.ordered_graph.nodes[node];
            let state = &self.node_state[node];
            if !matches!(
                self.source_shape_kind(node),
                D2ShapeKind::Square | D2ShapeKind::Step | D2ShapeKind::Person
            ) || state.invisible
                || state.force_hierarchy
                || body
                    .label
                    .as_ref()
                    .is_some_and(|label| !plain_caption_spacing(&label.text))
                || body.parent.is_some_and(|parent| {
                    self.source_shape_kind(parent) != D2ShapeKind::Square
                        || self.ordered_graph.nodes[parent].parent.is_some()
                })
            {
                return;
            }
            let Some(item) = self.rendered_polish_decorations(node) else {
                return;
            };
            envelope = envelope.union(PixelBox::from_box(item.body));
            if self.label_position(node).is_some_and(outside_position)
                && let Some(caption) = item.caption
            {
                envelope = envelope.union(PixelBox::from_box(caption));
            }
            items.push(item);
        }
        for index in 0..items.len() {
            let owner = &items[index];
            let node = owner.node;
            let Some(caption) = owner.caption.filter(|_| movable(self, node)) else {
                continue;
            };
            let sequence = self.node_state[node].sequence;
            if !items.iter().any(|other| {
                other.node != node
                    && (other.icon.is_some_and(|icon| {
                        fixed_icon(self, other.node) && boxes_overlap(caption, icon, 0.0)
                    }) || (sequence.is_some()
                        && sequence == self.node_state[other.node].sequence
                        && other
                            .caption
                            .is_some_and(|other| boxes_overlap(caption, other, 0.0))))
            }) {
                continue;
            }
            let host = LabelHost {
                outer: owner.body,
                inner: owner.body,
            };
            for position in [11, 2, 10, 1, 12, 3, 5, 8] {
                let candidate = host.caption_box(position, [caption.width, caption.height]);
                if envelope.covers(PixelBox::from_box(candidate))
                    && clear_caption_position(
                        owner,
                        candidate,
                        &items,
                        self.ordered_graph.nodes[node].parent,
                    )
                {
                    self.set_decoration_positions(node, Some(position), self.icon_position(node));
                    items[index].caption = Some(candidate);
                    break;
                }
            }
        }
    }

    fn has_polish_icon(&self, node: usize) -> bool {
        self.icon_position(node).is_some() && self.source_shape_kind(node) != D2ShapeKind::Image
    }

    pub(super) fn rendered_polish_caption(&self, node: usize) -> Option<Box> {
        self.rendered_polish_decorations(node)?.caption
    }

    pub(super) fn rendered_polish_decorations(&self, node: usize) -> Option<DecorationBoxes> {
        let raw = self.node_box(node).ok().flatten()?;
        let body = Box {
            x: raw.x.trunc(),
            y: raw.y.trunc(),
            width: raw.width.trunc(),
            height: raw.height.trunc(),
        };
        let host = LabelHost {
            outer: body,
            inner: self.source_shape_kind(node).unrounded_label_inner_box(body),
        };
        let caption = self.ordered_graph.nodes[node]
            .label
            .as_ref()
            .filter(|label| !label.text.is_empty())
            .map(|label| {
                let position = self.label_position(node).unwrap_or_default();
                let size = [label.width.trunc(), label.height.trunc()];
                if (22..=33).contains(&position) {
                    LabelHost {
                        outer: body,
                        inner: body,
                    }
                    .caption_box(position, size)
                } else {
                    host.caption_box(position, size)
                }
            });
        let icon = self
            .icon_position(node)
            .filter(|_| self.has_polish_icon(node))
            .map(|position| {
                let outer = outside_position(position);
                let size =
                    rendered_icon_size(if outer { host.outer } else { host.inner }, position);
                host.caption_box(position, [size, size])
            });
        Some(DecorationBoxes {
            node,
            body,
            caption,
            icon,
        })
    }
}

pub(super) fn plain_caption_spacing(text: &str) -> bool {
    text.trim() == text && !text.contains("  ") && !text.contains(['\r', '\n', '\t'])
}

fn rendered_icon_size(host: Box, position: i8) -> f64 {
    let shortest = go_min(host.width, host.height).trunc();
    if shortest <= 0.0 {
        return 0.0;
    }
    let half = (shortest * 0.5).ceil();
    let size = if position == INSIDE_MIDDLE_CENTER {
        half
    } else {
        go_min(shortest, go_max(32.0, half))
    };
    let size = go_min(size, 64.0);
    if outside_position(position) {
        size
    } else {
        go_min(size, go_max(shortest - 2.0 * PADDING, 0.0))
    }
}

fn union(a: Box, b: Box) -> Box {
    let x = go_min(a.x, b.x);
    let y = go_min(a.y, b.y);
    Box {
        x,
        y,
        width: go_max(a.right(), b.right()) - x,
        height: go_max(a.bottom(), b.bottom()) - y,
    }
}

pub(super) fn box_center(body: Box) -> Point {
    Point {
        x: source_mul_add(body.width, 0.5, body.x),
        y: source_mul_add(body.height, 0.5, body.y),
    }
}

fn frame_contains(frame: Box, content: Box, delta: Point, oval: bool, margin: f64) -> bool {
    let rx = frame.width / 2.0;
    let ry = frame.height / 2.0;
    let center = box_center(frame);
    let point = box_center(content);
    let dx = (point.x + delta.x - center.x).abs() + content.width / 2.0 + margin;
    let dy = (point.y + delta.y - center.y).abs() + content.height / 2.0 + margin;
    if oval {
        dx * dx / (rx * rx) + dy * dy / (ry * ry) <= 1.0
    } else {
        dx <= rx && dy <= ry
    }
}

fn clear_caption_position(
    owner: &DecorationBoxes,
    candidate: Box,
    items: &[DecorationBoxes],
    parent: Option<usize>,
) -> bool {
    let room = Box {
        x: candidate.x - PADDING,
        y: candidate.y - PADDING,
        width: candidate.width + 2.0 * PADDING,
        height: candidate.height + 2.0 * PADDING,
    };
    let center = box_center(candidate);
    let distance = |body: Box| {
        let dx = go_max(
            go_max(0.0, body.x - center.x),
            center.x - body.x - body.width,
        );
        let dy = go_max(
            go_max(0.0, body.y - center.y),
            center.y - body.y - body.height,
        );
        source_mul_add(dy, dy, dx * dx)
    };
    let owner_distance = distance(owner.body);
    for other in items {
        if parent == Some(other.node) {
            if !(room.x >= other.body.x
                && room.y >= other.body.y
                && room.right() <= other.body.right()
                && room.bottom() <= other.body.bottom())
            {
                return false;
            }
        } else if owner.node != other.node
            && (boxes_overlap(room, other.body, 0.0) || distance(other.body) <= owner_distance)
        {
            return false;
        }
        if other
            .icon
            .is_some_and(|icon| boxes_overlap(room, icon, 0.0))
            || owner.node != other.node
                && other
                    .caption
                    .is_some_and(|caption| boxes_overlap(room, caption, 0.0))
        {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Default)]
struct PixelBox {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl PixelBox {
    fn from_box(body: Box) -> Self {
        let x = body.x as i64;
        let y = body.y as i64;
        let right = x.wrapping_add(body.width as i64);
        let bottom = y.wrapping_add(body.height as i64);
        Self {
            left: x.min(right),
            top: y.min(bottom),
            right: x.max(right),
            bottom: y.max(bottom),
        }
    }

    fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn covers(self, other: Self) -> bool {
        other.is_empty()
            || self.left <= other.left
                && self.top <= other.top
                && self.right >= other.right
                && self.bottom >= other.bottom
    }
}
