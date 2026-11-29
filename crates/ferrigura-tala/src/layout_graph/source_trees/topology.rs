// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/preprocess_helpers.go.

use std::collections::HashSet;

use super::{Error, Preprocessing, TreeId};

impl Preprocessing<'_, '_, '_> {
    pub(super) fn container_order(&mut self) -> Result<Vec<Option<usize>>, Error> {
        let mut stack = Vec::with_capacity(self.children(None).len());
        for index in 0..self.children(None).len() {
            self.step()?;
            stack.push((self.children(None)[index], false));
        }
        let mut order = Vec::new();
        while let Some((node, emit)) = stack.pop() {
            self.step()?;
            if emit {
                order.push(Some(node));
            } else if self.arena.node_state[node].is_container {
                stack.push((node, true));
                for index in 0..self.children(Some(node)).len() {
                    self.step()?;
                    stack.push((self.children(Some(node))[index], false));
                }
            } else if self.arena.node_state[node].is_cluster_vessel {
                let id = *self
                    .arena
                    .clusters(self.view)
                    .get(&node)
                    .ok_or(Error::InvalidGraph)?;
                for index in 0..self.arena.cluster_records[id.0].nodes.len() {
                    self.step()?;
                    let child = self.arena.cluster_records[id.0].nodes[index];
                    if self.arena.node_state[child].is_container {
                        stack.push((child, false));
                    }
                }
            }
        }
        order.push(None);
        Ok(order)
    }

    pub(super) fn incident(&self, node: usize) -> &[usize] {
        &self.arena.ordered_graph.nodes[node].incident_edges
    }

    pub(super) fn adjacent(&self, node: usize, edge: usize) -> Result<usize, Error> {
        let edge = self
            .arena
            .ordered_graph
            .edges
            .get(edge)
            .ok_or(Error::InvalidGraph)?;
        if edge.from == node {
            Ok(edge.to)
        } else if edge.to == node {
            Ok(edge.from)
        } else {
            Err(Error::InvalidGraph)
        }
    }

    pub(super) fn remove_node_from_graph(&mut self, node: usize) -> Result<(), Error> {
        let (nodes, found) = filter_slot(&self.arena.view(self.view).nodes, node, self.work)?;
        if !found {
            return Err(Error::InvalidGraph);
        }
        self.arena.view_mut(self.view).nodes = nodes;
        Ok(())
    }

    pub(super) fn remove_node_from_container(
        &mut self,
        container: Option<usize>,
        node: usize,
    ) -> Result<(), Error> {
        let children = self
            .arena
            .containers(self.view)
            .get(&container)
            .map_or(&[][..], Vec::as_slice);
        let (children, found) = filter_slot(children, node, self.work)?;
        if !found {
            return Err(Error::InvalidGraph);
        }
        self.arena
            .containers_mut(self.view)
            .insert(container, children);
        Ok(())
    }

    pub(super) fn replace_sentinel(
        &mut self,
        old: usize,
        new: usize,
        container: Option<usize>,
    ) -> Result<(), Error> {
        self.remove_node_from_graph(old)?;
        self.add_node(new);
        self.step()?;
        let children = self
            .arena
            .containers(self.view)
            .get(&container)
            .map_or(&[][..], Vec::as_slice);
        let (mut children, _) = filter_slot(children, old, self.work)?;
        children.push(new);
        self.arena
            .containers_mut(self.view)
            .insert(container, children);
        Ok(())
    }

    fn add_node(&mut self, node: usize) {
        self.arena.view_mut(self.view).nodes.push(node);
        self.arena.node_state[node].graph = Some(self.view);
    }

    fn remove_edge_from_node(&mut self, node: usize, edge: usize) -> Result<(), Error> {
        let incidence = &mut self.arena.ordered_graph.nodes[node].incident_edges;
        for (index, &current) in incidence.iter().enumerate() {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            if current == edge {
                incidence.remove(index);
                return Ok(());
            }
        }
        Err(Error::InvalidGraph)
    }

    pub(super) fn disconnect_tree_edge(&mut self, slot: usize) -> Result<(), Error> {
        let edge = self
            .arena
            .ordered_graph
            .edges
            .get(slot)
            .ok_or(Error::InvalidGraph)?;
        let (from, to) = (edge.from, edge.to);
        self.remove_edge_from_node(from, slot)?;
        if from == to {
            for index in 0..self.incident(to).len() {
                self.step()?;
                if self.incident(to)[index] == slot {
                    self.remove_edge_from_node(to, slot)?;
                    break;
                }
            }
        } else {
            self.remove_edge_from_node(to, slot)?;
        }
        let (edges, found) = filter_slot(&self.arena.view(self.view).edges, slot, self.work)?;
        if !found {
            return Err(Error::InvalidGraph);
        }
        self.arena.view_mut(self.view).edges = edges;
        Ok(())
    }

    pub(super) fn reconnect_tree(
        &mut self,
        root: TreeId,
        container: Option<usize>,
    ) -> Result<(), Error> {
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(current) = stack.pop() {
            self.step()?;
            if !seen.insert(current) {
                return Err(Error::InvalidGraph);
            }
            if self.tree(current).parent.is_some() {
                let node = self.tree(current).node;
                let slot = self
                    .tree(current)
                    .sentinel_edge
                    .ok_or(Error::InvalidGraph)?;
                let edge = self
                    .arena
                    .ordered_graph
                    .edges
                    .get(slot)
                    .ok_or(Error::InvalidGraph)?;
                let (from, to) = (edge.from, edge.to);
                self.add_node(node);
                self.arena
                    .containers_mut(self.view)
                    .entry(container)
                    .or_default()
                    .push(node);
                self.arena.ordered_graph.nodes[node].parent = container;
                if let Some(container) = container {
                    self.arena.node_state[container].is_container = true;
                }
                self.arena.ordered_graph.nodes[from]
                    .incident_edges
                    .push(slot);
                self.arena.ordered_graph.nodes[to].incident_edges.push(slot);
                self.arena.view_mut(self.view).edges.push(slot);
                self.step()?;
            }
            for index in (0..self.tree(current).children.len()).rev() {
                self.step()?;
                stack.push(self.tree(current).children[index]);
            }
        }
        Ok(())
    }
}

fn filter_slot(
    slots: &[usize],
    removed: usize,
    work: &mut crate::limits::WorkGuard<'_>,
) -> Result<(Vec<usize>, bool), Error> {
    let mut output = Vec::with_capacity(slots.len());
    let mut found = false;
    for &slot in slots {
        work.step().map_err(super::WorkError::into_layout_error)?;
        if slot == removed {
            found = true;
        } else {
            output.push(slot);
        }
    }
    Ok((output, found))
}
