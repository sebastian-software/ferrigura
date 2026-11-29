// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,guard}.go and internal/layoutgraph/graph.go.

use std::collections::HashSet;

use super::super::decorations::outside_position;
use super::controller::{Positions, offset, translate};
use super::routed::MovableSides;
use super::routed_container::RoutedBox;
use super::{Error, GraphArena, ViewId, WorkError, WorkGuard, finish, step};
use crate::Point;
use crate::geometry::Box;
use crate::layout_graph::geometry::{go_max, go_min};

impl GraphArena {
    pub(super) fn packing_finalize_frame(
        &mut self,
        view: ViewId,
        root: usize,
        children: &[usize],
        positions: &mut Positions,
        routed: Option<(&[usize], MovableSides)>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let descendants = self
            .all_descendants_with_work(view, Some(root), true, work)
            .map_err(WorkError::into_layout_error)?;
        for node in descendants {
            step(work)?;
            positions.record(self, node)?;
        }
        let original = self.packing_body(root)?;
        self.packing_wrap_children(view, root, children, work)?;
        if let Some((incident, sides)) = routed {
            match self.packing_routed_container_decision(view, root, original, incident, work)? {
                RoutedBox::SideConstraints => {
                    self.apply_packing_side_constraints(root, original, sides)?
                }
                RoutedBox::Original => self.restore_packing_frame(root, original),
                RoutedBox::Proposed => {}
            }
        }
        let innermost = self
            .source_shape_kind(root)
            .rounded_inner_box(self.packing_body(root)?);
        let mut children_fit = true;
        for &child in children {
            step(work)?;
            if !covers(innermost, self.packing_body(child)?) {
                children_fit = false;
                break;
            }
        }
        let bad = self.source_packing_frame_bad_state(view, root, work)?;
        if !children_fit || bad {
            positions.restore(self, work)?;
            self.restore_packing_frame(root, original);
            return Ok(true);
        }
        Ok(false)
    }

    fn restore_packing_frame(&mut self, root: usize, original: Box) {
        self.node_state[root].top_left = Some(Point {
            x: original.x,
            y: original.y,
        });
        let node = &mut self.ordered_graph.nodes[root];
        [node.width, node.height] = [original.width, original.height];
    }

    fn apply_packing_side_constraints(
        &mut self,
        root: usize,
        original: Box,
        movable: MovableSides,
    ) -> Result<(), Error> {
        let position = self.node_state[root]
            .top_left
            .as_mut()
            .ok_or(Error::InvalidGraph)?;
        if !movable.left {
            position.x = original.x;
        }
        if !movable.top {
            position.y = original.y;
        }
        let preserve_aspect = self.source_shape_kind(root).aspect_ratio_one();
        let node = &mut self.ordered_graph.nodes[root];
        if !movable.right {
            node.width = original.width;
        }
        if !movable.bottom {
            node.height = original.height;
        }
        if preserve_aspect {
            let size = go_max(node.width, node.height);
            [node.width, node.height] = [size; 2];
        }
        Ok(())
    }

    fn packing_wrap_children(
        &mut self,
        view: ViewId,
        root: usize,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        if !self.node_state[root].is_container {
            return Ok(());
        }
        let padding = self.container_padding(view, Some(root), false);
        let [min, max] = self.packing_frame_children_bounds(root, children, work)?;
        let content = [max.x - min.x, max.y - min.y];
        let dimensions = self.fitted_dimensions(root, content, padding);
        let node = &mut self.ordered_graph.nodes[root];
        [node.width, node.height] = dimensions;
        let origin = self.node_state[root].top_left.ok_or(Error::InvalidGraph)?;
        let inside = self
            .source_shape_kind(root)
            .inside_placement(origin, dimensions, content, padding);
        translate(self, root, offset(min, inside))?;
        finish(work)
    }

    pub(super) fn packing_frame_children_bounds(
        &self,
        root: usize,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        let [mut min, mut max] = self.packing_bounds(children, true, work)?;
        work.add(children.len() as i64)
            .map_err(WorkError::into_layout_error)?;
        let wide = self.needs_automatic_caption_room(root, children);
        for &child in children {
            step(work)?;
            let node = &self.ordered_graph.nodes[child];
            let Some(label) = node.label.as_ref().filter(|label| {
                label.width > node.width
                    && (wide
                        || !(node.packing_decoration.label_position_fixed
                            && self.label_position(child).is_some_and(outside_position)))
            }) else {
                continue;
            };
            let position = self.node_state[child].top_left.ok_or(Error::InvalidGraph)?;
            if position.x == min.x || position.x + node.width == max.x {
                let inset = node.width / 2.0 - label.width / 2.0;
                min.x = go_min(min.x, (position.x + inset).floor());
                max.x = go_max(max.x, (position.x + node.width - inset).ceil());
            }
        }
        Ok([min, max])
    }

    fn source_packing_frame_bad_state(
        &self,
        view: ViewId,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let body = self.packing_body(node)?;
        let state = &self.node_state[node];
        if state.cluster.is_some() {
            step(work)?;
            finish(work)?;
            return Ok(false);
        }
        let owner = self.owning_container(node);
        let mut units = 1;
        let bad = (|| {
            if let Some(owner) = owner
                && let Some(frame) = self.node_box(owner)?
                && !surrounds(frame, body)
            {
                return Ok(true);
            }
            if state.is_container {
                for &child in self.containers(view).get(&Some(node)).into_iter().flatten() {
                    units += 1;
                    if !surrounds(body, self.packing_body(child)?) {
                        return Ok(true);
                    }
                }
            }
            let owner_view = state.graph.ok_or(Error::InvalidGraph)?;
            let origin = self.view(owner_view).nodes.iter().find_map(|&slot| {
                (self.owning_container(slot) == owner)
                    .then(|| {
                        let point = self.node_state[slot].top_left?;
                        let fixed = self.ordered_graph.nodes[slot].fixed_top_left?;
                        Some(offset(point, fixed))
                    })
                    .flatten()
            });
            Ok(origin.is_some_and(|origin| body.x < origin.x || body.y < origin.y))
        })();
        work.add(units).map_err(WorkError::into_layout_error)?;
        if bad? {
            return Ok(true);
        }
        let mut except = Vec::new();
        if state.is_container || state.is_cluster_vessel || self.sequences(view).contains_key(&node)
        {
            except = self
                .all_descendants_with_work(view, Some(node), true, work)
                .map_err(WorkError::into_layout_error)?;
        }
        if self.ordered_graph.nodes[node].parent.is_some() || state.sequence.is_some() {
            let mut seen = HashSet::from([node]);
            let mut ancestor = Some(node);
            let mut units = 0;
            while let Some(slot) = ancestor {
                units += 1;
                ancestor = self.ancestry_parent(slot);
                if let Some(ancestor) = ancestor {
                    if !seen.insert(ancestor) {
                        work.add(units).map_err(WorkError::into_layout_error)?;
                        return Err(Error::InvalidGraph);
                    }
                    except.push(ancestor);
                }
            }
            work.add(units).map_err(WorkError::into_layout_error)?;
            finish(work)?;
        }
        self.overlaps_with_dimensions(view, node, body, &except, |_| false, work)
    }
}

fn covers(outer: Box, inner: Box) -> bool {
    inner.x >= outer.x
        && inner.right() <= outer.right()
        && inner.y >= outer.y
        && inner.bottom() <= outer.bottom()
}

fn surrounds(outer: Box, inner: Box) -> bool {
    inner.x > outer.x
        && inner.right() < outer.right()
        && inner.y > outer.y
        && inner.bottom() < outer.bottom()
}
