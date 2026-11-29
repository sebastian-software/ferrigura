// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle.go.

use super::{ClusterId, Endpoint, GraphArena, NodeState, SourceEdgeAbduction, ViewId};
use crate::Error;
use crate::layout_graph::sequence_advance;

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
mod relayout;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{
    CleanupGroupsScenario, SequenceDefiningEdgesScenario, cleanup_groups_checkpoints,
    sequence_defining_edges_checkpoints,
};
#[cfg(any(test, feature = "oracle-probes"))]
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
        let table = self.clusters(view);
        let mut scope = ViewReset(view);
        match table.len() {
            0 => {}
            1 => {
                let (&vessel, &cluster) = table.iter().next().expect("single cluster");
                self.reset_cluster_rows(std::iter::once((vessel, cluster)), &mut scope);
            }
            _ => {
                let rows: Vec<_> = table.iter().map(|(&vessel, &id)| (vessel, id)).collect();
                self.reset_cluster_rows(rows.into_iter(), &mut scope);
            }
        }
    }

    fn reset_cluster_rows(
        &mut self,
        rows: impl ExactSizeIterator<Item = impl Into<ClusterResetRow>>,
        scope: &mut impl ClusterResetScope,
    ) {
        let count = rows.len();
        if count == 0 {
            return;
        }
        let bulk = count > 1;
        let mut retired = None;
        for row in rows {
            let ClusterResetRow { vessel, cluster } = row.into();
            let Some(cluster) = cluster else {
                continue;
            };
            self.reset_cluster_members(vessel, cluster, scope);
            let Some(vessel) = vessel else {
                continue;
            };
            let neighbors = std::mem::take(&mut self.node_state[vessel].nears);
            for near in neighbors {
                self.node_state[near].nears.remove(&vessel);
            }
            if bulk {
                retired = Some(match retired {
                    None => RetiredVessels::One(vessel),
                    Some(_) => RetiredVessels::Multiple,
                });
            } else {
                scope.filter(self, RetiredVessels::One(vessel));
            }
            self.detach_cluster_vessel(vessel);
        }
        if let Some(retired) = retired {
            scope.filter(self, retired);
        }
        scope.clear_clusters(self);
    }

    fn reset_cluster_members(
        &mut self,
        vessel: Option<usize>,
        cluster: ClusterId,
        scope: &mut impl ClusterResetScope,
    ) {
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
            if let Some(vessel) = vessel {
                member.nears.remove(&vessel);
            } else {
                scope.remove_nil_near(node);
            }
        }
    }

    fn detach_cluster_vessel(&mut self, vessel: usize) {
        self.ordered_graph.nodes[vessel].parent = None;
        self.node_state[vessel].graph = None;
        self.node_state[vessel].is_cluster_vessel = false;
    }
}

// The graph view installs only present keys and records. The reset operation
// also defines how old raw rows behave before a graph enters guarded layout.
struct ClusterResetRow {
    vessel: Option<usize>,
    cluster: Option<ClusterId>,
}

impl From<(usize, ClusterId)> for ClusterResetRow {
    fn from((vessel, cluster): (usize, ClusterId)) -> Self {
        Self {
            vessel: Some(vessel),
            cluster: Some(cluster),
        }
    }
}

#[derive(Clone, Copy)]
enum RetiredVessels {
    One(usize),
    Multiple,
}

impl RetiredVessels {
    fn removes(self, node: usize, states: &[NodeState], has_record: impl FnOnce() -> bool) -> bool {
        match self {
            Self::One(vessel) => vessel == node,
            // The owner check keeps ordinary survivors off the cluster table.
            Self::Multiple => states[node].graph.is_none() && has_record(),
        }
    }
}

trait ClusterResetScope {
    fn filter(&mut self, arena: &mut GraphArena, retired: RetiredVessels);
    fn clear_clusters(&mut self, arena: &mut GraphArena);
    fn remove_nil_near(&mut self, node: usize);
}

struct ViewReset(ViewId);

impl ClusterResetScope for ViewReset {
    fn filter(&mut self, arena: &mut GraphArena, retired: RetiredVessels) {
        let view = self.0;
        let entities = arena.view(view).entities;
        let clusters = arena.tables.clusters.get(entities.clusters);
        let states = &arena.node_state;
        let survives =
            |&node: &usize| !retired.removes(node, states, || clusters.contains_key(&node));
        arena.views[view.0].nodes.retain(survives);
        for children in arena
            .tables
            .containers
            .get_mut(entities.containers)
            .values_mut()
        {
            children.retain(survives);
        }
    }

    fn clear_clusters(&mut self, arena: &mut GraphArena) {
        arena.clusters_mut(self.0).clear();
    }

    fn remove_nil_near(&mut self, _node: usize) {
        // Native Near sets contain only existing arena slots.
    }
}

#[cfg(test)]
mod tests;
