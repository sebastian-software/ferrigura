// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use std::collections::{HashMap, HashSet};

use crate::layout_graph::{
    LayoutGraph,
    cluster_workspace::ClusterWorkspace,
    leaf_clusters::Endpoint,
    ordinary_placement::{Projection, apply_positions, positions},
    ordinary_trees::{TreeAttachment, place_ordinary_trees},
    tree_preprocess::TreePreprocess,
};
use crate::{Error, Graph, NodeGeometry};

pub(super) struct ScopeTrees<'a> {
    authored: &'a LayoutGraph,
    forest: &'a TreePreprocess,
    core: &'a ClusterWorkspace,
    nodes: HashMap<i64, Endpoint>,
    edges: HashMap<i64, usize>,
}

pub(super) struct RestoredTrees {
    pub bodies: Vec<NodeGeometry>,
    pub ordered_members: Vec<usize>,
    pub ordered_edges: Vec<usize>,
    pub owner_order: Vec<TreeAttachment>,
}

impl<'a> ScopeTrees<'a> {
    pub(super) fn new(
        authored: &'a LayoutGraph,
        forest: &'a TreePreprocess,
        core: &'a ClusterWorkspace,
    ) -> Self {
        Self {
            authored,
            forest,
            core,
            nodes: core
                .nodes
                .iter()
                .map(|&node| (core.node(node).id, node))
                .collect(),
            edges: authored
                .edges
                .iter()
                .enumerate()
                .map(|(index, edge)| (edge.id, index))
                .collect(),
        }
    }

    /// Reserves slots for authored tree geometry without adding the dormant
    /// nodes to any placement scope. Actual child order is installed on restore.
    pub(super) fn geometry(&self) -> Result<(LayoutGraph, Graph), Error> {
        let mut reserved = self.core.clone();
        let active: HashSet<_> = self.forest.nodes.iter().copied().collect();
        for (node, tree) in self.forest.members.iter().enumerate() {
            if !active.contains(&node)
                && let Some(edge) = tree.sentinel_edge
            {
                let parent = reserved.authored[node].parent;
                let endpoint = Endpoint::Node(node);
                reserved.nodes.push(endpoint);
                reserved.edges.push(edge);
                install_member(&mut reserved, parent, endpoint, edge);
            }
        }
        let mut graph = reserved.project_layout(self.authored)?;
        graph.roots.truncate(self.core.containers[0].len());
        for (node, &endpoint) in graph.nodes.iter_mut().zip(&self.core.nodes) {
            if let Endpoint::Node(index) = endpoint {
                node.children
                    .truncate(self.core.containers[index + 1].len());
            }
        }
        Ok((graph, Projection::new(self.authored, &reserved)?.graph))
    }

    pub(super) fn restore(
        &self,
        root: Option<i64>,
        ids: &[i64],
        edges: impl Iterator<Item = i64>,
        bodies: &[NodeGeometry],
    ) -> Result<Option<RestoredTrees>, Error> {
        let mut nodes = ids.iter().map(|id| self.nodes[id]);
        if !nodes.any(|node| match node {
            Endpoint::Node(index) => !self.forest.tree_roots[index].is_empty(),
            Endpoint::Vessel(_) => false,
        }) {
            return Ok(None);
        }
        let container = root
            .map(|id| match self.nodes[&id] {
                Endpoint::Node(index) => Ok(index),
                Endpoint::Vessel(_) => Err(Error::InvalidGraph),
            })
            .transpose()?;
        let mut scoped = self.core.clone();
        scoped.nodes = ids.iter().map(|id| self.nodes[id]).collect();
        scoped.edges = edges.map(|id| self.edges[&id]).collect();
        let active_nodes: HashSet<_> = scoped.nodes.iter().copied().collect();
        let active_edges: HashSet<_> = scoped.edges.iter().copied().collect();
        if scoped.edges.iter().any(|&edge| {
            let (from, to) = scoped.endpoints[edge];
            !active_nodes.contains(&from) || !active_nodes.contains(&to)
        }) {
            // Scope abductions can rebind an endpoint before optimization.
            // This tree transition requires those effective endpoints.
            return Err(Error::UnsupportedGraph);
        }
        for node in scoped.nodes.clone() {
            scoped
                .node_mut(node)
                .incident
                .retain(|edge| active_edges.contains(edge));
        }
        apply_positions(&mut scoped, bodies)?;
        let placed =
            place_ordinary_trees(self.authored, self.forest, &mut scoped, container, false)?;
        let ordered_members = scoped.nodes[ids.len()..]
            .iter()
            .map(|node| match node {
                Endpoint::Node(index) => Ok(*index),
                Endpoint::Vessel(_) => Err(Error::InvalidGraph),
            })
            .collect::<Result<_, _>>()?;
        let ordered_edges = scoped.edges[active_edges.len()..].to_vec();
        Ok(Some(RestoredTrees {
            bodies: positions(&scoped)?,
            ordered_members,
            ordered_edges,
            owner_order: placed.attachments,
        }))
    }

    pub(super) fn node_id(&self, authored: usize) -> i64 {
        self.authored.nodes[authored].id
    }

    pub(super) fn is_sentinel(&self, id: i64) -> bool {
        matches!(self.nodes.get(&id), Some(Endpoint::Node(index)) if !self.forest.tree_roots[*index].is_empty())
    }

    pub(super) fn edge_id(&self, authored: usize) -> i64 {
        self.authored.edges[authored].id
    }
}

/// Publishes restored children and incidences in local placement order,
/// then appends the owner's independently ordered graph nodes and edges.
pub(super) fn publish(grouped: &mut ClusterWorkspace, scopes: &[RestoredScope]) {
    for scope in scopes {
        for (&node, &edge) in scope.members.iter().zip(&scope.edges) {
            let parent = grouped.authored[node].parent;
            install_member(grouped, parent, Endpoint::Node(node), edge);
        }
        for attachment in &scope.owner_order {
            grouped.nodes.push(Endpoint::Node(attachment.node));
            grouped.edges.push(attachment.edge);
        }
    }
}

#[derive(Default)]
pub(super) struct RestoredScope {
    pub members: Vec<usize>,
    pub edges: Vec<usize>,
    pub owner_order: Vec<TreeAttachment>,
}

fn install_member(
    grouped: &mut ClusterWorkspace,
    parent: Option<usize>,
    node: Endpoint,
    edge: usize,
) {
    grouped.containers[parent.map_or(0, |slot| slot + 1)].push(node);
    let (from, to) = grouped.endpoints[edge];
    grouped.node_mut(from).incident.push(edge);
    grouped.node_mut(to).incident.push(edge);
}
