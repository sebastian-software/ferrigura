// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{layout,preprocess_helpers}.go.

use super::{EdgeDirection, Error, Preprocessing, TreeId};
use crate::fast_hash::{FastHashMap, FastHashSet};

impl Preprocessing<'_, '_, '_> {
    pub(super) fn add_child(&mut self, parent: TreeId, child: TreeId) -> Result<(), Error> {
        if let Some(previous) = self.tree(child).parent {
            self.remove_child(previous, child)?;
        }
        self.step()?;
        self.tree_mut(child).parent = Some(parent);
        self.tree_mut(parent).children.push(child);
        Ok(())
    }

    fn remove_child(&mut self, parent: TreeId, child: TreeId) -> Result<(), Error> {
        let mut filtered = Vec::with_capacity(self.tree(parent).children.len());
        for index in 0..self.tree(parent).children.len() {
            self.step()?;
            let current = self.tree(parent).children[index];
            if current != child {
                filtered.push(current);
            }
        }
        self.tree_mut(parent).children = filtered.into();
        Ok(())
    }

    pub(super) fn dominant_direction(
        &mut self,
        root: TreeId,
        include_root: bool,
    ) -> Result<EdgeDirection, Error> {
        let fallback = self.direction(root)?;
        let mut stack = Vec::with_capacity(self.tree(root).children.len() + 1);
        if include_root {
            stack.push(root);
        } else {
            for index in (0..self.tree(root).children.len()).rev() {
                self.step()?;
                stack.push(self.tree(root).children[index]);
            }
        }
        let mut seen = FastHashSet::default();
        while let Some(current) = stack.pop() {
            self.step()?;
            if !seen.insert(current) {
                return Err(Error::InvalidGraph);
            }
            let direction = self.direction(current)?;
            if direction != EdgeDirection::Undirected {
                return Ok(direction);
            }
            for index in (0..self.tree(current).children.len()).rev() {
                self.step()?;
                stack.push(self.tree(current).children[index]);
            }
        }
        Ok(fallback)
    }

    pub(super) fn roots_by_direction(
        &mut self,
        roots: &[TreeId],
    ) -> Result<FastHashMap<EdgeDirection, Vec<TreeId>>, Error> {
        let mut by_direction = FastHashMap::<EdgeDirection, Vec<TreeId>>::default();
        for &root in roots {
            self.step()?;
            let direction = self.dominant_direction(root, false)?;
            by_direction.entry(direction).or_default().push(root);
        }
        Ok(by_direction)
    }

    fn candidate_roots(&mut self, roots: &[TreeId]) -> Result<Vec<TreeId>, Error> {
        use EdgeDirection::{Bidirectional, Inwards, Outwards, Undirected};

        let by_direction = self.roots_by_direction(roots)?;
        let by = |direction| {
            by_direction
                .get(&direction)
                .map_or(&[][..], |row| row.as_slice())
        };
        let (out, inside, both, neither) = (
            by(Outwards).len(),
            by(Inwards).len(),
            by(Bidirectional).len(),
            by(Undirected).len(),
        );
        let count = roots.len();
        let choices = [
            (out == 1 && 1 + inside + neither == count, Outwards),
            (inside == 1 && 1 + out + neither == count, Inwards),
            (neither > 0 && out > 1 && neither + out == count, Undirected),
            (
                neither > 0 && inside > 1 && neither + inside == count,
                Undirected,
            ),
            (both + neither == count, Bidirectional),
            (both + neither == count, Undirected),
        ];
        let mut candidates = Vec::with_capacity(count);
        for (include, direction) in choices {
            if include {
                for &root in by(direction) {
                    self.step()?;
                    candidates.push(root);
                }
            }
        }
        self.check()?;
        Ok(candidates)
    }

    fn end_of_line(&mut self, root: TreeId) -> Result<Option<TreeId>, Error> {
        let mut seen = FastHashSet::default();
        let mut current = root;
        loop {
            self.step()?;
            if !seen.insert(current) {
                return Err(Error::InvalidGraph);
            }
            match self.tree(current).children.as_slice() {
                [] => return Ok(Some(current)),
                [next] => current = *next,
                _ => return Ok(None),
            }
        }
    }

    fn reverse_chain(&mut self, root: TreeId) -> Result<(), Error> {
        let mut chain = vec![root];
        let mut seen = FastHashSet::default();
        let mut current = root;
        while !self.tree(current).children.is_empty() {
            self.step()?;
            if self.tree(current).children.len() != 1 || !seen.insert(current) {
                return Err(Error::InvalidGraph);
            }
            let next = self.tree(current).children[0];
            self.tree_mut(current).sentinel_edge = self.tree(next).sentinel_edge;
            self.tree_mut(next).sentinel_edge = None;
            self.remove_child(current, next)?;
            chain.push(next);
            current = next;
        }
        for index in (1..chain.len()).rev() {
            self.add_child(chain[index], chain[index - 1])?;
        }
        Ok(())
    }

    pub(super) fn handle_tree_subgraph(
        &mut self,
        sentinel: usize,
        container: Option<usize>,
        roots: Vec<TreeId>,
    ) -> Result<(usize, Vec<TreeId>), Error> {
        if !self.incident(sentinel).is_empty()
            || roots.len() <= 1
            || self.arena.node_state[sentinel].is_container
            || self.arena.ordered_graph.nodes[sentinel]
                .fixed_top_left
                .is_some()
        {
            return Ok((sentinel, roots));
        }
        let mut near_fixed_node = false;
        for &near in &self.arena.node_state[sentinel].nears {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            near_fixed_node |= self.arena.ordered_graph.nodes[near]
                .fixed_top_left
                .is_some();
        }
        if near_fixed_node {
            return Ok((sentinel, roots));
        }

        for candidate in self.candidate_roots(&roots)? {
            self.step()?;
            let Some(new_root) = self.end_of_line(candidate)? else {
                continue;
            };
            let joint = self.create_tree(sentinel);
            for &other in &roots {
                self.step()?;
                if other != new_root {
                    self.add_child(joint, other)?;
                }
            }
            let edge_to_old_sentinel = self.tree(candidate).sentinel_edge;
            self.reverse_chain(candidate)?;
            self.add_child(candidate, joint)?;
            self.tree_mut(joint).sentinel_edge = edge_to_old_sentinel;

            let new_sentinel = self.tree(new_root).node;
            let first = *self
                .tree(new_root)
                .children
                .first()
                .ok_or(Error::InvalidGraph)?;
            self.tree_mut(first).parent = None;
            self.replace_sentinel(sentinel, new_sentinel, container)?;
            return Ok((new_sentinel, vec![first]));
        }
        Ok((sentinel, roots))
    }

    pub(super) fn is_isolated(&mut self, node: usize) -> Result<bool, Error> {
        if self.arena.node_state[node].is_container {
            return Ok(false);
        }
        let roots = self
            .arena
            .trees(self.view)
            .get(&Some(node))
            .map_or(&[][..], |row| row.as_slice());
        for &edge in &self.arena.ordered_graph.nodes[node].incident_edges {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            let mut connects_to_tree = false;
            for &root in roots {
                self.work
                    .step()
                    .map_err(super::WorkError::into_layout_error)?;
                if self.tree(root).sentinel_edge == Some(edge) {
                    connects_to_tree = true;
                    break;
                }
            }
            if !connects_to_tree {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn put_back_non_branching_trees(&mut self) -> Result<(), Error> {
        for container in self.container_order()? {
            self.step()?;
            for node in self.children(container).to_vec() {
                self.step()?;
                let Some(roots) = self.arena.trees(self.view).get(&Some(node)).cloned() else {
                    continue;
                };
                let first = *roots.first().ok_or(Error::InvalidGraph)?;
                let isolated = self.is_isolated(node)?;
                let first_branches =
                    isolated && roots.len() == 1 && self.end_of_line(first)?.is_none();
                if isolated
                    && (roots.len() > 1 || first_branches)
                    && !self.arena.sequences(self.view).contains_key(&node)
                {
                    continue;
                }

                let mut branching = Vec::with_capacity(roots.len());
                for root in roots {
                    self.step()?;
                    if self.end_of_line(root)?.is_some() {
                        let reconnection = self.create_tree(node);
                        self.add_child(reconnection, root)?;
                        self.reconnect_tree(reconnection, container)?;
                    } else {
                        branching.push(root);
                    }
                }
                let trees = self.arena.trees_mut(self.view);
                if branching.is_empty() {
                    trees.remove(&Some(node));
                } else {
                    trees.insert(Some(node), branching.into());
                }
            }
        }
        self.check()
    }

    pub(super) fn build_node_to_tree(&mut self) -> Result<(), Error> {
        let mut order = Vec::with_capacity(self.arena.trees(self.view).len());
        for &root in self.arena.trees(self.view).keys() {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            order.push(root.ok_or(Error::InvalidGraph)?);
        }
        order.sort_by_key(|&slot| self.arena.ordered_graph.nodes[slot].id);
        self.check()?;
        let mut node_to_tree = FastHashMap::default();
        for sentinel in order {
            self.step()?;
            for index in 0..self.arena.trees(self.view)[&Some(sentinel)].len() {
                let mut queue = vec![self.arena.trees(self.view)[&Some(sentinel)][index]];
                let mut seen = FastHashSet::default();
                for offset in 0.. {
                    let Some(&current) = queue.get(offset) else {
                        break;
                    };
                    self.step()?;
                    if !seen.insert(current) {
                        return Err(Error::InvalidGraph);
                    }
                    node_to_tree.insert(self.tree(current).node, current);
                    for offset in 0..self.tree(current).children.len() {
                        self.step()?;
                        queue.push(self.tree(current).children[offset]);
                    }
                }
            }
        }
        self.arena.replace_node_to_tree(self.view, node_to_tree);
        self.check()
    }
}
