// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/geometry.go.

use super::{Direction, Error, Point, Preprocessing, TreeId, WorkError};

impl Preprocessing<'_, '_, '_> {
    pub(super) fn set_orientation(&mut self, root: TreeId, side: Direction) -> Result<(), Error> {
        self.walk_tree_preorder(root, |state, tree| {
            state.tree_mut(tree).orientation = Some(side);
            state.check()
        })
    }

    pub(super) fn invert_orientation_to_bottom(
        &mut self,
        tree: TreeId,
        orientation: Direction,
    ) -> Result<(), Error> {
        match orientation {
            Direction::Top => self.flip(tree),
            Direction::Right => self.swap_dimensions(tree),
            Direction::Left => {
                self.swap_dimensions(tree)?;
                self.flip(tree)
            }
            Direction::Bottom => self.check(),
        }
    }

    fn swap_dimensions(&mut self, root: TreeId) -> Result<(), Error> {
        self.walk_tree_preorder(root, |state, tree| {
            let node = state.tree(tree).node;
            let point = state.point(node)?;
            state.move_tree_node_to(
                node,
                Point {
                    x: point.y,
                    y: point.x,
                },
            )?;
            let node = &mut state.arena.ordered_graph.nodes[node];
            std::mem::swap(&mut node.width, &mut node.height);
            state.check()
        })
    }

    fn flip(&mut self, root: TreeId) -> Result<(), Error> {
        self.walk_tree_preorder(root, |state, tree| {
            let node = state.tree(tree).node;
            let point = state.point(node)?;
            let body = &state.arena.ordered_graph.nodes[node];
            let mirrored = Point {
                x: -(point.x + body.width),
                y: -(point.y + body.height),
            };
            state.move_tree_node_to(node, mirrored)
        })?;
        self.check()
    }

    pub(super) fn offset_subtree(&mut self, root: TreeId, delta: Point) -> Result<(), Error> {
        self.walk_tree_preorder(root, |state, tree| {
            state.move_tree_node(state.tree(tree).node, delta)
        })?;
        self.check()
    }

    pub(super) fn point(&self, node: usize) -> Result<Point, Error> {
        self.arena
            .node_state
            .get(node)
            .and_then(|node| node.top_left)
            .ok_or(Error::InvalidGraph)
    }

    pub(super) fn move_tree_node_to(&mut self, node: usize, to: Point) -> Result<(), Error> {
        let from = self.point(node)?;
        if from.x == to.x && from.y == to.y {
            return self.check();
        }
        self.move_tree_node(
            node,
            Point {
                x: to.x - from.x,
                y: to.y - from.y,
            },
        )
    }

    fn move_tree_node(&mut self, node: usize, delta: Point) -> Result<(), Error> {
        self.point(node)?;
        if delta.x == 0.0 && delta.y == 0.0 {
            return self.check();
        }
        let owner = self.arena.node_state[node]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let descendants = self
            .arena
            .tree_placement_descendants(owner, node, self.work)
            .map_err(WorkError::into_layout_error)?;
        for moved in std::iter::once(node).chain(descendants) {
            self.step()?;
            let point = self.arena.node_state[moved]
                .top_left
                .as_mut()
                .ok_or(Error::InvalidGraph)?;
            point.x += delta.x;
            point.y += delta.y;
            self.check()?;
        }
        Ok(())
    }
}
