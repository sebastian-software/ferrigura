// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/score.go.

use std::{cmp::Ordering, sync::Arc};

use super::super::{cluster_optimization::source_mul_add, decorations::outside_position};
use super::{Error, GraphArena, NODE_GAP, ViewId, WorkGuard, finish, step};
use crate::geometry::Box;
use crate::label_geometry::CaptionPosition;
use crate::layout_graph::bounds::painted_outside_icon_size;
use crate::layout_graph::geometry::{boxes_overlap, go_max};
use crate::node_shape::{D2ShapeKind, PortShape};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct PackingScore {
    pub(super) decoration_body_overlaps: usize,
    pub(super) decoration_pairs: usize,
    pub(super) excess_area: f64,
    pub(super) footprint: f64,
}

impl PackingScore {
    pub(super) const WORST: Self = Self {
        decoration_body_overlaps: usize::MAX,
        decoration_pairs: usize::MAX,
        excess_area: f64::INFINITY,
        footprint: f64::INFINITY,
    };

    pub(super) fn compare(self, other: Self) -> Ordering {
        self.decoration_body_overlaps
            .cmp(&other.decoration_body_overlaps)
            .then_with(|| self.decoration_pairs.cmp(&other.decoration_pairs))
            .then_with(|| compare_float(self.excess_area, other.excess_area))
            .then_with(|| compare_float(self.footprint, other.footprint))
    }

    pub(super) fn usable(self) -> bool {
        self.footprint < f64::INFINITY && self.excess_area < f64::INFINITY
    }
}

fn compare_float(value: f64, other: f64) -> Ordering {
    value
        .partial_cmp(&other)
        .unwrap_or_else(|| other.is_nan().cmp(&value.is_nan()))
}

#[derive(Default)]
pub(super) struct PackingFrame {
    canvas_bounds: bool,
    decorated_canvas: bool,
    horizontal: bool,
    desired: f64,
    reserved: f64,
    grid: [f64; 2],
    decorations: DecorationComparisons,
}

impl PackingFrame {
    pub(super) fn new(
        arena: &GraphArena,
        view: ViewId,
        root: Option<usize>,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, Error> {
        let mut frame = Self {
            canvas_bounds: root.is_none(),
            decorated_canvas: root.is_none() && arena.view(view).edges.is_empty(),
            ..Self::default()
        };
        if frame.decorated_canvas {
            let mut unplaced = 0;
            for &child in children {
                step(work)?;
                let node = &arena.ordered_graph.nodes[child];
                let decoration = node.packing_decoration;
                if node.label.as_ref().is_some_and(|label| {
                    !decoration.label_position_fixed
                        && (label.width > node.width || label.height > node.height)
                }) {
                    unplaced += 1;
                    if unplaced > 1
                        || decoration.icon_position_fixed
                            && arena.icon_position(child).is_some_and(outside_position)
                            && arena.source_shape_kind(child) != D2ShapeKind::Image
                    {
                        frame.decorated_canvas = false;
                        break;
                    }
                }
            }
        }

        for &child in children {
            step(work)?;
            let body = &arena.ordered_graph.nodes[child];
            let outside_caption = arena.label_position(child).is_some_and(outside_position);
            if frame.canvas_bounds
                && (!plain_tile(arena, child)
                    || body.label.as_ref().is_some_and(|label| {
                        outside_caption || label.width > body.width || label.height > body.height
                    }))
            {
                frame.canvas_bounds = false;
            }
            if outside_caption
                && body.packing_decoration.label_position_fixed
                && frame.can_compare_decorations(arena, child)
            {
                let group = Arc::new(frame.decoration_group(arena, children, root, work)?);
                frame.decorations.first = Arc::clone(&group);
                frame.decorations.second = group;
                break;
            }
        }

        if let Some(root) = root {
            frame.set_requested_axes(arena, root, children, work)?;
        }
        Ok(frame)
    }

    fn set_requested_axes(
        &mut self,
        arena: &GraphArena,
        root: usize,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let node = &arena.ordered_graph.nodes[root];
        let requested = [node.desired_width, node.desired_height];
        let both = requested.iter().all(Option::is_some);
        if requested == [None, None] {
            return Ok(());
        }
        if !both {
            self.horizontal = requested[0].is_some();
            self.desired = requested[0].or(requested[1]).expect("one requested axis");
        }
        let Some(view) = arena.node_state[root]
            .graph
            .filter(|_| arena.source_shape_kind(root).is_rectangular() && children.len() >= 2)
        else {
            return Ok(());
        };

        let mut needed = (children.len() - 1) as f64 * NODE_GAP;
        let first = &arena.ordered_graph.nodes[children[0]];
        for &child in children {
            step(work)?;
            let body = &arena.ordered_graph.nodes[child];
            if !plain_tile(arena, child)
                || body.fixed_top_left.is_some()
                || arena.label_position(child).is_some_and(outside_position)
                || both && [body.width, body.height] != [first.width, first.height]
            {
                return Ok(());
            }
            needed += if self.horizontal {
                body.width
            } else {
                body.height
            };
        }

        let [top, right, bottom, left] = arena.container_padding(view, Some(root), false);
        if let [Some(width), Some(height)] = requested {
            let [width, height] = [width - left - right, height - top - bottom];
            let columns = ((width + NODE_GAP) / (first.width + NODE_GAP)).floor();
            let rows = ((height + NODE_GAP) / (first.height + NODE_GAP)).floor();
            if columns >= 1.0 && rows >= 1.0 && columns * rows >= children.len() as f64 {
                self.grid = [width, height];
            }
        } else {
            let available = if self.horizontal {
                self.desired - left - right
            } else {
                self.desired - top - bottom
            };
            if needed <= available {
                self.reserved = available;
            }
        }
        Ok(())
    }

    pub(super) fn for_candidates(
        &self,
        arena: &GraphArena,
        packed: &[usize],
        moving: &[usize],
        root: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, Error> {
        let decorations = if self.decorations.first.decorations.is_empty() {
            self.decorations.clone()
        } else {
            DecorationComparisons {
                first: Arc::new(self.decoration_group(arena, packed, root, work)?),
                second: Arc::new(self.decoration_group(arena, moving, root, work)?),
                split: true,
            }
        };
        Ok(Self {
            canvas_bounds: self.canvas_bounds,
            decorated_canvas: self.decorated_canvas,
            horizontal: self.horizontal,
            desired: self.desired,
            reserved: self.reserved,
            grid: self.grid,
            decorations,
        })
    }

    pub(super) fn score(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<PackingScore, Error> {
        let [min, max] = arena.packing_bounds(nodes, !self.canvas_bounds, work)?;
        let [mut width, mut height] = [max.x - min.x, max.y - min.y];
        let [grid_width, grid_height] = self.grid;
        let excess_area = if grid_width > 0.0 {
            source_mul_add(
                -grid_width,
                grid_height,
                go_max(width, grid_width) * go_max(height, grid_height),
            )
        } else {
            0.0
        };
        let extent = if self.horizontal {
            &mut width
        } else {
            &mut height
        };
        let mut shortfall = 0.0;
        if self.reserved > 0.0 {
            *extent = go_max(*extent, self.reserved);
        } else if self.desired > 0.0 {
            shortfall = go_max(0.0, self.desired - *extent);
        }
        let difference = width - height;
        let footprint = source_mul_add(
            shortfall * shortfall,
            0.5,
            source_mul_add(difference * difference, 0.5, width * height),
        );
        let decoration_body_overlaps = self.decorations.count_body_contacts(arena, work)?;
        let decoration_pairs = self.decorations.count_pair_contacts(arena, work)?;
        finish(work)?;
        Ok(PackingScore {
            decoration_body_overlaps,
            decoration_pairs,
            excess_area,
            footprint,
        })
    }

    fn can_compare_decorations(&self, arena: &GraphArena, slot: usize) -> bool {
        caption_tile(arena, slot)
            && (self.decorated_canvas
                || arena.icon_position(slot).is_none() && arena.node_state[slot].nears.is_empty())
    }

    fn decoration_group(
        &self,
        arena: &GraphArena,
        nodes: &[usize],
        root: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<DecorationGroup, Error> {
        let mut group = DecorationGroup::default();
        for &slot in nodes {
            step(work)?;
            let node = &arena.ordered_graph.nodes[slot];
            if node.parent != root || !self.can_compare_decorations(arena, slot) {
                continue;
            }
            group.bodies.push(slot);
            let body = arena.packing_body(slot)?;
            let mut add = |position: CaptionPosition, width, height| {
                let mut offset = position.bounds(body, PortShape::Square, width, height);
                offset.x -= body.x;
                offset.y -= body.y;
                group.decorations.push(Decoration {
                    owner: slot,
                    offset,
                });
            };
            let decoration = node.packing_decoration;
            if decoration.label_position_fixed
                && let (Some(label), Some(position)) = (&node.label, decoration.label_position)
                && position.outside()
            {
                add(position, label.width, label.height);
            }
            if decoration.icon_position_fixed
                && let Some(position) = decoration.icon_position
                && position.outside()
                && arena.source_shape_kind(slot) != D2ShapeKind::Image
            {
                let size = painted_outside_icon_size(body.width, body.height);
                add(position, size, size);
            }
        }
        Ok(group)
    }
}

fn caption_tile(arena: &GraphArena, slot: usize) -> bool {
    let state = &arena.node_state[slot];
    let body = &arena.ordered_graph.nodes[slot];
    !state.is_container
        && body.incident_edges.is_empty()
        && state.hierarchy.is_none()
        && state.cluster.is_none()
        && state.sequence.is_none()
        && !state.invisible
        && !body.packing_decoration.is_3d
        && !body.packing_decoration.is_multiple
        && arena.source_shape_kind(slot).is_rectangular()
}

fn plain_tile(arena: &GraphArena, slot: usize) -> bool {
    arena.icon_position(slot).is_none()
        && arena.node_state[slot].nears.is_empty()
        && caption_tile(arena, slot)
}

#[derive(Clone, Default)]
struct DecorationComparisons {
    first: Arc<DecorationGroup>,
    second: Arc<DecorationGroup>,
    split: bool,
}

impl DecorationComparisons {
    fn count_body_contacts(
        &self,
        arena: &GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<usize, Error> {
        let mut count = self.first.count_body_contacts(&self.second, arena, work)?;
        if self.split {
            count += self.second.count_body_contacts(&self.first, arena, work)?;
        }
        Ok(count)
    }

    fn count_pair_contacts(
        &self,
        arena: &GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        for (index, &owner) in self.first.decorations.iter().enumerate() {
            step(work)?;
            let caption = owner.placed(arena)?;
            let start = if self.split { 0 } else { index + 1 };
            for &other in &self.second.decorations[start..] {
                step(work)?;
                if owner.owner != other.owner && boxes_overlap(caption, other.placed(arena)?, 0.0) {
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}

#[derive(Default)]
struct DecorationGroup {
    bodies: Vec<usize>,
    decorations: Vec<Decoration>,
}

impl DecorationGroup {
    fn count_body_contacts(
        &self,
        others: &Self,
        arena: &GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        for &owner in &self.decorations {
            step(work)?;
            let caption = owner.placed(arena)?;
            for &body in &others.bodies {
                step(work)?;
                if owner.owner != body && boxes_overlap(caption, arena.packing_body(body)?, 0.0) {
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}

#[derive(Clone, Copy)]
struct Decoration {
    owner: usize,
    offset: Box,
}

impl Decoration {
    fn placed(self, arena: &GraphArena) -> Result<Box, Error> {
        let origin = arena.node_state[self.owner]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        Ok(Box {
            x: origin.x + self.offset.x,
            y: origin.y + self.offset.y,
            ..self.offset
        })
    }
}
