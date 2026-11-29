// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{geometry,layout}.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{Direction, Error, PARENT_SPACING, Preprocessing, TreeId};
use crate::route_output::Anchor;

impl Preprocessing<'_, '_, '_> {
    pub(super) fn position_tree_edge_labels(
        &mut self,
        root: TreeId,
        isolated: bool,
    ) -> Result<(), Error> {
        let side = self.tree(root).orientation.ok_or(Error::InvalidGraph)?;
        self.invert_orientation_to_bottom(root, side)?;
        let labels = catch_unwind(AssertUnwindSafe(|| {
            self.position_bottom_edge_labels(root, isolated)
        }));
        let restore = self.invert_orientation_to_bottom(root, side);
        match labels {
            Ok(result) => result.and(restore),
            Err(payload) => resume_unwind(payload),
        }
    }

    fn position_bottom_edge_labels(&mut self, root: TreeId, isolated: bool) -> Result<(), Error> {
        let mut label_trees = Vec::new();
        for index in 0..self.tree(root).children.len() {
            self.step()?;
            let branch = self.tree(root).children[index];
            if isolated {
                label_trees.push(branch);
            } else {
                for index in 0..self.tree(branch).children.len() {
                    self.step()?;
                    label_trees.push(self.tree(branch).children[index]);
                }
            }
        }
        for &tree in &label_trees {
            self.step()?;
            self.validate_bottom_orientation(tree)?;
        }
        for tree in label_trees {
            self.step()?;
            self.position_edge_labels(tree)?;
        }
        self.check()
    }

    pub(super) fn validate_bottom_orientation(&mut self, root: TreeId) -> Result<(), Error> {
        self.walk_tree_preorder(root, |state, tree| {
            let tree = state.tree(tree);
            let point = state.point(tree.node)?;
            if let Some(parent) = tree.parent {
                let parent = state.tree(parent).node;
                let bottom =
                    state.point(parent)?.y + state.arena.ordered_graph.nodes[parent].height;
                if point.y < bottom {
                    return Err(Error::InvalidGraph);
                }
            }
            Ok(())
        })?;
        self.check()
    }

    fn position_edge_labels(&mut self, root: TreeId) -> Result<(), Error> {
        let mut tasks = vec![(root, false)];
        let mut seen = HashSet::new();
        while let Some((tree, emit)) = tasks.pop() {
            self.step()?;
            if self.arena.tree_records.get(tree.0).is_none() {
                return Err(Error::InvalidGraph);
            }
            if emit {
                self.position_edge_label(tree)?;
            } else {
                if !seen.insert(tree) {
                    return Err(Error::InvalidGraph);
                }
                tasks.push((tree, true));
                for index in (0..self.tree(tree).children.len()).rev() {
                    self.step()?;
                    tasks.push((self.tree(tree).children[index], false));
                }
            }
        }
        Ok(())
    }

    fn position_edge_label(&mut self, tree: TreeId) -> Result<(), Error> {
        let child = self.tree(tree);
        let edge_slot = child.sentinel_edge.ok_or(Error::InvalidGraph)?;
        let edge = self
            .arena
            .ordered_graph
            .edges
            .get(edge_slot)
            .ok_or(Error::InvalidGraph)?;
        if edge.label.is_none() {
            return Ok(());
        }
        let horizontal = matches!(child.orientation, Some(Direction::Left | Direction::Right));
        let label_size = if horizontal {
            edge.min_width
        } else {
            edge.min_height
        };
        if label_size != 0.0 {
            let parent = self.tree(child.parent.ok_or(Error::InvalidGraph)?);
            let (anchor, percentage) = if parent.children.len() == 1 {
                (Anchor::UnlockedMiddle, 0.5)
            } else {
                let child_box = &self.arena.ordered_graph.nodes[child.node];
                let parent_box = &self.arena.ordered_graph.nodes[parent.node];
                let child_point = self.point(child.node)?;
                let parent_point = self.point(parent.node)?;
                let dx = (child_point.x + child_box.width / 2.0)
                    - (parent_point.x + parent_box.width / 2.0);
                let dy = child_point.y - (parent_point.y + parent_box.height);
                let total_length = dx.abs() + dy;
                let child_segment_length = dy - PARENT_SPACING / 2.0;
                let reverse = edge.from == child.node;
                let distance = if reverse {
                    child_segment_length / 2.0
                } else {
                    total_length - child_segment_length / 2.0
                };
                let mut anchor = if dx < 0.0 {
                    Anchor::UnlockedBottom
                } else {
                    Anchor::UnlockedTop
                };
                if reverse {
                    anchor = anchor.mirrored();
                }
                if horizontal {
                    anchor = anchor.mirrored();
                }
                (anchor, distance / total_length)
            };
            let label = self.arena.edge_labels.entry(edge_slot).or_default();
            label.anchor = Some(anchor);
            label.percentage = percentage;
            #[cfg(test)]
            super::tests::observe_label_mutation(edge_slot, percentage);
        }
        self.check()
    }
}
