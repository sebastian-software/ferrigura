// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/geometry.go.

use super::{
    Direction, Error, PARENT_SPACING, Preprocessing, SIBLING_SPACING, TreeId, layout::Overhang,
};
use crate::{
    geometry::Box,
    label_geometry::PADDING,
    layout_graph::bounds::painted_outside_icon_size,
    layout_graph::geometry::{go_max, go_min},
    node_shape::{D2ShapeKind, PortShape},
};

const ARROW_CLEARANCE: f64 = 20.0;

struct AnnotatedSiblings {
    count: usize,
    first: Option<(bool, String, f64)>,
    narrowest: f64,
    widest: f64,
    max_body_width: f64,
    uniform: bool,
}

impl Default for AnnotatedSiblings {
    fn default() -> Self {
        Self {
            count: 0,
            first: None,
            narrowest: f64::INFINITY,
            widest: 0.0,
            max_body_width: 0.0,
            uniform: true,
        }
    }
}

impl Preprocessing<'_, '_, '_> {
    pub(super) fn spacing_to_children(
        &mut self,
        tree: TreeId,
        child_rank_height: f64,
    ) -> Result<(f64, f64), Error> {
        let children = self.tree(tree).children.len();
        let orientation = self.tree(tree).orientation;
        let horizontal = matches!(orientation, Some(Direction::Left | Direction::Right));
        let vertical = matches!(orientation, Some(Direction::Top | Direction::Bottom));
        let mut siblings = AnnotatedSiblings::default();
        let mut max_height = 0.0;
        let mut max_upright = 0.0;

        for index in 0..children {
            self.step()?;
            let child = self.tree(tree).children[index];
            let child_record = self.tree(child);
            let edge_slot = child_record.sentinel_edge.ok_or(Error::InvalidGraph)?;
            let edge = self
                .arena
                .ordered_graph
                .edges
                .get(edge_slot)
                .ok_or(Error::InvalidGraph)?;
            let facts = self
                .arena
                .edge_endpoint_labels
                .get(&edge_slot)
                .copied()
                .unwrap_or_default();
            let target = edge.to == child_record.node;
            let [width, height] = self.tree_dimensions(child);
            let authored = !edge.absolute_id.is_empty();
            max_height = go_max(max_height, edge.min_height);
            if vertical
                && children > 1
                && let Some([caption_width, caption_height]) = facts.size[usize::from(target)]
            {
                let authored_target = target != edge.reversed_for_layout;
                let arrow = self.arrowhead_to(edge_slot, child_record.node);
                let first = siblings
                    .first
                    .get_or_insert_with(|| (authored_target, arrow.to_owned(), caption_height));
                siblings.uniform = siblings.uniform
                    && authored_target == first.0
                    && arrow == first.1
                    && caption_height == first.2
                    && height == child_rank_height
                    && child_record.children.is_empty()
                    && facts.size[usize::from(!target)].is_none()
                    && edge.label.is_none()
                    && authored
                    && facts.stroke_width.is_none();
                siblings.narrowest = go_min(siblings.narrowest, caption_width);
                siblings.widest = go_max(siblings.widest, caption_width);
                siblings.max_body_width = go_max(siblings.max_body_width, width);
                siblings.count += 1;
            }

            let mut label_size = edge.min_height;
            if horizontal {
                label_size = edge.min_width;
            } else if children > 1
                && height == child_rank_height
                && authored
                && facts.size.iter().any(Option::is_some)
            {
                let label_height = edge.label.as_ref().map_or(0.0, |label| label.height);
                let [automatic, upright] = label_heights(label_height, facts.size);
                if edge.min_height == automatic {
                    label_size = upright;
                }
            }
            max_upright = go_max(max_upright, label_size);
        }

        let pitch = if siblings.count > 1
            && siblings.count == children
            && siblings.uniform
            && siblings.widest - siblings.narrowest <= PADDING
            && siblings.narrowest > siblings.max_body_width + SIBLING_SPACING
        {
            siblings.widest + 2.0 * PADDING
        } else {
            0.0
        };
        let node = self.tree(tree).node;
        let horizontal_flow = self.arena.node_state[node]
            .graph
            .and_then(|owner| {
                self.arena
                    .direction(owner, self.arena.owning_container(node))
            })
            .is_some_and(|direction| matches!(direction, Direction::Left | Direction::Right));
        if siblings.count <= 1 || pitch > 0.0 || horizontal_flow {
            max_height = max_upright;
        }
        if max_height == 0.0 {
            return Ok((PARENT_SPACING, pitch));
        }
        let gap = max_height + 2.0 * ARROW_CLEARANCE;
        let spacing = if children == 1 {
            go_max(PARENT_SPACING, gap)
        } else {
            PARENT_SPACING / 2.0 + go_max(PARENT_SPACING / 2.0, gap)
        };
        Ok((spacing, pitch))
    }

    pub(super) fn tree_decoration_overhang(&self, tree: TreeId) -> Overhang {
        let state = self.tree(tree);
        let record = &self.arena.ordered_graph.nodes[state.node];
        let decoration = record.packing_decoration;
        let horizontal = matches!(state.orientation, Some(Direction::Left | Direction::Right));
        let [mut width, mut height] = self.tree_dimensions(tree);
        if horizontal {
            std::mem::swap(&mut width, &mut height);
        }
        let body = Box {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let mut overhang = Overhang::default();
        let mut include = |area: Box| {
            overhang.left = go_max(overhang.left, -area.x);
            overhang.right = go_max(overhang.right, area.right() - body.width);
            overhang.top = go_max(overhang.top, -area.y);
            overhang.bottom = go_max(overhang.bottom, area.bottom() - body.height);
        };
        if let Some((caption, label)) = decoration.label_position.zip(record.label.as_ref())
            && caption.outside()
        {
            include(caption.bounds(body, PortShape::Square, label.width, label.height));
        }
        if let Some(icon) = decoration.icon_position
            && icon.outside()
            && self.arena.source_shape_kind(state.node) != D2ShapeKind::Image
        {
            let size = painted_outside_icon_size(width, height);
            include(icon.bounds(body, PortShape::Square, size, size));
        }
        if horizontal {
            std::mem::swap(&mut overhang.left, &mut overhang.top);
            std::mem::swap(&mut overhang.right, &mut overhang.bottom);
        }
        if matches!(state.orientation, Some(Direction::Top | Direction::Left)) {
            std::mem::swap(&mut overhang.left, &mut overhang.right);
            std::mem::swap(&mut overhang.top, &mut overhang.bottom);
        }
        overhang
    }
}

fn label_heights(label: f64, endpoints: [Option<[f64; 2]>; 2]) -> [f64; 2] {
    let padded = label.trunc() + 2.0 * PADDING;
    let mut heights = [padded, padded];
    for [width, height] in endpoints.into_iter().flatten() {
        heights[0] += (go_max(width, height) + PADDING).trunc();
        heights[1] += (height + PADDING).trunc();
    }
    heights
}
