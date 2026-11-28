// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/brandes_kopf.go and internal/layoutgraph/node.go.

use super::{Body, Error, GraphArena, PlacementGraph, RankSlot, ViewId, WorkGuard, step};
use crate::Point;
use crate::layout_graph::source_hierarchy::placement::rows::frames;
use crate::placement::fixed_bounding_box_values;

const SIBLING_SPACING: f64 = 60.0;
const DUMMY_SPACING: f64 = 50.0;

impl PlacementGraph {
    pub(super) fn fit_sibling_frames(
        &mut self,
        arena: &mut GraphArena,
        view: ViewId,
        row: &[RankSlot],
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut has_container = false;
        for &slot in row {
            step(work)?;
            if self.items[slot].is_container {
                has_container = true;
                let children = self.items[slot].children.clone();
                self.fit_sibling_frames(arena, view, &children, work)?;
                let Body::Node(node) = self.items[slot].body else {
                    return Err(Error::InvalidGraph);
                };
                wrap_children(arena, view, node)?;
            }
        }
        if !has_container || row.len() < 2 {
            return Ok(());
        }

        let mut shifts = vec![0.0; row.len()];
        for index in 1..row.len() {
            step(work)?;
            let previous = row[index - 1];
            let current = row[index];
            let gap = if self.is_dummy(previous) || self.is_dummy(current) {
                DUMMY_SPACING
            } else {
                SIBLING_SPACING
            };
            let previous_x = self.position(arena, previous).ok_or(Error::InvalidGraph)?.x;
            let current_x = self.position(arena, current).ok_or(Error::InvalidGraph)?.x;
            let minimum = previous_x + shifts[index - 1] + self.body_size(arena, previous)[0] + gap;
            shifts[index] = 0.0_f64.max((minimum - current_x).ceil());
        }
        let center_shift = (shifts[row.len() - 1] / 2.0).round();
        for (&slot, shift) in row.iter().zip(shifts) {
            let dx = shift - center_shift;
            if dx != 0.0 {
                self.translate_subtree(arena, slot, dx, work)?;
            }
        }
        Ok(())
    }

    fn translate_subtree(
        &mut self,
        arena: &mut GraphArena,
        root: RankSlot,
        dx: f64,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut pending = vec![root];
        while let Some(slot) = pending.pop() {
            step(work)?;
            let mut position = self.position(arena, slot).ok_or(Error::InvalidGraph)?;
            position.x += dx;
            self.set_position(arena, slot, position)?;
            pending.extend(self.items[slot].children.iter().rev().copied());
        }
        Ok(())
    }
}

fn wrap_children(arena: &mut GraphArena, view: ViewId, frame: usize) -> Result<(), Error> {
    if !arena.node_state[frame].is_container {
        return Ok(());
    }
    let children = arena
        .containers(view)
        .get(&Some(frame))
        .ok_or(Error::InvalidGraph)?;
    let padding = frames::container_padding(arena, view, frame, false);
    let (mut min, mut max) =
        fixed_bounding_box_values(children, |child| frames::measure_node(arena, view, child))
            .map_err(|error| error.into_layout_error())?;
    expand_for_labels(arena, frame, children, &mut min, &mut max)?;
    let [width, height] =
        frames::fitted_dimensions(arena, frame, [max.x - min.x, max.y - min.y], padding);
    let node = &mut arena.ordered_graph.nodes[frame];
    node.width = width;
    node.height = height;
    let inner = frames::inside(arena, frame, padding)?;
    let position = arena.node_state[frame]
        .top_left
        .as_mut()
        .ok_or(Error::InvalidGraph)?;
    position.x += min.x - inner.x;
    position.y += min.y - inner.y;
    Ok(())
}

fn expand_for_labels(
    arena: &GraphArena,
    frame: usize,
    children: &[usize],
    min: &mut Point,
    max: &mut Point,
) -> Result<(), Error> {
    let body = &arena.ordered_graph.nodes[frame];
    let automatic = frames::is_rectangular(arena, frame)
        && body.fixed_top_left.is_none()
        && body.desired_width.is_none()
        && body.desired_height.is_none()
        && children
            .iter()
            .filter(|&&child| {
                let node = &arena.ordered_graph.nodes[child];
                let decor = node.packing_decoration;
                decor.icon_position.is_some()
                    && decor.icon_position_fixed
                    && !decor.label_position_fixed
                    && node
                        .label
                        .as_ref()
                        .is_some_and(|label| label.width > node.width)
            })
            .take(2)
            .count()
            == 1;
    for &child in children {
        let body = &arena.ordered_graph.nodes[child];
        let point = arena.node_state[child]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let Some(label) = &body.label else {
            continue;
        };
        let decor = body.packing_decoration;
        let fixed_outside = decor.label_position_fixed
            && decor
                .label_position
                .is_some_and(|position| position.outside());
        if label.width > body.width
            && (automatic || !fixed_outside)
            && (point.x == min.x || point.x + body.width == max.x)
        {
            let shift = body.width / 2.0 - label.width / 2.0;
            min.x = min.x.min((point.x + shift).floor());
            max.x = max.x.max((point.x + body.width - shift).ceil());
        }
    }
    Ok(())
}
