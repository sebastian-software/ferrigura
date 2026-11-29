// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{layout,preprocess_helpers}.go.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::super::Direction;
use super::{EdgeDirection, Error, GraphArena, Preprocessing, TreeId, TreeStageError, ViewId};
use crate::Point;
use crate::limits::{
    Cancellation, MAX_ENGINE_WORK_UNITS, MAX_PLACE_TREES_WORK_UNITS, WorkError, WorkGuard,
};

mod captions;
mod layout;
mod motion;
mod spacing;
mod trial;

const STAGE: &str = "PlaceTrees";
const PARENT_SPACING: f64 = 100.0;
const SIBLING_SPACING: f64 = 50.0;

impl GraphArena {
    /// Reconnects and places the source forest in the active component.
    pub(crate) fn place_source_trees(
        &mut self,
        view: ViewId,
        container: Option<usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.place_source_trees_with_work_limit(
            view,
            container,
            cancellation,
            MAX_PLACE_TREES_WORK_UNITS,
        )
        .map(|_| ())
    }

    fn place_source_trees_with_work_limit(
        &mut self,
        view: ViewId,
        container: Option<usize>,
        cancellation: Cancellation<'_>,
        limit: i64,
    ) -> Result<i64, Error> {
        place_trees_with_work_limit(
            self,
            view,
            container,
            cancellation,
            limit,
            |state, tree, container, existing| {
                state.place_tree(tree, container, existing, cancellation)
            },
        )
    }
}

fn direction_name(direction: EdgeDirection) -> &'static str {
    match direction {
        EdgeDirection::Outwards => "Outwards",
        EdgeDirection::Inwards => "Inwards",
        EdgeDirection::Bidirectional => "Bidirectional",
        EdgeDirection::Undirected => "Undirected",
    }
}

fn direction_order(name: &str) -> (u8, &str) {
    let rank = match name {
        "Outwards" => 0,
        "Inwards" => 1,
        "Bidirectional" => 2,
        _ => 3,
    };
    (rank, name)
}

/// Owns source validation, work accounting, and rollback around the
/// orientation layout of each tree in the active component.
pub(super) fn place_trees_with_work_limit(
    arena: &mut GraphArena,
    view: ViewId,
    container: Option<usize>,
    cancellation: Cancellation<'_>,
    limit: i64,
    mut place_one: impl FnMut(
        &mut Preprocessing<'_, '_, '_>,
        TreeId,
        Option<usize>,
        &[Direction],
    ) -> Result<Direction, Error>,
) -> Result<i64, Error> {
    arena
        .validate_source_view(view, cancellation, STAGE)
        .map_err(|error| error.into_layout_error())?;
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    work.set_limit(limit);
    let mut body = |arena: &mut GraphArena, work: &mut WorkGuard<'_>| {
        let mut state = Preprocessing { arena, view, work };
        state
            .place_forest(container, &mut place_one)
            .map_err(TreeStageError)?;
        state.check().map_err(TreeStageError)?;
        Ok::<_, TreeStageError>(state.work.used())
    };
    let roots = arena.trees(view);
    let has_sentinel = !roots.is_empty()
        && arena
            .view(view)
            .nodes
            .iter()
            .any(|node| roots.contains_key(&Some(*node)));
    let result = if !has_sentinel {
        let tracked = arena
            .charge_topology_snapshot(view, &mut work, container)
            .map_err(super::SnapshotError::into_layout_error)?;
        if container.is_some() && !tracked {
            return Err(Error::InvalidGraph);
        }
        body(arena, &mut work)
    } else if let Some(probe) = container {
        arena.topology_transaction_with_probe(view, &mut work, probe, |arena, work, tracked| {
            if !tracked {
                return Err(TreeStageError(Error::InvalidGraph));
            }
            body(arena, work)
        })
    } else {
        arena.topology_transaction(view, &mut work, body)
    };
    result.map_err(|error| error.0)
}

impl Preprocessing<'_, '_, '_> {
    fn place_forest(
        &mut self,
        container: Option<usize>,
        place_one: &mut impl FnMut(
            &mut Self,
            TreeId,
            Option<usize>,
            &[Direction],
        ) -> Result<Direction, Error>,
    ) -> Result<(), Error> {
        let temporary_start = self.arena.tree_records.len();
        let placement_trees = self.ordered_placement_trees()?;
        let mut placed = HashMap::<usize, Vec<Direction>>::new();
        for tree in placement_trees {
            self.step()?;
            let previous = placed.entry(self.tree(tree).node).or_default();
            self.initialize_placement_tree(tree, container)?;
            let orientation = place_one(self, tree, container, previous)?;
            if !previous.contains(&orientation) {
                previous.push(orientation);
            }
            self.check()?;
        }
        for index in 0..self.arena.view(self.view).nodes.len() {
            self.step()?;
            let node = self.arena.view(self.view).nodes[index];
            let root_count = self
                .arena
                .trees(self.view)
                .get(&Some(node))
                .map_or(0, |row| row.len());
            for root_index in 0..root_count {
                self.step()?;
                let root = self.arena.trees(self.view)[&Some(node)][root_index];
                self.tree_mut(root).parent = None;
                self.check()?;
            }
        }
        self.arena.tree_records.truncate(temporary_start);
        self.check()
    }

    fn initialize_placement_tree(
        &mut self,
        tree: TreeId,
        container: Option<usize>,
    ) -> Result<(), Error> {
        for descendant in self.tree_descendants(tree)? {
            self.step()?;
            let node = self.tree(descendant).node;
            self.arena.node_state[node].top_left = Some(Point { x: 0.0, y: 0.0 });
            self.check()?;
        }
        self.reconnect_tree(tree, container)
    }

    fn tree_descendants(&mut self, root: TreeId) -> Result<Vec<TreeId>, Error> {
        let mut queue = vec![root];
        let mut index = 0;
        let mut seen = HashSet::new();
        while let Some(&tree) = queue.get(index) {
            self.step()?;
            index += 1;
            if !seen.insert(tree) {
                return Err(Error::InvalidGraph);
            }
            for child_index in 0..self.tree(tree).children.len() {
                self.step()?;
                queue.push(self.tree(tree).children[child_index]);
            }
        }
        queue.remove(0);
        Ok(queue)
    }

    /// Builds the temporary sentinel trees that placeTrees sorts and visits.
    pub(super) fn build_placement_trees(&mut self) -> Result<Vec<TreeId>, Error> {
        let mut placement = Vec::new();
        for index in 0..self.arena.view(self.view).nodes.len() {
            self.step()?;
            let sentinel = self.arena.view(self.view).nodes[index];
            let Some(roots) = self.arena.trees(self.view).get(&Some(sentinel)).cloned() else {
                continue;
            };
            if self.is_isolated(sentinel)? {
                self.group_placement_roots(sentinel, &roots, &mut placement)?;
            } else {
                for root in roots {
                    self.step()?;
                    let tree = self.create_tree(sentinel);
                    self.add_child(tree, root)?;
                    placement.push(tree);
                }
            }
        }
        self.check()?;
        Ok(placement)
    }

    fn group_placement_roots(
        &mut self,
        sentinel: usize,
        roots: &[TreeId],
        placement: &mut Vec<TreeId>,
    ) -> Result<(), Error> {
        let first = placement.len();
        let mut by_direction = self.roots_by_direction(roots)?;
        let undirected = by_direction.remove(&EdgeDirection::Undirected);
        let mut directions: Vec<_> = by_direction.keys().copied().collect();
        directions.sort_unstable_by_key(|&direction| direction_order(direction_name(direction)));
        for direction in directions {
            let mut by_arrow = HashMap::<String, TreeId>::new();
            for &root in &by_direction[&direction] {
                self.step()?;
                let edge = self.tree(root).sentinel_edge.ok_or(Error::InvalidGraph)?;
                let arrow = self.arrowhead_to(edge, sentinel).to_owned();
                let tree = *by_arrow.entry(arrow).or_insert_with(|| {
                    let tree = self.create_tree(sentinel);
                    placement.push(tree);
                    tree
                });
                self.add_child(tree, root)?;
            }
        }
        let Some(undirected) = undirected else {
            return Ok(());
        };
        let mut largest = None;
        let mut largest_count = 0;
        for &tree in &placement[first..] {
            self.step()?;
            let children = &self.tree(tree).children;
            if children.len() <= largest_count {
                continue;
            }
            let edge = self
                .tree(children[0])
                .sentinel_edge
                .ok_or(Error::InvalidGraph)?;
            let arrow = self.arrowhead_to(edge, sentinel);
            if matches!(arrow, "" | "none") {
                largest = Some(tree);
                largest_count = children.len();
            }
        }
        let tree = largest.unwrap_or_else(|| {
            let tree = self.create_tree(sentinel);
            placement.push(tree);
            tree
        });
        for root in undirected {
            self.add_child(tree, root)?;
        }
        Ok(())
    }

    pub(super) fn ordered_placement_trees(&mut self) -> Result<Vec<TreeId>, Error> {
        let trees = self.build_placement_trees()?;
        let mut sized = Vec::with_capacity(trees.len());
        for tree in trees {
            let size = self.tree_size(tree)?;
            let child = self.tree(tree).children[0];
            let child_id = self.arena.ordered_graph.nodes[self.tree(child).node].id;
            sized.push((tree, Reverse(size), child_id));
        }
        let mut width = 1;
        while width < sized.len() {
            for _ in &sized {
                self.step()?;
            }
            if width > sized.len() / 2 {
                break;
            }
            width *= 2;
        }
        let mut order: Vec<_> = (0..sized.len()).collect();
        let key = |index: usize| (sized[index].1, sized[index].2);
        crate::go_sort::sort(&mut order, |a, b| key(a) < key(b));
        Ok(order.into_iter().map(|index| sized[index].0).collect())
    }

    fn tree_size(&mut self, root: TreeId) -> Result<usize, Error> {
        let mut count = 0;
        self.walk_tree_preorder(root, |_, _| {
            count += 1;
            Ok(())
        })?;
        Ok(count)
    }

    fn walk_tree_preorder(
        &mut self,
        root: TreeId,
        mut visit: impl FnMut(&mut Self, TreeId) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut pending = vec![root];
        let mut seen = HashSet::new();
        while let Some(tree) = pending.pop() {
            self.step()?;
            if !seen.insert(tree) || self.arena.tree_records.get(tree.0).is_none() {
                return Err(Error::InvalidGraph);
            }
            visit(self, tree)?;
            for index in (0..self.tree(tree).children.len()).rev() {
                self.step()?;
                pending.push(self.tree(tree).children[index]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
