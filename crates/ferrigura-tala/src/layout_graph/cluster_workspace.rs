// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/clusters.go and internal/layoutgraph/{cluster,edge,graph}.go.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::Arrangement;
use super::LayoutGraph;
use super::leaf_clusters::{Endpoint, LeafCluster};
use super::tree_preprocess::TreePreprocess;
use crate::go_rand::GoRand;
use crate::{Error, Point};

mod cleanup;
mod projection;

/// Placement topology keeps authored slots separate from synthetic vessels.
#[derive(Clone, Debug)]
pub(crate) struct ClusterWorkspace {
    pub nodes: Vec<Endpoint>,
    pub edges: Vec<usize>,
    pub containers: Vec<Vec<Endpoint>>,
    pub endpoints: Vec<(Endpoint, Endpoint)>,
    pub authored: Vec<WorkspaceNode>,
    pub clusters: Vec<InstalledCluster>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorkspaceNode {
    pub id: i64,
    pub parent: Option<usize>,
    pub position: Option<Point>,
    pub width: f64,
    pub height: f64,
    pub incident: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct InstalledCluster {
    pub vessel: WorkspaceNode,
    pub container: Option<usize>,
    pub members: Vec<usize>,
    pub arrangement: Arrangement,
    pub desired_arrangement: Arrangement,
    pub padding: f64,
    pub fixed_size: bool,
    pub abductions: Vec<EdgeAbduction>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EdgeAbduction {
    pub edge: usize,
    pub original_source: Option<Endpoint>,
    pub original_target: Option<Endpoint>,
    pub current_source: Endpoint,
    pub current_target: Endpoint,
}

impl ClusterWorkspace {
    /// Installs unpositioned measured leaf clusters, using the pipeline stream
    /// for vessel IDs and independent per-container streams for square axes.
    pub(crate) fn collapse(
        graph: &LayoutGraph,
        trees: &TreePreprocess,
        hierarchy: &[usize],
        seed: i64,
        random: &mut GoRand,
    ) -> Result<Self, Error> {
        let discovered = graph.leaf_clusters(trees, hierarchy)?;
        let mut workspace = Self {
            nodes: trees.nodes.iter().copied().map(Endpoint::Node).collect(),
            edges: trees.edges.clone(),
            containers: trees
                .containers
                .iter()
                .map(|children| children.iter().copied().map(Endpoint::Node).collect())
                .collect(),
            endpoints: graph
                .edges
                .iter()
                .map(|edge| (Endpoint::Node(edge.from), Endpoint::Node(edge.to)))
                .collect(),
            authored: graph
                .nodes
                .iter()
                .zip(&trees.incident)
                .map(|(node, incident)| WorkspaceNode {
                    id: node.id,
                    parent: node.parent,
                    position: None,
                    width: node.width,
                    height: node.height,
                    incident: incident.clone(),
                })
                .collect(),
            clusters: Vec::with_capacity(discovered.clusters.len()),
        };
        // These slots include every visible and tree-detached authored node.
        let mut reserved: HashSet<_> = graph.nodes.iter().map(|node| node.id).collect();
        let mut axes = HashMap::new();
        for cluster in discovered.clusters {
            let orientation = axes
                .entry(cluster.container)
                .or_insert_with(|| GoRand::new(seed));
            let id = reserve_id(&mut reserved, random.int63());
            workspace.add_cluster(graph, cluster, id, orientation)?;
        }
        debug_assert_eq!(workspace.endpoints, discovered.endpoints);
        Ok(workspace)
    }

    /// Visits nested scopes in reverse depth-first order and each scope's
    /// vessels in their stored sibling order.
    pub(crate) fn cluster_rdfs_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.clusters.len());
        let scope = |node| match node {
            None => 0,
            Some(Endpoint::Node(node)) => node + 1,
            Some(Endpoint::Vessel(_)) => unreachable!("container scopes have authored nodes"),
        };
        let containers = super::scope_order::reverse_container_order(
            None,
            |node| self.containers[scope(node)].iter().copied(),
            |node| {
                let members = match node {
                    Endpoint::Node(_) => &[][..],
                    Endpoint::Vessel(cluster) => self.clusters[cluster].members.as_slice(),
                };
                members.iter().copied().map(Endpoint::Node)
            },
            |node| matches!(node, Endpoint::Node(index) if !self.containers[index + 1].is_empty()),
        );
        for container in containers
            .into_iter()
            .map(Some)
            .chain(std::iter::once(None))
        {
            order.extend(self.containers[scope(container)].iter().filter_map(
                |child| match child {
                    Endpoint::Vessel(cluster) => Some(*cluster),
                    Endpoint::Node(_) => None,
                },
            ));
        }
        order
    }

    pub(crate) fn node(&self, endpoint: Endpoint) -> &WorkspaceNode {
        match endpoint {
            Endpoint::Node(index) => &self.authored[index],
            Endpoint::Vessel(index) => &self.clusters[index].vessel,
        }
    }

    pub(crate) fn node_mut(&mut self, endpoint: Endpoint) -> &mut WorkspaceNode {
        match endpoint {
            Endpoint::Node(index) => &mut self.authored[index],
            Endpoint::Vessel(index) => &mut self.clusters[index].vessel,
        }
    }

    fn add_cluster(
        &mut self,
        graph: &LayoutGraph,
        plan: LeafCluster,
        id: i64,
        orientation: &mut GoRand,
    ) -> Result<(), Error> {
        for _ in 0..plan.skipped_square_trials {
            orientation.float64();
        }
        let geometry = plan
            .geometry(graph, || Some(orientation.float64()))
            .ok_or(Error::InvalidGraph)?;
        let index = self.clusters.len();
        let vessel = Endpoint::Vessel(index);
        let members: HashSet<_> = plan.nodes.iter().copied().map(Endpoint::Node).collect();
        self.nodes.push(vessel);
        self.nodes.retain(|node| !members.contains(node));
        let siblings = &mut self.containers[container_slot(plan.container)];
        siblings.push(vessel);
        siblings.retain(|node| !members.contains(node));
        for (&member, [width, height]) in plan.nodes.iter().zip(geometry.member_sizes) {
            let node = &mut self.authored[member];
            node.parent = None;
            node.width = width;
            node.height = height;
        }
        self.clusters.push(InstalledCluster {
            vessel: WorkspaceNode {
                id,
                parent: plan.container,
                position: None,
                width: geometry.width,
                height: geometry.height,
                incident: Vec::new(),
            },
            container: plan.container,
            members: plan.nodes,
            arrangement: geometry.arrangement,
            desired_arrangement: geometry.arrangement,
            padding: geometry.padding,
            fixed_size: plan.fixed_size,
            abductions: Vec::new(),
        });
        for edge in plan.edges {
            let (source, target) = self.endpoints[edge];
            if members.contains(&source) {
                self.clusters[index].abductions.push(EdgeAbduction {
                    edge,
                    original_source: Some(source),
                    original_target: None,
                    current_source: vessel,
                    current_target: target,
                });
                self.reconnect(edge, vessel, false);
            }
            if members.contains(&target) {
                self.clusters[index].abductions.push(EdgeAbduction {
                    edge,
                    original_source: None,
                    original_target: Some(target),
                    current_source: self.endpoints[edge].0,
                    current_target: vessel,
                });
                self.reconnect(edge, vessel, true);
            }
        }
        Ok(())
    }

    fn reconnect(&mut self, edge: usize, new: Endpoint, target: bool) {
        let old = if target {
            self.endpoints[edge].1
        } else {
            self.endpoints[edge].0
        };
        let incident = &mut self.node_mut(old).incident;
        if let Some(slot) = incident.iter().position(|&existing| existing == edge) {
            incident.remove(slot);
        }
        self.node_mut(new).incident.push(edge);
        if target {
            self.endpoints[edge].1 = new;
        } else {
            self.endpoints[edge].0 = new;
        }
    }

    pub(crate) fn capture(&self, graph: &LayoutGraph) -> Capture {
        let id = |endpoint| self.node(endpoint).id.to_string();
        let edge_id = |edge: usize| graph.edges[edge].id.to_string();
        let node_record = |endpoint| {
            let node = self.node(endpoint);
            NodeCapture {
                id: id(endpoint),
                parent: node.parent.map(|parent| id(Endpoint::Node(parent))),
                position: node.position,
                width: node.width,
                height: node.height,
                incident: node.incident.iter().copied().map(edge_id).collect(),
            }
        };
        let mut clusters: Vec<_> = self.clusters.iter().enumerate().collect();
        clusters.sort_by_key(|(_, cluster)| cluster.vessel.id);
        let clusters = clusters
            .into_iter()
            .map(|(index, cluster)| InstalledCapture {
                vessel: node_record(Endpoint::Vessel(index)),
                container: cluster.container.map(|parent| id(Endpoint::Node(parent))),
                members: cluster
                    .members
                    .iter()
                    .map(|&member| node_record(Endpoint::Node(member)))
                    .collect(),
                arrangement: cluster.arrangement,
                desired_arrangement: cluster.desired_arrangement,
                padding: cluster.padding,
                fixed_size: cluster.fixed_size,
                abductions: cluster
                    .abductions
                    .iter()
                    .map(|edge| AbductionCapture {
                        id: edge_id(edge.edge),
                        original_source: edge.original_source.map(id),
                        original_target: edge.original_target.map(id),
                        current_source: id(edge.current_source),
                        current_target: id(edge.current_target),
                    })
                    .collect(),
            })
            .collect();
        let containers = std::iter::once(None)
            .chain(self.nodes.iter().filter_map(|node| {
                if let Endpoint::Node(index) = *node
                    && !graph.nodes[index].children.is_empty()
                {
                    Some(Some(index))
                } else {
                    None
                }
            }))
            .map(|container| ContainerCapture {
                id: container.map(|parent| id(Endpoint::Node(parent))),
                children: self.containers[container_slot(container)]
                    .iter()
                    .copied()
                    .map(id)
                    .collect(),
            })
            .collect();
        Capture {
            nodes: self.nodes.iter().copied().map(node_record).collect(),
            edges: self
                .edges
                .iter()
                .map(|&edge| {
                    let (from, to) = self.endpoints[edge];
                    EdgeCapture {
                        id: edge_id(edge),
                        source: id(from),
                        target: id(to),
                        route: Vec::new(),
                    }
                })
                .collect(),
            containers,
            clusters,
        }
    }
}

fn container_slot(container: Option<usize>) -> usize {
    container.map_or(0, |index| index + 1)
}

fn reserve_id(reserved: &mut HashSet<i64>, draw: u64) -> i64 {
    let mut candidate = i64::try_from(draw).expect("the Go seed stream has 63 bits");
    while !reserved.insert(candidate) {
        candidate = candidate.checked_add(1).unwrap_or(0);
    }
    candidate
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Capture {
    nodes: Vec<NodeCapture>,
    edges: Vec<EdgeCapture>,
    containers: Vec<ContainerCapture>,
    clusters: Vec<InstalledCapture>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
struct NodeCapture {
    id: String,
    parent: Option<String>,
    position: Option<Point>,
    width: f64,
    height: f64,
    incident: Vec<String>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
struct EdgeCapture {
    id: String,
    source: String,
    target: String,
    route: Vec<Point>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
struct ContainerCapture {
    id: Option<String>,
    children: Vec<String>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
#[serde(rename_all = "camelCase")]
struct InstalledCapture {
    vessel: NodeCapture,
    container: Option<String>,
    members: Vec<NodeCapture>,
    arrangement: Arrangement,
    desired_arrangement: Arrangement,
    padding: f64,
    fixed_size: bool,
    abductions: Vec<AbductionCapture>,
}

#[derive(Debug, serde::Deserialize, Serialize)]
#[cfg_attr(test, derive(PartialEq))]
#[serde(rename_all = "camelCase")]
struct AbductionCapture {
    id: String,
    original_source: Option<String>,
    original_target: Option<String>,
    current_source: String,
    current_target: String,
}

#[cfg(test)]
mod tests;
