// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{pinned_near,pinned_frame,decoration_clearance}.go.

use crate::geometry::source_mul_add;

use serde::Deserialize;

use super::{GraphArena, ViewId};
use crate::{
    Point,
    geometry::Box,
    label_geometry::PADDING,
    layout_graph::{
        Direction,
        geometry::NODE_GAP,
        geometry::{boxes_overlap, go_max, go_min, interval_gap},
    },
    ovg_seed::D2ShapeKind,
};

mod decoration_clearance;
#[cfg(test)]
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
mod step_connectors;

const INSIDE_TOP_CENTER: i8 = 14;
const INSIDE_MIDDLE_CENTER: i8 = 17;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourcePolishAuthored {
    pub(crate) nodes: Vec<SourcePolishNode>,
    pub(crate) edges: Vec<SourcePolishEdge>,
    pub(crate) direction: Option<Direction>,
    pub(crate) outer_container_double_border: bool,
    #[serde(default)]
    pub(crate) step_connections_blocked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourcePolishNode {
    pub(crate) id: i64,
    pub(crate) near: bool,
    pub(crate) rectangle: bool,
    pub(crate) direction: Option<Direction>,
    pub(crate) has_icon: bool,
    pub(crate) decorated: bool,
    pub(crate) partial_pin: bool,
    #[serde(default)]
    pub(crate) pinned: bool,
    #[serde(default)]
    pub(crate) icon_style: bool,
    #[serde(default)]
    pub(crate) nonplain_caption: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourcePolishEdge {
    pub(crate) source_arrow: bool,
    pub(crate) target_arrow: bool,
    pub(crate) has_style: bool,
}

impl SourcePolishAuthored {
    pub(crate) fn from_measured(graph: &GraphArena) -> Self {
        Self {
            nodes: graph
                .ordered_graph
                .nodes
                .iter()
                .enumerate()
                .map(|(slot, node)| SourcePolishNode {
                    id: node.id,
                    near: false,
                    rectangle: graph.source_shape_kind(slot) == D2ShapeKind::Square,
                    direction: node.direction,
                    has_icon: graph.icon_position(slot).is_some(),
                    decorated: node.packing_decoration.is_3d || node.packing_decoration.is_multiple,
                    partial_pin: false,
                    pinned: node.fixed_top_left.is_some(),
                    icon_style: false,
                    nonplain_caption: node.label.as_ref().is_some_and(|label| {
                        !decoration_clearance::plain_caption_spacing(&label.text)
                    }),
                })
                .collect(),
            edges: graph
                .ordered_graph
                .edges
                .iter()
                .map(|edge| SourcePolishEdge {
                    source_arrow: edge.source_arrow,
                    target_arrow: edge.target_arrow,
                    has_style: false,
                })
                .collect(),
            direction: graph.ordered_graph.direction,
            outer_container_double_border: false,
            step_connections_blocked: graph.ordered_graph.edges.iter().enumerate().any(
                |(slot, edge)| {
                    edge.source_arrow == edge.target_arrow
                        || edge
                            .label
                            .as_ref()
                            .is_some_and(|label| !label.text.is_empty())
                        || graph
                            .edge_route_metadata
                            .get(&slot)
                            .is_some_and(|metadata| {
                                let appearance = &metadata.appearance;
                                metadata.endpoint_text.iter().any(Option::is_some)
                                    || appearance.opacity.is_some()
                                    || appearance.stroke.is_some()
                                    || appearance.stroke_dash.is_some()
                                    || appearance.animated.is_some()
                                    || appearance
                                        .stroke_width
                                        .as_deref()
                                        .is_some_and(|width| width != "2")
                            })
                },
            ),
        }
    }
}

impl GraphArena {
    pub(crate) fn tighten_source_pinned_near(
        &mut self,
        view: ViewId,
        source: &SourcePolishAuthored,
    ) {
        const MAX_TILES: usize = 16;
        let graph = self.view(view);
        let root_nodes = &graph.nodes;
        if graph.is_root_hierarchy
            || !source.edges.is_empty()
            || !graph.edges.is_empty()
            || !(3..=MAX_TILES).contains(&root_nodes.len())
            || source.nodes.len() != root_nodes.len()
            || self.containers(view).get(&None).map_or(0, Vec::len) != root_nodes.len()
        {
            return;
        }
        let mut attached = None;
        for node in &source.nodes {
            if node.near && attached.replace(node.id).is_some() {
                return;
            }
            if node.has_icon || node.decorated || node.partial_pin {
                return;
            }
        }
        let Some(attached) = attached else {
            return;
        };
        let mut pin = None;
        let mut tile = None;
        let mut bodies = Vec::with_capacity(root_nodes.len());
        for &node in root_nodes {
            let record = &self.ordered_graph.nodes[node];
            let state = &self.node_state[node];
            let Some(body) = self.node_box(node).ok().flatten() else {
                return;
            };
            if self.source_shape_kind(node) != D2ShapeKind::Square
                || record.packing_decoration.is_3d
                || record.packing_decoration.is_multiple
                || state.invisible
                || record.label.as_ref().is_some_and(|label| {
                    self.label_position(node) != Some(INSIDE_MIDDLE_CENTER)
                        || label.width > body.width
                        || label.height > body.height
                })
                || ![body.x, body.y, body.width, body.height]
                    .into_iter()
                    .all(integral)
            {
                return;
            }
            if record.fixed_top_left.is_some() && pin.replace((node, body)).is_some() {
                return;
            }
            if record.id == attached {
                tile = Some((node, body));
            }
            bodies.push((node, body));
        }
        let (Some((pin, pin_body)), Some((tile, tile_body))) = (pin, tile) else {
            return;
        };
        if pin == tile || !self.node_state[tile].nears.contains(&pin) {
            return;
        }
        let gap = box_distance(tile_body, pin_body);
        if gap <= NODE_GAP {
            return;
        }
        let others = || {
            bodies
                .iter()
                .filter(|&&(node, _)| node != pin && node != tile)
                .map(|&(_, body)| body)
        };
        let closest = others()
            .map(|body| box_distance(body, pin_body))
            .fold(f64::INFINITY, go_min);
        if closest >= gap || closest < NODE_GAP {
            return;
        }
        let mut position = Point {
            x: tile_body.x,
            y: tile_body.y,
        };
        let dx = go_max(
            pin_body.x - position.x - tile_body.width,
            position.x - pin_body.x - pin_body.width,
        );
        let dy = go_max(
            pin_body.y - position.y - tile_body.height,
            position.y - pin_body.y - pin_body.height,
        );
        if dx > 0.0 && dy < 0.0 {
            position.x += (gap - NODE_GAP).copysign(pin_body.x - position.x);
        } else if dy > 0.0 && dx < 0.0 {
            position.y += (gap - NODE_GAP).copysign(pin_body.y - position.y);
        } else {
            return;
        }
        let swept = Box {
            x: go_min(position.x, tile_body.x),
            y: go_min(position.y, tile_body.y),
            width: tile_body.width + (position.x - tile_body.x).abs(),
            height: tile_body.height + (position.y - tile_body.y).abs(),
        };
        let aligned = |a: f64, width: f64, b: f64, other_width: f64| {
            a == b || a + width / 2.0 == b + other_width / 2.0 || a + width == b + other_width
        };
        for body in others() {
            if box_distance(swept, body) < NODE_GAP
                || position.x != tile_body.x
                    && aligned(tile_body.x, tile_body.width, body.x, body.width)
                || position.y != tile_body.y
                    && aligned(tile_body.y, tile_body.height, body.y, body.height)
            {
                return;
            }
        }
        self.replace_polished_origin(tile, position);
    }

    pub(crate) fn clear_source_pinned_frame_neighbor(
        &mut self,
        view: ViewId,
        source: &SourcePolishAuthored,
    ) {
        let graph = self.view(view);
        let Some([left_root, right_root]) = self.containers(view).get(&None).map(Vec::as_slice)
        else {
            return;
        };
        let [edge] = graph.edges.as_slice() else {
            return;
        };
        let [authored] = source.edges.as_slice() else {
            return;
        };
        if source.nodes.len() != 4
            || graph.nodes.len() != 4
            || graph.is_root_hierarchy
            || source.outer_container_double_border
        {
            return;
        }
        let edge = *edge;
        let route = &self.ordered_graph.edges[edge];
        let [a, b] = [route.from, route.to];
        let (a_record, b_record) = (&self.ordered_graph.nodes[a], &self.ordered_graph.nodes[b]);
        let Some(frame) = a_record.parent else {
            return;
        };
        let frame_record = &self.ordered_graph.nodes[frame];
        if a == b
            || b_record.parent != Some(frame)
            || frame_record.parent.is_some()
            || frame_record.fixed_top_left.is_none()
            || frame_record.desired_height != Some(frame_record.height)
            || frame_record.desired_width.is_some()
            || a_record.fixed_top_left.is_some()
            || b_record.fixed_top_left.is_some()
            || self.containers(view).get(&Some(frame)).map_or(0, Vec::len) != 2
        {
            return;
        }
        let Some([start, end]) = self.edge_routes.get(&edge).map(|points| points.as_slice()) else {
            return;
        };
        if authored.source_arrow
            || !authored.target_arrow
            || authored.has_style
            || self
                .sequence_edge_facts
                .get(&edge)
                .is_some_and(|facts| facts.keep_explicit)
            || route.label.is_some()
            || route.is_curve
        {
            return;
        }
        let neighbor = if *left_root == frame {
            *right_root
        } else {
            *left_root
        };
        let [
            Some(frame_body),
            Some(neighbor_body),
            Some(a_body),
            Some(b_body),
        ] = [frame, neighbor, a, b].map(|node| self.node_box(node).ok().flatten())
        else {
            return;
        };
        if self.ordered_graph.nodes[neighbor].fixed_top_left.is_none()
            || !boxes_overlap(frame_body, neighbor_body, 0.0)
        {
            return;
        }
        if source.nodes.iter().any(|node| {
            !node.rectangle
                || !down(node.direction)
                || node.near
                || node.has_icon
                || node.decorated
                || node.partial_pin
        }) || !down(source.direction)
        {
            return;
        }
        if graph.nodes.iter().any(|&node| {
            let state = &self.node_state[node];
            let record = &self.ordered_graph.nodes[node];
            self.source_shape_kind(node) != D2ShapeKind::Square
                || state.invisible
                || record.packing_decoration.is_3d
                || record.packing_decoration.is_multiple
                || state.sequence.is_some()
                || !integral(record.width)
                || !integral(record.height)
        }) {
            return;
        }
        if [a, b].into_iter().any(|node| {
            let record = &self.ordered_graph.nodes[node];
            record.label.as_ref().is_some_and(|label| {
                self.label_position(node) != Some(INSIDE_MIDDLE_CENTER)
                    || label.width + 2.0 * PADDING > record.width
                    || label.height + 2.0 * PADDING > record.height
            })
        }) {
            return;
        }
        if start.x != a_body.right()
            || start.y != a_body.y + a_body.height / 2.0
            || end.x != b_body.x
            || end.y != b_body.y + b_body.height / 2.0
            || start.y != end.y
            || end.x <= start.x
        {
            return;
        }
        let gap = end.x - start.x;
        let span = go_max(a_body.width, b_body.width);
        let width = frame_body.width - (b_body.right() - a_body.x) + span;
        let right = frame_body.x + width;
        if right + NODE_GAP > neighbor_body.x
            || self
                .rendered_polish_caption(neighbor)
                .is_some_and(|caption| right + NODE_GAP > caption.x)
        {
            return;
        }
        let (x, y) = (a_body.x + span / 2.0, go_min(a_body.y, b_body.y));
        let (ax, bx) = (x - a_body.width / 2.0, x - b_body.width / 2.0);
        if ![ax, bx, y, gap].into_iter().all(integral) {
            return;
        }
        let bottom = y + a_body.height + gap + b_body.height;
        if bottom + go_max(NODE_GAP, y - frame_body.y) > frame_body.bottom() {
            return;
        }
        if let Some(label) = &frame_record.label
            && (self.label_position(frame) != Some(INSIDE_TOP_CENTER)
                || label.width + 2.0 * NODE_GAP > width
                || self
                    .rendered_polish_caption(frame)
                    .is_some_and(|title| title.bottom() + PADDING > y))
        {
            return;
        }

        let by = y + a_body.height + gap;
        self.ordered_graph.nodes[frame].width = width;
        self.replace_polished_origin(a, Point { x: ax, y });
        self.replace_polished_origin(b, Point { x: bx, y: by });
        self.edge_routes.insert(
            edge,
            vec![
                Point {
                    x,
                    y: y + a_body.height,
                },
                Point { x, y: by },
            ],
        );
    }

    fn replace_polished_origin(&mut self, node: usize, position: Point) {
        let state = &mut self.node_state[node];
        state.top_left = Some(position);
        state.position_identity = state.position_identity.wrapping_add(1);
    }
}

fn down(direction: Option<Direction>) -> bool {
    direction.is_none() || direction == Some(Direction::Bottom)
}

fn integral(value: f64) -> bool {
    value == value.trunc()
}

fn box_distance(a: Box, b: Box) -> f64 {
    let dx = interval_gap([a.x, a.right()], [b.x, b.right()]);
    let dy = interval_gap([a.y, a.bottom()], [b.y, b.bottom()]);
    if dx == 0.0 {
        dy.abs()
    } else if dy == 0.0 {
        dx.abs()
    } else {
        source_mul_add(dy, dy, dx * dx).sqrt()
    }
}
