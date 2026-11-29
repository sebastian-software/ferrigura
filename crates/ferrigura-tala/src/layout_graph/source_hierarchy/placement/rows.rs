// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/placement.go.

use super::super::super::{Direction, Shape};
use super::crossing::CrossingScratch;
use super::{Body, PlacementGraph, RankSlot};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::placement::{BoundsNode, bounding_box_values};
use crate::{Error, Point};

pub(super) mod frames;

const SIBLING_SPACING: f64 = 60.0;
const CROSSING_SPACING: f64 = 50.0;
const PARENT_SPACING: f64 = 300.0;
pub(super) const MIN_PORT_CLEARANCE: f64 = 20.0;
const CONNECTED_NODE_GAP: f64 = 60.0;

impl PlacementGraph {
    pub(super) fn place_rank_rows(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        horizontal: bool,
        compact: bool,
    ) -> Result<(), Error> {
        let mut offset_y = 0.0;
        let mut crossings = CrossingScratch::default();
        for level in 0..self.levels.len() {
            let row = self.levels.get(&level).ok_or(Error::InvalidGraph)?.clone();
            let mut height = 0.0_f64;
            let mut offset_x = 0.0;
            for &slot in &row {
                self.set_position(
                    arena,
                    slot,
                    Point {
                        x: offset_x,
                        y: offset_y,
                    },
                )?;
                match self.items[slot].body {
                    Body::Node(node) => {
                        self.place_descendants(arena, view, slot)?;
                        let body = &arena.ordered_graph.nodes[node];
                        height = height.max(body.height);
                        offset_x += body.width.ceil() + SIBLING_SPACING;
                    }
                    Body::Chain(_) => offset_x += SIBLING_SPACING,
                    Body::TableColumn => return Err(Error::InvalidGraph),
                }
            }
            let gap = self.gap_to_next_rank(arena, &row, horizontal, compact, &mut crossings)?;
            offset_y += (height + gap + 2.0 * MIN_PORT_CLEARANCE).ceil();

            let (top_left, bottom_right) =
                bounding_box_values(&row, |slot| self.measure(arena, view, slot))
                    .map_err(|error| error.into_layout_error())?;
            let center = (top_left.y + (bottom_right.y - top_left.y) / 2.0).ceil();
            for slot in row {
                let mut point = self.position(arena, slot).ok_or(Error::InvalidGraph)?;
                let height = self.body_size(arena, slot)[1];
                point.y += (center - (point.y + height / 2.0)).ceil();
                self.set_position(arena, slot, point)?;
            }
        }
        Ok(())
    }

    fn place_descendants(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        slot: RankSlot,
    ) -> Result<(), Error> {
        if !self.items[slot].is_container {
            return Ok(());
        }
        let Body::Node(node) = self.items[slot].body else {
            return Err(Error::InvalidGraph);
        };
        let padding = frames::container_padding(arena, view, node, true);
        let origin = frames::inside(arena, node, padding)?;
        let mut x = origin.x;
        for index in 0..self.items[slot].children.len() {
            let child = self.items[slot].children[index];
            self.set_position(arena, child, Point { x, y: origin.y })?;
            self.place_descendants(arena, view, child)?;
            x += self.body_size(arena, child)[0].ceil() + SIBLING_SPACING;
        }
        let children = arena
            .containers(view)
            .get(&Some(node))
            .ok_or(Error::InvalidGraph)?;
        let (min, max) =
            bounding_box_values(children, |child| frames::measure_node(arena, view, child))
                .map_err(|error| error.into_layout_error())?;
        let [width, height] =
            frames::fitted_dimensions(arena, node, [max.x - min.x, max.y - min.y], padding);
        let body = &mut arena.ordered_graph.nodes[node];
        body.width = width;
        body.height = height;
        Ok(())
    }

    fn gap_to_next_rank(
        &self,
        arena: &GraphArena,
        row: &[RankSlot],
        horizontal: bool,
        compact: bool,
        scratch: &mut CrossingScratch,
    ) -> Result<f64, Error> {
        scratch.collect(self, row, false, true);
        let crossings_distance = scratch.crossings()? as f64 * CROSSING_SPACING;

        let mut next_edges = 0;
        let mut max_label_size = 0.0_f64;
        self.visit_descendants(row, false, &mut |slot| {
            let item = &self.items[slot];
            let Body::Node(node) = item.body else {
                return;
            };
            for &edge in &arena.ordered_graph.nodes[node].incident_edges {
                let edge = &arena.ordered_graph.edges[edge];
                if edge.label.is_none() && !compact {
                    continue;
                }
                let adjacent = if edge.from == node {
                    edge.to
                } else {
                    edge.from
                };
                let level = arena.node_state[adjacent].hierarchy.map(|id| {
                    arena.hierarchy_records[id.0]
                        .levels
                        .get(&adjacent)
                        .copied()
                        .unwrap_or(0)
                });
                if level != Some(item.level + 1) {
                    continue;
                }
                next_edges += 1;
                if let Some(label) = &edge.label {
                    max_label_size = max_label_size.max(if horizontal {
                        label.width
                    } else {
                        label.height
                    });
                }
            }
        });
        if compact && scratch.segment_count() == 1 && next_edges == 1 && max_label_size == 0.0 {
            return Ok(CONNECTED_NODE_GAP - 2.0 * MIN_PORT_CLEARANCE);
        }
        Ok(crossings_distance
            .min(PARENT_SPACING)
            .max(max_label_size + CROSSING_SPACING)
            .round())
    }

    pub(super) fn position(&self, arena: &GraphArena, slot: RankSlot) -> Option<Point> {
        match self.items[slot].body {
            Body::Node(node) => arena.node_state[node].top_left,
            _ => self.items[slot].dummy_position,
        }
    }

    pub(super) fn set_position(
        &mut self,
        arena: &mut GraphArena,
        slot: RankSlot,
        position: Point,
    ) -> Result<(), Error> {
        match self.items[slot].body {
            Body::Node(node) => arena.node_state[node].top_left = Some(position),
            Body::Chain(_) => self.items[slot].dummy_position = Some(position),
            Body::TableColumn => return Err(Error::InvalidGraph),
        }
        Ok(())
    }

    pub(super) fn body_size(&self, arena: &GraphArena, slot: RankSlot) -> [f64; 2] {
        match self.items[slot].body {
            Body::Node(node) => {
                let body = &arena.ordered_graph.nodes[node];
                [body.width, body.height]
            }
            _ => [1.0, 1.0],
        }
    }

    fn measure(&self, arena: &GraphArena, view: ViewId, slot: RankSlot) -> Option<BoundsNode> {
        let body = match self.items[slot].body {
            Body::Node(node) => frames::measure_node(arena, view, node)?,
            Body::TableColumn => return None,
            Body::Chain(_) => BoundsNode {
                top_left: self.items[slot].dummy_position,
                width: 1.0,
                height: 1.0,
                shape: Shape::Square,
                owner: None,
                fixed_origin: None,
                loop_extents: Default::default(),
                label_size: None,
                decoration: Default::default(),
                only_child: false,
            },
        };
        Some(body)
    }
}

pub(super) fn direction(arena: &GraphArena, view: ViewId) -> Option<Direction> {
    let &first = arena.view(view).nodes.first()?;
    arena
        .directions(view)
        .get(&arena.owning_container(first))
        .copied()
}

pub(super) fn is_horizontal(arena: &GraphArena, view: ViewId) -> bool {
    matches!(
        direction(arena, view),
        Some(Direction::Left | Direction::Right)
    ) || arena
        .view(view)
        .nodes
        .iter()
        .any(|&node| arena.ordered_graph.nodes[node].shape == Shape::Table)
}

pub(super) fn transpose(arena: &mut GraphArena, view: ViewId) {
    let mut queue = arena.view(view).nodes.clone();
    for index in 0.. {
        let Some(&slot) = queue.get(index) else {
            break;
        };
        if arena.node_state[slot].is_container
            && let Some(children) = arena.containers(view).get(&Some(slot))
        {
            queue.extend_from_slice(children);
        }
        let body = &mut arena.ordered_graph.nodes[slot];
        std::mem::swap(&mut body.width, &mut body.height);
        std::mem::swap(&mut body.desired_width, &mut body.desired_height);
        let state = &mut arena.node_state[slot];
        if let Some(point) = &mut state.top_left {
            std::mem::swap(&mut point.x, &mut point.y);
        }
        state.padding.swap(0, 1);
        state.padding.swap(2, 3);
        state.margin.swap(0, 1);
        state.margin.swap(2, 3);
        if let Some(label) = &mut body.label {
            std::mem::swap(&mut label.width, &mut label.height);
        }
        body.packing_decoration.label_position = body
            .packing_decoration
            .label_position
            .map(|p| p.transposed());
        body.packing_decoration.icon_position = body
            .packing_decoration
            .icon_position
            .map(|p| p.transposed());
    }
}
