// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle.go (ResetClusters).

use super::{Endpoint, GraphArena, ViewId};

impl GraphArena {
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
