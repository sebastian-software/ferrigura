// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go.

use super::{GraphArena, ViewId, decorations::outside_position};
use crate::labeling::PADDING as LABEL_PADDING;
use crate::layout_graph::{
    Shape,
    geometry::{go_max, go_min},
};
use crate::ovg_seed::D2ShapeKind;
use crate::placement::{BoundsNode, fixed_bounding_box_values};
use crate::routing::LoopExtents;
use crate::{Error, Point};

impl GraphArena {
    /// Fits the frame to the contents view with the supplied top/right/bottom/left
    /// padding. Label expansion follows the frame node's current graph.
    pub(crate) fn fit_to_graph(
        &mut self,
        frame: usize,
        contents: ViewId,
        padding: [f64; 4],
    ) -> Result<(), Error> {
        let [min, max] = self.frame_fit_bounds(frame, &self.view(contents).nodes)?;
        let [width, height] =
            self.fitted_dimensions(frame, [max.x - min.x, max.y - min.y], padding);
        let node = &mut self.ordered_graph.nodes[frame];
        node.width = width;
        node.height = height;
        Ok(())
    }

    pub(crate) fn frame_fit_bounds(
        &self,
        frame: usize,
        contents: &[usize],
    ) -> Result<[Point; 2], Error> {
        let (mut min, mut max) = fixed_bounding_box_values(contents, |slot| self.bounds_node(slot))
            .map_err(|error| error.into_layout_error())?;
        self.expand_frame_for_labels(frame, &mut min, &mut max)?;
        Ok([min, max])
    }

    pub(crate) fn fitted_dimensions(
        &self,
        node: usize,
        [mut width, mut height]: [f64; 2],
        [top, right, bottom, left]: [f64; 4],
    ) -> [f64; 2] {
        let body = &self.ordered_graph.nodes[node];
        if let Some((label, position)) = body.label.as_ref().zip(self.label_position(node))
            && !outside_position(position)
        {
            if body.desired_width.is_none() {
                width = go_max(width, label.width - left - right + 4.0 * LABEL_PADDING);
            }
            if body.desired_height.is_none() {
                height = go_max(height, label.height - top - bottom + 4.0 * LABEL_PADDING);
            }
        }
        let shape = self.source_shape_kind(node);
        let [mut width, mut height] =
            shape.dimensions_to_fit([width, height], [left + right, top + bottom]);
        if let Some(desired_width) = body.desired_width {
            width = go_max(width, desired_width);
        }
        if let Some(desired_height) = body.desired_height {
            height = go_max(height, desired_height);
        }
        if shape.aspect_ratio_one() {
            [go_max(width, height); 2]
        } else {
            [width, height]
        }
    }

    pub(crate) fn bounds_node(&self, slot: usize) -> Option<BoundsNode> {
        let node = self.ordered_graph.nodes.get(slot)?;
        let state = &self.node_state[slot];
        let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
        let mut bounds = BoundsNode::from_layout(
            &self.ordered_graph,
            slot,
            state.top_left,
            [node.width, node.height],
            LoopExtents {
                left,
                top,
                right,
                bottom,
            },
        )?;
        bounds.owner = self.owning_container(slot);
        bounds.only_child = bounds.decoration.icon_position_fixed
            && state.graph.is_some_and(|owner| {
                self.containers(owner)
                    .get(&bounds.owner)
                    .is_some_and(|siblings| siblings.len() == 1)
            });
        let kind = self.source_shape_kind(slot);
        // The shared bounds policy uses the shape tag to determine the
        // modifier's vertical offset.
        if kind == D2ShapeKind::Hexagon {
            bounds.shape = Shape::Hexagon;
        } else if bounds.shape == Shape::Hexagon {
            bounds.shape = Shape::Square;
        }
        if kind == D2ShapeKind::Image {
            bounds.decoration.icon_position = None;
        }
        Some(bounds)
    }

    /// Extends the fixed bounds for a naturally centered overhanging caption.
    /// The running bounds are tested in authored child order.
    fn expand_frame_for_labels(
        &self,
        frame: usize,
        min: &mut Point,
        max: &mut Point,
    ) -> Result<(), Error> {
        let owner = self.node_state[frame].graph.ok_or(Error::InvalidGraph)?;
        let children = self
            .containers(owner)
            .get(&Some(frame))
            .map_or(&[][..], Vec::as_slice);
        let wide_automatic = self.needs_automatic_caption_room(frame, children);

        for &slot in children {
            let child = &self.ordered_graph.nodes[slot];
            let Some(label) = child.label.as_ref().filter(|label| {
                label.width > child.width
                    && (wide_automatic
                        || !(child.packing_decoration.label_position_fixed
                            && self.label_position(slot).is_some_and(outside_position)))
            }) else {
                continue;
            };
            let position = self.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
            if position.x == min.x || position.x + child.width == max.x {
                let inset = child.width / 2.0 - label.width / 2.0;
                min.x = go_min(min.x, (position.x + inset).floor());
                max.x = go_max(max.x, (position.x + child.width - inset).ceil());
            }
        }
        Ok(())
    }

    pub(super) fn needs_automatic_caption_room(&self, frame: usize, children: &[usize]) -> bool {
        let frame_node = &self.ordered_graph.nodes[frame];
        self.source_shape_kind(frame).is_rectangular()
            && frame_node.fixed_top_left.is_none()
            && frame_node.desired_width.is_none()
            && frame_node.desired_height.is_none()
            && children
                .iter()
                .filter(|&&slot| self.has_wide_caption_with_fixed_icon(slot))
                .take(2)
                .count()
                == 1
    }

    pub(super) fn has_wide_caption_with_fixed_icon(&self, slot: usize) -> bool {
        let node = &self.ordered_graph.nodes[slot];
        self.icon_position(slot).is_some()
            && self.source_shape_kind(slot) != D2ShapeKind::Image
            && node.packing_decoration.icon_position_fixed
            && !node.packing_decoration.label_position_fixed
            && node
                .label
                .as_ref()
                .is_some_and(|label| label.width > node.width)
    }
}
