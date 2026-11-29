// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimization_guard.go.

use super::*;
use crate::layout_graph::MAX_EDGES;
use crate::layout_graph::source_views::{TreeId, preflight::REFERENCE_LIMIT};

impl GraphArena {
    pub(crate) fn optimizer_sizeless_median(
        &self,
        node: usize,
        adjacent: &mut Vec<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Point, GuardedOptimizerError> {
        self.optimizer_sizeless_adjacents(node, adjacent, work)?;
        if adjacent.is_empty() {
            return Err(Error::InvalidGraph.into());
        }
        if adjacent.len() > REFERENCE_LIMIT {
            return Err(Error::WorkLimit.into());
        }
        let size = i64::try_from(adjacent.len()).map_err(|_| Error::WorkLimit)?;
        let mut x_coordinates = Vec::with_capacity(adjacent.len());
        let mut y_coordinates = Vec::with_capacity(adjacent.len());
        for &node in adjacent.iter() {
            work.step()?;
            let point = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            let id = self.ordered_graph.nodes[node].id;
            x_coordinates.push((point.x, id));
            y_coordinates.push((point.y, id));
        }
        let mut median = |coordinates: &mut [(f64, i64)]| {
            work.add_sort(size)?;
            coordinates.sort_unstable_by(|(a, aid), (b, bid)| {
                a.partial_cmp(b)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| aid.cmp(bid))
            });
            let middle = coordinates.len() / 2;
            let value = coordinates[middle].0 + 0.5;
            Ok::<_, GuardedOptimizerError>(if coordinates.len().is_multiple_of(2) {
                (value + coordinates[middle - 1].0) / 2.0
            } else {
                value
            })
        };
        Ok(Point {
            x: median(&mut x_coordinates)?,
            y: median(&mut y_coordinates)?,
        })
    }

    fn optimizer_sizeless_adjacents(
        &self,
        node: usize,
        adjacent: &mut Vec<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        adjacent.clear();
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let body = &self.ordered_graph.nodes[node];
        if body.incident_edges.len() > MAX_EDGES {
            return Err(Error::WorkLimit.into());
        }
        // The sizeless caller supplies no edge abductions to optimizerAdjacents.
        for &edge in &body.incident_edges {
            work.step()?;
            let peer = self.optimizer_adjacent_endpoint(node, edge)?;
            if self.node_state[peer].top_left.is_some() {
                adjacent.push(peer);
            }
        }
        if !adjacent.is_empty() {
            return Ok(());
        }
        let mut nears = Vec::new();
        self.append_optimizer_ordered_nears(node, &mut nears, work)?;
        for near in nears.drain(..) {
            let peer = self.optimizer_near_representative(view, near, work)?;
            if self.node_state[peer].top_left.is_some()
                && self.optimizer_is_descendant_of(Some(peer), body.parent, work)?
            {
                adjacent.push(peer);
            }
        }
        if !adjacent.is_empty() {
            return Ok(());
        }
        if self.node_state[node].is_cluster_vessel {
            let cluster = self.clusters(view).get(&node).ok_or(Error::InvalidGraph)?;
            for &member in &self.cluster_records[cluster.0].nodes {
                work.step()?;
                self.append_optimizer_ordered_nears(member, &mut nears, work)?;
            }
        }
        if let Some(sequence) = self.sequences(view).get(&node) {
            for &member in &self.sequence_records[sequence.0].nodes {
                work.step()?;
                self.append_optimizer_ordered_nears(member, &mut nears, work)?;
            }
        }
        if let Some(trees) = self.trees(view).get(&Some(node)) {
            if trees.len() > MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            for &tree in trees {
                self.append_optimizer_tree_nears(tree, &mut nears, work)?;
            }
        }
        for near in nears {
            work.step()?;
            let peer = self.optimizer_near_representative(view, near, work)?;
            if self.node_state[peer].top_left.is_some() {
                adjacent.push(peer);
            }
        }
        Ok(())
    }

    fn optimizer_adjacent_endpoint(&self, node: usize, edge: usize) -> Result<usize, Error> {
        let edge = self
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

    fn append_optimizer_ordered_nears(
        &self,
        node: usize,
        output: &mut Vec<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let nears = &self.node_state[node].nears;
        if nears.len() > MAX_NODES {
            return Err(Error::WorkLimit.into());
        }
        let mut ordered = Vec::with_capacity(nears.len());
        for &near in nears {
            work.step()?;
            ordered.push(near);
        }
        work.add_sort(nears.len() as i64)?;
        ordered.sort_unstable_by_key(|&near| self.ordered_graph.nodes[near].id);
        if output.len() > REFERENCE_LIMIT - ordered.len() {
            return Err(Error::WorkLimit.into());
        }
        output.extend(ordered);
        Ok(())
    }

    fn optimizer_near_representative(
        &self,
        view: ViewId,
        node: usize,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<usize, GuardedOptimizerError> {
        let state = &self.node_state[node];
        let active = |slot: &usize| self.node_state[*slot].graph.is_some();
        let slot = state
            .cluster
            .and_then(|id| self.cluster_records[id.0].vessel)
            .filter(active)
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| self.sequence_records[id.0].vessel)
                    .filter(active)
            })
            .unwrap_or(node);
        let Some(mut tree) = self
            .node_to_tree(view)
            .and_then(|trees| trees.get(&slot))
            .copied()
        else {
            return Ok(slot);
        };
        let mut seen = HashSet::new();
        while let Some(parent) = self.tree_records[tree.0].parent {
            work.step()?;
            if seen.contains(&tree) {
                return Err(Error::InvalidGraph.into());
            }
            if seen.len() >= MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            seen.insert(tree);
            tree = parent;
        }
        let root = &self.tree_records[tree.0];
        Ok(self.optimizer_adjacent_endpoint(
            root.node,
            root.sentinel_edge.ok_or(Error::InvalidGraph)?,
        )?)
    }

    fn append_optimizer_tree_nears(
        &self,
        tree: TreeId,
        output: &mut Vec<usize>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let mut stack = vec![tree];
        let mut seen = HashSet::from([tree]);
        while let Some(tree) = stack.pop() {
            work.step()?;
            let tree = &self.tree_records[tree.0];
            self.append_optimizer_ordered_nears(tree.node, output, work)?;
            if tree.children.len() > MAX_NODES {
                return Err(Error::WorkLimit.into());
            }
            for &child in tree.children.iter().rev() {
                work.step()?;
                if seen.contains(&child) {
                    return Err(Error::InvalidGraph.into());
                }
                if seen.len() >= MAX_NODES {
                    return Err(Error::WorkLimit.into());
                }
                seen.insert(child);
                stack.push(child);
            }
        }
        Ok(())
    }
}
