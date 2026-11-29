// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node}.go.

use super::{GraphArena, MAX_ICON_SIZE, ViewId, decorations::outside_position};
use crate::geometry::Box;
use crate::label_geometry::{CaptionPosition, PADDING as LABEL_PADDING};
use crate::layout_graph::geometry::NODE_GAP;
use crate::layout_graph::geometry::{boxes_overlap, go_max, go_min};
use crate::node_shape::D2ShapeKind;

pub(super) const CONTAINER_PADDING: f64 = 60.0;
const ICON_PADDING: f64 = MAX_ICON_SIZE + 2.0 * LABEL_PADDING;

const LEFT: usize = 0;
const TOP: usize = 1;
const RIGHT: usize = 2;
const BOTTOM: usize = 3;

impl GraphArena {
    /// Insets in top, right, bottom, left order. The graph argument owns the
    /// direct children and siblings used by the Go padding policy.
    pub(crate) fn container_padding(
        &self,
        view: ViewId,
        container: Option<usize>,
        consider_children: bool,
    ) -> [f64; 4] {
        let mut spacing = [CONTAINER_PADDING; 4];
        let Some(container) = container else {
            return spacing;
        };
        let state = &self.node_state[container];
        let node = &self.ordered_graph.nodes[container];
        let shape = self.source_shape_kind(container);
        let circular = shape == D2ShapeKind::Circle;
        let mut padding = if circular {
            CONTAINER_PADDING / 4.0
        } else {
            CONTAINER_PADDING
        };
        if self.icon_position(container).is_some_and(|position| {
            shape != D2ShapeKind::Image
                && !(node.packing_decoration.icon_position_fixed && outside_position(position))
        }) {
            padding = ICON_PADDING;
        }

        if let Some((label, position)) = node.label.as_ref().zip(self.label_position(container))
            && !outside_position(position)
        {
            let width = label.width + 2.0 * LABEL_PADDING;
            let height = label.height + 2.0 * LABEL_PADDING;
            if let Some(side) = node
                .packing_decoration
                .label_position
                .and_then(CaptionPosition::container_padding_side)
            {
                let extent = if side % 2 == 0 { width } else { height };
                spacing[side] = go_max(spacing[side], extent);
            }
            reserve_label_extent(&mut spacing, [LEFT, RIGHT], width, node.width);
            reserve_label_extent(&mut spacing, [TOP, BOTTOM], height, node.height);
        }

        let containers = self.containers(view);
        let children = containers
            .get(&Some(container))
            .map_or(&[][..], Vec::as_slice);
        if consider_children {
            let mut children_margin = [0.0; 4];
            for &child in children {
                let child_node = &self.ordered_graph.nodes[child];
                if self.icon_position(child).is_some()
                    && self.source_shape_kind(child) != D2ShapeKind::Image
                    && !child_node.packing_decoration.icon_position_fixed
                {
                    padding = ICON_PADDING;
                }
                for (margin, child) in children_margin
                    .iter_mut()
                    .zip(self.node_state[child].margin)
                {
                    *margin = go_max(*margin, child);
                }
            }
            for ((inset, container_padding), children_margin) in
                spacing.iter_mut().zip(state.padding).zip(children_margin)
            {
                *inset = go_max(*inset, container_padding + children_margin);
            }
        }

        for (inset, own_padding) in spacing.iter_mut().zip(state.padding) {
            if circular {
                *inset /= 4.0;
            }
            *inset = go_max(*inset, go_max(own_padding, padding));
        }

        if let [child] = *children {
            if shape.is_rectangular()
                && self.icon_position(container).is_none()
                && node.packing_decoration.label_position_fixed
                && node
                    .packing_decoration
                    .label_position
                    .is_some_and(CaptionPosition::is_inside_center)
                && self.plain_rectangular_child(child)
                && !self.label_position(child).is_some_and(outside_position)
            {
                let siblings = containers
                    .get(&self.owning_container(container))
                    .is_some_and(|siblings| siblings.len() > 1);
                self.reserve_centered_title(container, child, &mut spacing, siblings);
            }

            self.fit_authored_gutters(container, child, &mut spacing);
        }

        [spacing[TOP], spacing[RIGHT], spacing[BOTTOM], spacing[LEFT]]
    }

    fn plain_rectangular_child(&self, child: usize) -> bool {
        let node = &self.ordered_graph.nodes[child];
        let decoration = node.packing_decoration;
        self.source_shape_kind(child).is_rectangular()
            && !self.node_state[child].is_container
            && node.fixed_top_left.is_none()
            && self.icon_position(child).is_none()
            && !decoration.is_3d
            && !decoration.is_multiple
    }

    fn reserve_centered_title(
        &self,
        container: usize,
        child: usize,
        spacing: &mut [f64; 4],
        siblings: bool,
    ) {
        let node = &self.ordered_graph.nodes[container];
        let title = node.label.as_ref().expect("centered container title");
        let child = &self.ordered_graph.nodes[child];
        let [left, top, right, bottom] = *spacing;
        let [width, height] = self.fitted_dimensions(
            container,
            [child.width, child.height],
            [top, right, bottom, left],
        );
        let title_box = Box {
            x: (width - title.width) / 2.0,
            y: (height - title.height) / 2.0,
            width: title.width,
            height: title.height,
        };
        let child_box = Box {
            x: left,
            y: top,
            width: child.width,
            height: child.height,
        };
        if boxes_overlap(title_box, child_box, 0.0) {
            let below_title = (title_box.y + title.height + LABEL_PADDING).ceil();
            if siblings && height - below_title - child.height >= LABEL_PADDING {
                spacing[TOP] = below_title;
                spacing[BOTTOM] = height - below_title - child.height;
            } else {
                spacing[TOP] = go_max(
                    child.height + bottom + title.height + 2.0 * LABEL_PADDING,
                    below_title,
                );
            }
        }
    }

    fn fit_authored_gutters(&self, container: usize, child: usize, spacing: &mut [f64; 4]) {
        let node = &self.ordered_graph.nodes[container];
        if node.desired_width.is_none() && node.desired_height.is_none() {
            return;
        }
        let shape = self.source_shape_kind(container);
        let child_node = &self.ordered_graph.nodes[child];
        if !shape.is_rectangular()
            || shape.aspect_ratio_one()
            || self.icon_position(container).is_some()
            || !node.incident_edges.is_empty()
            || !self.node_state[container].nears.is_empty()
            || self
                .label_position(container)
                .is_some_and(|position| !outside_position(position))
            || !self.plain_rectangular_child(child)
            || !child_node.incident_edges.is_empty()
            || !self.node_state[child].nears.is_empty()
            || child_node
                .label
                .as_ref()
                .zip(self.label_position(child))
                .is_some_and(|(label, position)| {
                    outside_position(position)
                        || border(position)
                        || label.width > child_node.width
                        || label.height > child_node.height
                })
        {
            return;
        }
        for ([first, second], desired, child) in [
            ([LEFT, RIGHT], node.desired_width, child_node.width),
            ([TOP, BOTTOM], node.desired_height, child_node.height),
        ] {
            if let Some(desired) = desired {
                let gap = go_max(NODE_GAP, ((desired - child) / 2.0).floor());
                spacing[first] = go_min(spacing[first], gap);
                spacing[second] = go_min(spacing[second], gap);
            }
        }
    }
}

fn reserve_label_extent(
    spacing: &mut [f64; 4],
    [first, second]: [usize; 2],
    extent: f64,
    actual: f64,
) {
    let required = extent + spacing[first] + spacing[second];
    if actual < required {
        let extra = ((required - actual) / 2.0).ceil();
        spacing[first] = go_max(spacing[first], extra);
        spacing[second] = go_max(spacing[second], extra);
    }
}

fn border(position: i8) -> bool {
    (22..=33).contains(&position)
}
