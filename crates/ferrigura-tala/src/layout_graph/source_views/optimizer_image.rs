// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_score_memo.go.

use std::collections::HashSet;

use super::{ClusterId, GraphArena, HerdId, HerdOrientation, ViewId};
use crate::layout_graph::leaf_clusters::Arrangement;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct OptimizerGraphImage {
    valid: bool,
    active_count: usize,
    cluster_count: usize,
    nodes: Vec<NodeImage>,
    clusters: Vec<ClusterImage>,
    herds: Vec<HerdImage>,
    costs: [u64; 2],
    seen: HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct NodeImage {
    slot: usize,
    origin: Option<[u64; 2]>,
    size: [u64; 2],
}

#[derive(Clone, Copy, PartialEq)]
struct ClusterImage {
    slot: ClusterId,
    arrangement: Option<Arrangement>,
    desired: Option<Arrangement>,
    padding: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct HerdImage {
    slot: HerdId,
    orientation: HerdOrientation,
    fence: u64,
}

impl OptimizerGraphImage {
    /// Images the state that source placement may mutate while placing one
    /// level. Traversal always uses the supplied view's shared owner tables.
    pub(crate) fn capture(&mut self, arena: &GraphArena, view: ViewId) {
        self.clear();
        self.valid = self.capture_graph(arena, view).is_some();
        self.seen.clear();
        if !self.valid {
            self.clear();
        }
    }

    fn capture_graph(&mut self, arena: &GraphArena, view: ViewId) -> Option<()> {
        let graph = arena.view(view);
        let containers = arena.containers(view);
        let clusters = arena.clusters(view);
        let sequences = arena.sequences(view);
        self.active_count = graph.nodes.len();
        self.cluster_count = clusters.len();
        for &node in &graph.nodes {
            self.add_node(arena, node)?;
        }
        let mut index = 0;
        while let Some(node) = self.nodes.get(index) {
            index += 1;
            let slot = node.slot;
            if let Some(children) = containers.get(&Some(slot)) {
                for &child in children {
                    self.add_node(arena, child)?;
                }
            }
            if let Some(cluster) = clusters.get(&slot) {
                for &child in &arena.cluster_records.get(cluster.0)?.nodes {
                    self.add_node(arena, child)?;
                }
            }
            if let Some(sequence) = sequences.get(&slot) {
                for &child in &arena.sequence_records.get(sequence.0)?.nodes {
                    self.add_node(arena, child)?;
                }
            }
        }
        for &cluster in clusters.values() {
            self.clusters.push(cluster_image(arena, cluster)?);
        }
        for node in &self.nodes {
            if let Some(herd) = arena.node_state[node.slot].herd {
                self.herds.push(herd_image(arena, herd)?);
            }
        }
        self.costs = routing_cost_image(arena, view);
        Some(())
    }

    fn add_node(&mut self, arena: &GraphArena, slot: usize) -> Option<()> {
        if self.seen.insert(slot) {
            self.nodes.push(node_image(arena, slot)?);
        }
        Some(())
    }

    pub(crate) fn unchanged(&self, arena: &GraphArena, view: ViewId) -> bool {
        let active = &arena.view(view).nodes;
        self.valid
            && self.active_count == active.len()
            && self.cluster_count == arena.clusters(view).len()
            && self.nodes.len() >= active.len()
            && active
                .iter()
                .copied()
                .eq(self.nodes.iter().take(active.len()).map(|node| node.slot))
            && self
                .nodes
                .iter()
                .all(|&stored| node_image(arena, stored.slot) == Some(stored))
            && self
                .clusters
                .iter()
                .all(|&stored| cluster_image(arena, stored.slot) == Some(stored))
            && self
                .herds
                .iter()
                .all(|&stored| herd_image(arena, stored.slot) == Some(stored))
            && routing_cost_image(arena, view) == self.costs
    }

    fn clear(&mut self) {
        self.valid = false;
        self.nodes.clear();
        self.clusters.clear();
        self.herds.clear();
        self.seen.clear();
    }
}

fn node_image(arena: &GraphArena, slot: usize) -> Option<NodeImage> {
    let record = arena.ordered_graph.nodes.get(slot)?;
    let state = arena.node_state.get(slot)?;
    Some(NodeImage {
        slot,
        origin: state.top_left.map(|p| [p.x.to_bits(), p.y.to_bits()]),
        size: [record.width.to_bits(), record.height.to_bits()],
    })
}

fn cluster_image(arena: &GraphArena, slot: ClusterId) -> Option<ClusterImage> {
    let record = arena.cluster_records.get(slot.0)?;
    Some(ClusterImage {
        slot,
        arrangement: record.arrangement,
        desired: record.desired_arrangement,
        padding: record.padding.to_bits(),
    })
}

fn herd_image(arena: &GraphArena, slot: HerdId) -> Option<HerdImage> {
    let record = arena.herd_records.get(slot.0)?;
    Some(HerdImage {
        slot,
        orientation: record.orientation,
        fence: record.value.to_bits(),
    })
}

fn routing_cost_image(arena: &GraphArena, view: ViewId) -> [u64; 2] {
    let costs = arena.view(view).routing_costs;
    [costs.turn.to_bits(), costs.crossing.to_bits()]
}
