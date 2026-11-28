// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/clusters.go.

use std::{cmp::Ordering, collections::HashSet};

use super::{ClusterId, ClusterView, Endpoint, GraphArena, NodeState, SourceEdgeAbduction, ViewId};
use crate::layout_graph::{LayoutNode, Shape, leaf_clusters::Arrangement};
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point};

impl GraphArena {
    /// Creates the vessel and installs it in the shared container and graph
    /// lists. Original nodes retain their graph ownership as hidden members.
    pub(in crate::layout_graph) fn install_cluster(
        &mut self,
        view: ViewId,
        vessel_id: i64,
        mut cluster: ClusterView,
    ) -> Result<ClusterId, Error> {
        let [mut minimum_x, mut minimum_y] = [f64::INFINITY; 2];
        let [mut maximum_width, mut maximum_height] = [0.0_f64; 2];
        for &node in &cluster.nodes {
            if let Some(point) = self.node_state[node].top_left {
                minimum_x = minimum_x.min(point.x);
                minimum_y = minimum_y.min(point.y);
            }
            let record = &self.ordered_graph.nodes[node];
            maximum_width = maximum_width.max(record.width);
            maximum_height = maximum_height.max(record.height);
        }
        if !cluster.fixed_size {
            for &node in &cluster.nodes {
                let record = &mut self.ordered_graph.nodes[node];
                record.width = maximum_width;
                record.height = maximum_height;
            }
        }
        let count = f64::from(u32::try_from(cluster.nodes.len()).map_err(|_| Error::WorkLimit)?);
        let alignment = cluster.arrangement.ok_or(Error::InvalidGraph)?;
        let (width, height) = match alignment {
            Arrangement::Row => (
                maximum_width * count + cluster.padding * (count - 1.0),
                maximum_height,
            ),
            Arrangement::Column => (
                maximum_width,
                maximum_height * count + cluster.padding * (count - 1.0),
            ),
        };
        let top_left = if minimum_x.is_finite() && minimum_y.is_finite() {
            if cluster
                .nodes
                .iter()
                .any(|&node| self.node_state[node].top_left.is_none())
            {
                return Err(Error::InvalidGraph);
            }
            cluster.nodes.sort_by(|&left, &right| {
                let point = |node: usize| {
                    let origin = self.node_state[node].top_left.expect("positioned member");
                    match alignment {
                        Arrangement::Row => origin.x,
                        Arrangement::Column => origin.y,
                    }
                };
                point(left)
                    .partial_cmp(&point(right))
                    .unwrap_or(Ordering::Equal)
            });
            Some(Point {
                x: minimum_x,
                y: minimum_y,
            })
        } else {
            None
        };

        let vessel = self.ordered_graph.nodes.len();
        self.ordered_graph.nodes.push(LayoutNode {
            id: vessel_id,
            input_index: usize::MAX,
            absolute_id: String::new(),
            parent: cluster.container,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width,
            height,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        });
        self.node_state.push(NodeState {
            graph: Some(view),
            top_left,
            is_cluster_vessel: true,
            ..NodeState::default()
        });

        let id = ClusterId(self.cluster_records.len());
        for &node in &cluster.nodes {
            self.node_state[node].cluster = Some(id);
            self.ordered_graph.nodes[node].parent = None;
        }
        let members: HashSet<_> = cluster.nodes.iter().copied().collect();
        let children = self
            .containers_mut(view)
            .entry(cluster.container)
            .or_default();
        children.retain(|node| !members.contains(node));
        children.push(vessel);
        if let Some(parent) = cluster.container {
            self.node_state[parent].is_container = true;
        }
        let active = &mut self.view_mut(view).nodes;
        active.retain(|node| !members.contains(node));
        active.push(vessel);
        cluster.vessel = Some(vessel);
        self.cluster_records.push(cluster);
        self.clusters_mut(view).insert(vessel, id);
        Ok(id)
    }

    /// Rebinds every selected edge in its original graph order, recording each
    /// replaced endpoint separately. Incidence scans consume request work.
    pub(in crate::layout_graph) fn abduct_cluster_edges(
        &mut self,
        cluster: ClusterId,
        edges: &[usize],
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let vessel = self.cluster_records[cluster.0]
            .vessel
            .ok_or(Error::InvalidGraph)?;
        let mut abductions = Vec::new();
        for &edge in edges {
            guard.step().map_err(WorkError::into_layout_error)?;
            let from = self.ordered_graph.edges[edge].from;
            if self.node_state[from].cluster == Some(cluster) {
                self.charge_cluster_incidence(from, vessel, guard)?;
                abductions.push(SourceEdgeAbduction {
                    edge,
                    original_from: Some(from),
                    original_to: None,
                    current_from: Some(vessel),
                    current_to: Some(self.ordered_graph.edges[edge].to),
                });
                self.reconnect_edge(edge, vessel, Endpoint::From);
            }
            let to = self.ordered_graph.edges[edge].to;
            if self.node_state[to].cluster == Some(cluster) {
                self.charge_cluster_incidence(to, vessel, guard)?;
                abductions.push(SourceEdgeAbduction {
                    edge,
                    original_from: None,
                    original_to: Some(to),
                    current_from: Some(self.ordered_graph.edges[edge].from),
                    current_to: Some(vessel),
                });
                self.reconnect_edge(edge, vessel, Endpoint::To);
            }
        }
        self.cluster_records[cluster.0].abductions = abductions;
        guard.finish().map_err(WorkError::into_layout_error)
    }

    fn charge_cluster_incidence(
        &self,
        node: usize,
        vessel: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let count = self.ordered_graph.nodes[node].incident_edges.len()
            + self.ordered_graph.nodes[vessel].incident_edges.len();
        for _ in 0..count {
            guard.step().map_err(WorkError::into_layout_error)?;
        }
        Ok(())
    }
}
