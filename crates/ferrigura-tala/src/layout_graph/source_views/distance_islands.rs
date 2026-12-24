// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/node.go.

use std::collections::{BTreeMap, hash_map::Entry};

use super::{GraphArena, ViewId};
use crate::Error;
use crate::fast_hash::FastHashMap;
use crate::layout_graph::geometry::positioned_box_distance;
use crate::limits::{WorkError, WorkGuard};

const PRECISION: f64 = 0.0001;

impl GraphArena {
    /// Finds the source's ordered movable islands, starting with long incident
    /// edges and scoped proximity hints. None denotes the no-seed fast path.
    pub(crate) fn distance_islands(
        &self,
        view: ViewId,
        threshold: f64,
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Vec<Vec<usize>>>, Error> {
        let nodes = &self.view(view).nodes;
        let mut seeds = Vec::new();
        for &node in nodes {
            let record = &self.ordered_graph.nodes[node];
            let nears = &self.node_state[node].nears;
            charge(work, 1 + record.incident_edges.len() + nears.len())?;
            for &edge in &record.incident_edges {
                let peer = self.ordered_graph.edges[edge].adjacent(node);
                if self.distance_exceeds(node, peer, threshold)? {
                    seeds.extend([node, peer]);
                }
            }
            charge_sort(work, nears.len())?;
            let mut near_order: Vec<_> = nears.iter().copied().collect();
            near_order.sort_unstable_by_key(|&slot| self.ordered_graph.nodes[slot].id);
            for near in near_order {
                let peer = self.island_near_endpoint(node, near, work)?;
                if self.ordered_graph.nodes[peer].parent == record.parent
                    && self.distance_exceeds(node, peer, threshold)?
                {
                    seeds.extend([node, peer]);
                }
            }
        }
        if seeds.len() < 2 {
            work.finish().map_err(WorkError::into_layout_error)?;
            return Ok(None);
        }

        let mut ids = FastHashMap::default();
        let mut next_id = 0;
        charge(work, seeds.len())?;
        for seed in seeds {
            if self.ordered_graph.nodes[seed].fixed_top_left.is_some() {
                continue;
            }
            if let Entry::Vacant(entry) = ids.entry(seed) {
                entry.insert(next_id);
                next_id += 1;
            }
            self.merge_island_perimeter(nodes, seed, threshold, &mut ids, work)?;
        }

        charge(work, nodes.len())?;
        if nodes
            .iter()
            .all(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_none())
            && ids.len() != nodes.len()
        {
            return Err(Error::InvalidGraph);
        }

        charge(work, ids.len())?;
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (node, id) in ids {
            groups.entry(id).or_default().push(node);
        }
        for members in groups.values_mut() {
            charge_sort(work, members.len())?;
            members.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        }
        charge(work, groups.len())?;
        charge_sort(work, groups.len())?;
        charge(work, groups.len())?;
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(Some(groups.into_values().collect()))
    }

    fn island_near_endpoint(
        &self,
        source: usize,
        near: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<usize, Error> {
        let state = &self.node_state[near];
        if let Some(cluster) = state.cluster {
            return self.cluster_records[cluster.0]
                .vessel
                .ok_or(Error::InvalidGraph);
        }
        if let Some(sequence) = state.sequence {
            return self.sequence_records[sequence.0]
                .vessel
                .ok_or(Error::InvalidGraph);
        }
        let owner = self.node_state[source].graph.ok_or(Error::InvalidGraph)?;
        let Some(mut tree) = self
            .node_to_tree(owner)
            .and_then(|trees| trees.get(&near))
            .copied()
        else {
            return Ok(near);
        };
        while let Some(parent) = self.tree_records[tree.0].parent {
            work.step().map_err(WorkError::into_layout_error)?;
            tree = parent;
        }
        let root = &self.tree_records[tree.0];
        let edge = root.sentinel_edge.ok_or(Error::InvalidGraph)?;
        Ok(self.ordered_graph.edges[edge].adjacent(root.node))
    }

    fn distance_exceeds(&self, first: usize, second: usize, threshold: f64) -> Result<bool, Error> {
        let a = &self.ordered_graph.nodes[first];
        let b = &self.ordered_graph.nodes[second];
        let distance = positioned_box_distance(
            self.node_state[first].top_left.ok_or(Error::InvalidGraph)?,
            [a.width, a.height],
            self.node_state[second]
                .top_left
                .ok_or(Error::InvalidGraph)?,
            [b.width, b.height],
        );
        Ok(!((distance - threshold).abs() < PRECISION || distance < threshold))
    }

    fn merge_island_perimeter(
        &self,
        nodes: &[usize],
        seed: usize,
        threshold: f64,
        ids: &mut FastHashMap<usize, usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        charge(work, nodes.len())?;
        let mut pending = vec![PerimeterScan::new(seed, ids[&seed])];
        while let Some(frame) = pending.last_mut() {
            let Some(&other) = nodes.get(frame.next) else {
                pending.pop();
                continue;
            };
            frame.next += 1;
            if other == frame.node
                || self.ordered_graph.nodes[other].fixed_top_left.is_some()
                || self.distance_exceeds(frame.node, other, threshold)?
            {
                continue;
            }
            let previous = ids.get(&other).copied();
            if previous == Some(frame.initial_id) {
                continue;
            }
            let id = ids[&frame.node];
            ids.insert(other, id);
            if previous.is_none() {
                charge(work, nodes.len())?;
                pending.push(PerimeterScan::new(other, id));
            }
        }
        Ok(())
    }
}

struct PerimeterScan {
    node: usize,
    initial_id: usize,
    next: usize,
}

impl PerimeterScan {
    fn new(node: usize, initial_id: usize) -> Self {
        Self {
            node,
            initial_id,
            next: 0,
        }
    }
}

pub(super) fn charge(work: &mut WorkGuard<'_>, units: usize) -> Result<(), Error> {
    work.add(i64::try_from(units).map_err(|_| Error::WorkLimit)?)
        .map_err(WorkError::into_layout_error)
}

fn charge_sort(work: &mut WorkGuard<'_>, length: usize) -> Result<(), Error> {
    let mut width = 1;
    while width < length {
        charge(work, length)?;
        if width > length / 2 {
            break;
        }
        width *= 2;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
