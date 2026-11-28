// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle.go and internal/layoutgraph/cluster.go.

use super::*;

impl ClusterWorkspace {
    /// Restores the measured leaves after placement. Active clusters are
    /// expanded in vessel-ID order and keep their routing metadata.
    pub(crate) fn expand(&mut self) {
        let mut active: Vec<_> = self
            .nodes
            .iter()
            .filter_map(|node| match *node {
                Endpoint::Vessel(cluster) => Some(cluster),
                Endpoint::Node(_) => None,
            })
            .collect();
        active.sort_by_key(|&index| self.clusters[index].vessel.id);
        for index in active {
            self.arrange_members(index);
            let cluster = &self.clusters[index];
            let container = cluster.container;
            let siblings = &mut self.containers[container_slot(container)];
            for &member in &cluster.members {
                self.authored[member].parent = container;
                self.nodes.push(Endpoint::Node(member));
                siblings.push(Endpoint::Node(member));
            }
            for abduction in 0..self.clusters[index].abductions.len() {
                let abduction = self.clusters[index].abductions[abduction];
                if let Some(source) = abduction.original_source {
                    self.reconnect(abduction.edge, source, false);
                }
                if let Some(target) = abduction.original_target {
                    self.reconnect(abduction.edge, target, true);
                }
            }
            let vessel = Endpoint::Vessel(index);
            self.nodes.retain(|&node| node != vessel);
            self.containers[container_slot(container)].retain(|&node| node != vessel);
            self.clusters[index].vessel.parent = None;
        }
    }

    pub(crate) fn arrange_members(&mut self, index: usize) {
        let cluster = &self.clusters[index];
        let Some(origin) = cluster.vessel.position else {
            return;
        };
        let mut cursor = match cluster.arrangement {
            Arrangement::Row => origin.x,
            Arrangement::Column => origin.y,
        };
        for &member in &cluster.members {
            let node = &mut self.authored[member];
            let next = match (cluster.arrangement, node.position) {
                (Arrangement::Row, Some(current)) => Point {
                    x: current.x + (cursor - current.x),
                    y: current.y
                        + (origin.y + cluster.vessel.height / 2.0
                            - (current.y + node.height / 2.0))
                            .round(),
                },
                (Arrangement::Column, Some(current)) => Point {
                    x: current.x
                        + (origin.x + cluster.vessel.width / 2.0 - (current.x + node.width / 2.0))
                            .round(),
                    y: current.y + (cursor - current.y),
                },
                (Arrangement::Row, None) => Point {
                    x: cursor,
                    y: (origin.y + cluster.vessel.height / 2.0 - node.height / 2.0).round(),
                },
                (Arrangement::Column, None) => Point {
                    x: (origin.x + cluster.vessel.width / 2.0 - node.width / 2.0).round(),
                    y: cursor,
                },
            };
            node.position = Some(next);
            cursor += match cluster.arrangement {
                Arrangement::Row => node.width,
                Arrangement::Column => node.height,
            } + cluster.padding;
        }
    }

    // Restore the observable inputs of the standalone cleanup differential.
    // The geometry operation itself receives the ordinary live solver state.
    pub(crate) fn apply_placement_capture(
        &mut self,
        graph: &LayoutGraph,
        placed: Capture,
    ) -> Result<(), Error> {
        let nodes: HashMap<_, _> =
            self.authored
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id.to_string(), Endpoint::Node(index)))
                .chain(self.clusters.iter().enumerate().map(|(index, cluster)| {
                    (cluster.vessel.id.to_string(), Endpoint::Vessel(index))
                }))
                .collect();
        let edges: HashMap<_, _> = graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| (edge.id.to_string(), index))
            .collect();
        let node_slot = |id: &str| nodes.get(id).copied().ok_or(Error::InvalidGraph);
        let edge_slot = |id: &str| edges.get(id).copied().ok_or(Error::InvalidGraph);
        let parent_slot = |id: Option<&str>| {
            id.map(|id| match node_slot(id)? {
                Endpoint::Node(index) => Ok(index),
                Endpoint::Vessel(_) => Err(Error::InvalidGraph),
            })
            .transpose()
        };
        let restore = |node: &mut WorkspaceNode, capture: &NodeCapture| {
            node.parent = parent_slot(capture.parent.as_deref())?;
            node.position = capture.position;
            node.width = capture.width;
            node.height = capture.height;
            node.incident = capture
                .incident
                .iter()
                .map(|id| edge_slot(id))
                .collect::<Result<_, _>>()?;
            Ok::<(), Error>(())
        };

        self.nodes.clear();
        let mut seen_nodes = HashSet::new();
        for record in &placed.nodes {
            let slot = node_slot(&record.id)?;
            if !seen_nodes.insert(slot) {
                return Err(Error::InvalidGraph);
            }
            restore(self.node_mut(slot), record)?;
            self.nodes.push(slot);
        }
        self.edges.clear();
        let mut seen_edges = HashSet::new();
        for record in &placed.edges {
            let slot = edge_slot(&record.id)?;
            if !record.route.is_empty() || !seen_edges.insert(slot) {
                return Err(Error::InvalidGraph);
            }
            self.endpoints[slot] = (node_slot(&record.source)?, node_slot(&record.target)?);
            self.edges.push(slot);
        }
        for children in &mut self.containers {
            children.clear();
        }
        for record in &placed.containers {
            let slot = container_slot(parent_slot(record.id.as_deref())?);
            self.containers[slot] = record
                .children
                .iter()
                .map(|id| node_slot(id))
                .collect::<Result<_, _>>()?;
        }
        let mut seen_clusters = HashSet::new();
        for record in &placed.clusters {
            let Endpoint::Vessel(slot) = node_slot(&record.vessel.id)? else {
                return Err(Error::InvalidGraph);
            };
            if !seen_clusters.insert(slot) {
                return Err(Error::InvalidGraph);
            }
            let cluster = &mut self.clusters[slot];
            restore(&mut cluster.vessel, &record.vessel)?;
            cluster.container = parent_slot(record.container.as_deref())?;
            cluster.arrangement = record.arrangement;
            cluster.desired_arrangement = record.desired_arrangement;
            cluster.padding = record.padding;
            cluster.fixed_size = record.fixed_size;
            let mut members = Vec::new();
            for member in &record.members {
                let Endpoint::Node(index) = node_slot(&member.id)? else {
                    return Err(Error::InvalidGraph);
                };
                if !cluster.members.contains(&index) || members.contains(&index) {
                    return Err(Error::InvalidGraph);
                }
                restore(&mut self.authored[index], member)?;
                members.push(index);
            }
            if members.len() != cluster.members.len() {
                return Err(Error::InvalidGraph);
            }
            cluster.members = members;
        }
        if seen_clusters.len() != self.clusters.len() {
            return Err(Error::InvalidGraph);
        }
        Ok(())
    }
}
