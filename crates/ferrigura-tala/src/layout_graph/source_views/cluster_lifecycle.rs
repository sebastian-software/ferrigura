// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle.go.

use super::{Endpoint, GraphArena, SourceEdgeAbduction, ViewId};
use crate::Error;
use crate::layout_graph::source_sequences::sequence_advance;

mod proof;
mod relayout;
pub use proof::{
    CleanupGroupsScenario, SequenceDefiningEdgesScenario, cleanup_groups_checkpoints,
    sequence_defining_edges_checkpoints,
};
pub use relayout::source_reset_clusters_relayout_checkpoints;

impl GraphArena {
    pub(crate) fn cleanup_source_groups(&mut self, view: ViewId) -> Result<(), Error> {
        let mut clusters: Vec<_> = self.clusters(view).keys().copied().collect();
        clusters.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        for vessel in clusters {
            let group = self.clusters(view)[&vessel];
            self.arrange_cluster_geometry(group)?;
            let record = &self.cluster_records[group.0];
            self.restore_source_group(
                view,
                vessel,
                record.container,
                &record.nodes.clone(),
                &record.abductions.clone(),
            );
        }

        let mut sequences: Vec<_> = self.sequences(view).keys().copied().collect();
        sequences.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        for vessel in sequences {
            let group = self.sequences(view)[&vessel];
            let record = &self.sequence_records[group.0];
            if let Some(mut position) = self.node_state[vessel].top_left {
                for &node in &record.nodes {
                    self.node_state[node].top_left = Some(position);
                    position.x += sequence_advance(self.ordered_graph.nodes[node].width);
                }
            }
            self.restore_source_group(
                view,
                vessel,
                record.container,
                &record.nodes.clone(),
                &record.abductions.clone(),
            );
        }

        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            self.node_state[node].herd = None;
        }
        Ok(())
    }

    fn restore_source_group(
        &mut self,
        view: ViewId,
        vessel: usize,
        container: Option<usize>,
        nodes: &[usize],
        abductions: &[SourceEdgeAbduction],
    ) {
        for &node in nodes {
            self.view_mut(view).nodes.push(node);
            self.containers_mut(view)
                .entry(container)
                .or_default()
                .push(node);
            self.ordered_graph.nodes[node].parent = container;
            self.node_state[node].graph = Some(view);
            if let Some(parent) = container {
                self.node_state[parent].is_container = true;
            }
        }

        for abduction in abductions {
            if let Some(node) = abduction.original_from {
                self.reconnect_edge(abduction.edge, node, Endpoint::From);
            }
            if let Some(node) = abduction.original_to {
                self.reconnect_edge(abduction.edge, node, Endpoint::To);
            }
        }

        let mut neighbors: Vec<_> = self.node_state[vessel].nears.iter().copied().collect();
        neighbors.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        for near in neighbors {
            self.node_state[near].nears.remove(&vessel);
            for &node in nodes {
                if near != node {
                    self.node_state[near].nears.insert(node);
                    self.node_state[node].nears.insert(near);
                }
            }
        }
        self.node_state[vessel].nears.clear();
        self.view_mut(view).nodes.retain(|&node| node != vessel);
        self.containers_mut(view)
            .entry(container)
            .or_default()
            .retain(|&node| node != vessel);
        self.ordered_graph.nodes[vessel].parent = None;
        self.node_state[vessel].graph = None;
    }

    pub(crate) fn reset_clusters(&mut self, view: ViewId) {
        let entities = self.view(view).entities;
        let clusters = self.tables.clusters.get(entities.clusters);
        if clusters.is_empty() {
            return;
        }
        let retiring = clusters.clone();
        for (&vessel, &cluster) in &retiring {
            for index in 0..self.cluster_records[cluster.0].abductions.len() {
                let abduction = self.cluster_records[cluster.0].abductions[index];
                if let Some(node) = abduction.original_from {
                    self.reconnect_edge(abduction.edge, node, Endpoint::From);
                }
                if let Some(node) = abduction.original_to {
                    self.reconnect_edge(abduction.edge, node, Endpoint::To);
                }
            }
            for &node in &self.cluster_records[cluster.0].nodes {
                let member = &mut self.node_state[node];
                if member.cluster == Some(cluster) {
                    member.cluster = None;
                }
                member.nears.remove(&vessel);
            }
            let neighbors = std::mem::take(&mut self.node_state[vessel].nears);
            for near in neighbors {
                self.node_state[near].nears.remove(&vessel);
            }
            self.ordered_graph.nodes[vessel].parent = None;
            self.node_state[vessel].graph = None;
            self.node_state[vessel].is_cluster_vessel = false;
        }
        self.view_mut(view)
            .nodes
            .retain(|slot| !retiring.contains_key(slot));
        for children in self
            .tables
            .containers
            .get_mut(entities.containers)
            .values_mut()
        {
            children.retain(|slot| !retiring.contains_key(slot));
        }
        self.tables.clusters.get_mut(entities.clusters).clear();
    }
}

#[cfg(test)]
mod tests;
