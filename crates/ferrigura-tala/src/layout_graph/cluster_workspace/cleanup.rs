// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/lifecycle.go and internal/layoutgraph/cluster.go.

use super::*;
use crate::layout_graph::body_movement::{Movement, subtree};

impl ClusterWorkspace {
    /// Restores the measured leaves after placement. Active clusters are
    /// expanded in vessel-ID order and keep their routing metadata.
    pub(crate) fn expand(&mut self) -> Result<(), Error> {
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
            self.arrange_members(index)?;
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
        Ok(())
    }

    pub(crate) fn arrange_members(&mut self, index: usize) -> Result<(), Error> {
        let cluster = &self.clusters[index];
        let Some(origin) = cluster.vessel.position else {
            return Ok(());
        };
        let arrangement = cluster.arrangement;
        let padding = cluster.padding;
        let [vessel_width, vessel_height] = [cluster.vessel.width, cluster.vessel.height];
        let mut cursor = match arrangement {
            Arrangement::Row => origin.x,
            Arrangement::Column => origin.y,
        };
        for member in cluster.members.clone() {
            let node = &self.authored[member];
            let span = match arrangement {
                Arrangement::Row => node.width,
                Arrangement::Column => node.height,
            };
            if let Some(current) = node.position {
                let delta = match arrangement {
                    Arrangement::Row => Point {
                        x: cursor - current.x,
                        y: (origin.y + vessel_height / 2.0 - (current.y + node.height / 2.0))
                            .round(),
                    },
                    Arrangement::Column => Point {
                        x: (origin.x + vessel_width / 2.0 - (current.x + node.width / 2.0)).round(),
                        y: cursor - current.y,
                    },
                };
                self.move_positioned_subtree(Endpoint::Node(member), Movement::By(delta))?;
            } else {
                self.authored[member].position = Some(match arrangement {
                    Arrangement::Row => Point {
                        x: cursor,
                        y: (origin.y + vessel_height / 2.0 - node.height / 2.0).round(),
                    },
                    Arrangement::Column => Point {
                        x: (origin.x + vessel_width / 2.0 - node.width / 2.0).round(),
                        y: cursor,
                    },
                });
            }
            cursor += span + padding;
        }
        Ok(())
    }

    fn move_positioned_subtree(&mut self, root: Endpoint, movement: Movement) -> Result<(), Error> {
        let delta = movement.delta(self.node(root).position.ok_or(Error::InvalidGraph)?);
        if delta.x == 0.0 && delta.y == 0.0 {
            return Ok(());
        }
        if let Endpoint::Node(slot) = root
            && self.containers[container_slot(Some(slot))].is_empty()
        {
            let origin = self.authored[slot]
                .position
                .as_mut()
                .expect("checked root position");
            origin.x += delta.x;
            origin.y += delta.y;
            return Ok(());
        }
        let moving = subtree(root, |endpoint| {
            let (children, members) = match endpoint {
                Endpoint::Node(slot) => (
                    self.containers[container_slot(Some(slot))].as_slice(),
                    &[][..],
                ),
                Endpoint::Vessel(cluster) => (&[][..], self.clusters[cluster].members.as_slice()),
            };
            children
                .iter()
                .copied()
                .chain(members.iter().copied().map(Endpoint::Node))
        });
        if moving
            .iter()
            .any(|&node| self.node(node).position.is_none())
        {
            return Err(Error::InvalidGraph);
        }
        for node in moving {
            let origin = self
                .node_mut(node)
                .position
                .as_mut()
                .expect("preflight checked position");
            origin.x += delta.x;
            origin.y += delta.y;
        }
        Ok(())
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

#[cfg(test)]
mod movement_tests;
