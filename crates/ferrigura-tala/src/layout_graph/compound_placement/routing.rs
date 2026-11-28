// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/layoutgraph/{graph,layout,node}.go
// and internal/placement/node_placement.go.

use std::collections::HashMap;

use serde::Serialize;

use super::{MAX_NEAR_WORK, ScopePlan, Visit, assign_nears};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::cluster_workspace::ClusterWorkspace;
use crate::layout_graph::leaf_clusters::Endpoint;
use crate::layout_graph::tree_preprocess::TreePreprocess;
use crate::layout_graph::{Component, LayoutGraph};

const MAX_SPLIT_WORK: usize = 61_440_000;

/// Canonical node and edge slots, ordered as they appear after placement and
/// in the later routing split. The children table starts with the root list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CompoundRoutingOrder {
    pub nodes: Vec<usize>,
    pub edges: Vec<usize>,
    pub parents: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    pub containers: Vec<usize>,
    pub incident: Vec<Vec<usize>>,
    pub subgraphs: Vec<Component>,
}

impl CompoundRoutingOrder {
    pub(crate) fn new(graph: &LayoutGraph) -> Result<Self, Error> {
        let mut topology = graph.tree_preprocess()?;
        if !graph.leaf_clusters(&topology, &[])?.clusters.is_empty() {
            // With one vessel its generated ID cannot change expansion order.
            let mut workspace =
                ClusterWorkspace::collapse(graph, &topology, &[], 1, &mut GoRand::new(1))?;
            if workspace.clusters.len() != 1 {
                return Err(Error::UnsupportedGraph);
            }
            return Self::restored_grouped(graph, topology, &mut workspace);
        }
        let plan = ScopePlan::after_grouping(graph, &topology, true)?;
        let nears = restore_scopes(graph, &plan, |node, edge| {
            append_incidence(&mut topology.incident[node], edge);
        })?;
        Self::restored(graph, topology, nears)
    }

    pub(in crate::layout_graph) fn restored_grouped(
        graph: &LayoutGraph,
        mut topology: TreePreprocess,
        grouped: &mut ClusterWorkspace,
    ) -> Result<Self, Error> {
        let nears = restore_grouped(graph, &mut topology, grouped)?;
        Self::restored(graph, topology, nears)
    }

    fn restored(
        graph: &LayoutGraph,
        topology: TreePreprocess,
        nears: Vec<Vec<usize>>,
    ) -> Result<Self, Error> {
        let parents: Vec<_> = graph.nodes.iter().map(|node| node.parent).collect();
        let ancestors: Vec<Vec<_>> = parents
            .iter()
            .map(|&parent| std::iter::successors(parent, |&node| parents[node]).collect())
            .collect();
        let containers = topology
            .container_order()
            .into_iter()
            .filter_map(|index| index.checked_sub(1))
            .collect();
        let mut result = Self {
            nodes: topology.nodes,
            edges: topology.edges,
            parents,
            children: topology.containers,
            containers,
            incident: topology.incident,
            subgraphs: Vec::new(),
        };
        result.subgraphs = result.split(graph, &ancestors, &nears)?;
        Ok(result)
    }

    fn split(
        &self,
        graph: &LayoutGraph,
        ancestors: &[Vec<usize>],
        nears: &[Vec<usize>],
    ) -> Result<Vec<Component>, Error> {
        let mut subgraphs = Vec::new();
        let mut partition = vec![None; self.nodes.len()];
        let mut work = MAX_SPLIT_WORK;
        for &start in &self.nodes {
            if partition[start].is_some() {
                continue;
            }
            let group = subgraphs.len();
            let mut seen = vec![false; self.nodes.len()];
            let mut queue = vec![start];
            seen[start] = true;
            let mut next = 0;
            let mut nodes = Vec::new();
            while let Some(&node) = queue.get(next) {
                next += 1;
                work = work
                    .checked_sub(
                        1 + self.incident[node].len() + nears[node].len() + self.nodes.len(),
                    )
                    .ok_or(Error::WorkLimit)?;
                if partition[node].is_none() {
                    partition[node] = Some(group);
                    nodes.push(node);
                }
                let mut enqueue = |index: usize| {
                    if !seen[index] {
                        seen[index] = true;
                        queue.push(index);
                    }
                };
                for &edge in &self.incident[node] {
                    let edge = &graph.edges[edge];
                    enqueue(if edge.from == node {
                        edge.to
                    } else {
                        edge.from
                    });
                }
                // Go matches Near containers against the traversal's start,
                // and reaches ancestors and descendants in full graph order.
                for &near in &nears[node] {
                    if self.parents[near] == self.parents[start] {
                        enqueue(near);
                    }
                }
                for &other in &self.nodes {
                    if ancestors[node].contains(&other) || ancestors[other].contains(&node) {
                        enqueue(other);
                    }
                }
            }
            subgraphs.push(Component {
                nodes,
                edges: Vec::new(),
            });
        }
        let mut routed = vec![false; graph.edges.len()];
        for &index in &self.edges {
            if std::mem::replace(&mut routed[index], true) {
                continue;
            }
            let edge = &graph.edges[index];
            let [a, b] = [partition[edge.from], partition[edge.to]];
            if let Some(a) = a {
                subgraphs[a].edges.push(index);
            }
            if let Some(b) = b
                && Some(b) != a
            {
                subgraphs[b].edges.push(index);
            }
        }
        Ok(subgraphs)
    }
}

fn restore_grouped(
    graph: &LayoutGraph,
    topology: &mut TreePreprocess,
    workspace: &mut ClusterWorkspace,
) -> Result<Vec<Vec<usize>>, Error> {
    let detached = if topology.nodes.len() != graph.nodes.len() {
        if workspace.edges.len() != graph.edges.len() {
            return Err(Error::UnsupportedGraph);
        }
        Some(without_restored_trees(graph, topology, workspace))
    } else {
        None
    };
    let preparation = detached.as_ref().unwrap_or(workspace);
    let collapsed = preparation.project_layout(graph)?;
    let plan = ScopePlan::after_grouping_with_sentinels(
        &collapsed,
        &TreePreprocess::from_authored(&collapsed),
        true,
        &preparation.projected_tree_sentinels(topology),
    )?;
    let endpoints = preparation.nodes.clone();
    let edges = preparation.edges.clone();
    let hints = restore_scopes(&collapsed, &plan, |node, edge| {
        append_incidence(
            &mut workspace.node_mut(endpoints[node]).incident,
            edges[edge],
        );
    })?;
    let mut nears = vec![Vec::new(); graph.nodes.len()];
    let mut work = MAX_NEAR_WORK;
    for (index, links) in hints.iter().enumerate() {
        let from = restored_members(&endpoints[index], workspace);
        for &near in links {
            let to = restored_members(&endpoints[near], workspace);
            work = work
                .checked_sub(from.len().saturating_mul(to.len()))
                .ok_or(Error::WorkLimit)?;
            for &owner in from {
                nears[owner].extend(to.iter().copied());
            }
        }
    }
    workspace.expand()?;
    let authored = |endpoint: Endpoint| match endpoint {
        Endpoint::Node(index) => Ok(index),
        Endpoint::Vessel(_) => Err(Error::InvalidGraph),
    };
    topology.nodes = workspace
        .nodes
        .iter()
        .copied()
        .map(authored)
        .collect::<Result<_, _>>()?;
    topology.edges.clone_from(&workspace.edges);
    topology.containers = workspace
        .containers
        .iter()
        .map(|children| {
            children
                .iter()
                .copied()
                .map(authored)
                .collect::<Result<_, _>>()
        })
        .collect::<Result<_, _>>()?;
    topology.incident = workspace
        .authored
        .iter()
        .map(|node| node.incident.clone())
        .collect();
    for neighbors in &mut nears {
        neighbors.sort_unstable_by_key(|&slot| graph.nodes[slot].id);
        neighbors.dedup();
    }
    Ok(nears)
}

fn without_restored_trees(
    graph: &LayoutGraph,
    topology: &TreePreprocess,
    workspace: &ClusterWorkspace,
) -> ClusterWorkspace {
    let mut retained_nodes = vec![false; graph.nodes.len()];
    let mut retained_edges = vec![false; graph.edges.len()];
    for &node in &topology.nodes {
        retained_nodes[node] = true;
    }
    for &edge in &topology.edges {
        retained_edges[edge] = true;
    }
    let retain_node = |node: &Endpoint| match *node {
        Endpoint::Node(index) => retained_nodes[index],
        Endpoint::Vessel(_) => true,
    };
    let mut preparation = workspace.clone();
    preparation.nodes.retain(retain_node);
    preparation.edges.retain(|&edge| retained_edges[edge]);
    for children in &mut preparation.containers {
        children.retain(retain_node);
    }
    for node in preparation.nodes.clone() {
        preparation
            .node_mut(node)
            .incident
            .retain(|&edge| retained_edges[edge]);
    }
    preparation
}

fn restored_members<'a>(endpoint: &'a Endpoint, workspace: &'a ClusterWorkspace) -> &'a [usize] {
    match endpoint {
        Endpoint::Node(node) => std::slice::from_ref(node),
        Endpoint::Vessel(cluster) => &workspace.clusters[*cluster].members,
    }
}

fn append_incidence(incident: &mut Vec<usize>, edge: usize) {
    incident.retain(|&index| index != edge);
    incident.push(edge);
}

fn restore_scopes(
    graph: &LayoutGraph,
    plan: &ScopePlan,
    mut restore: impl FnMut(usize, usize),
) -> Result<Vec<Vec<usize>>, Error> {
    let node_slots: HashMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id, i))
        .collect();
    let edge_slots: HashMap<_, _> = graph
        .edges
        .iter()
        .enumerate()
        .map(|(i, edge)| (edge.id, i))
        .collect();
    let mut nears = vec![Vec::new(); graph.nodes.len()];
    let mut work = MAX_NEAR_WORK;
    for visit in plan.visits() {
        let Visit::Place { slot, parent } = visit else {
            continue;
        };
        let scope = &plan.scopes[slot];
        for hint in assign_nears(graph, &node_slots, scope, plan.inherited(parent), &mut work)? {
            let links = &mut nears[node_slots[&hint.id]];
            links.extend(hint.nears.into_iter().map(|id| node_slots[&id]));
            links.sort_unstable_by_key(|&index| graph.nodes[index].id);
            links.dedup();
        }
        // Restoring a scoped edge appends each rebound endpoint's incidence.
        for abduction in &scope.abductions {
            let edge = edge_slots[&abduction.id];
            for id in [abduction.original_from, abduction.original_to]
                .into_iter()
                .flatten()
            {
                restore(node_slots[&id], edge);
            }
        }
    }
    Ok(nears)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_retains_the_first_reference_to_each_routing_edge() {
        let input = serde_json::from_str(
            r#"{
                "nodes":[
                    {"id":"from","shape":"rect","isGroup":false,"width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0},
                    {"id":"to","shape":"rect","isGroup":false,"width":10,"height":10,"label":"","labelWidth":0,"labelHeight":0}
                ],
                "edges":[
                    {"id":"edge","source":"from","target":"to","sourceArrow":false,"targetArrow":true,"label":"","labelWidth":0,"labelHeight":0}
                ]
            }"#,
        ).unwrap();
        let graph = LayoutGraph::translate(&input).unwrap();
        let mut order = CompoundRoutingOrder {
            nodes: vec![0, 1],
            edges: vec![0],
            parents: vec![None, None],
            children: vec![vec![0, 1], vec![], vec![]],
            containers: vec![],
            incident: vec![vec![0], vec![0]],
            subgraphs: vec![],
        };
        order.edges.push(0);
        let split = order
            .split(&graph, &[vec![], vec![]], &[vec![], vec![]])
            .unwrap();
        assert_eq!(split.len(), 1);
        assert_eq!(split[0].edges, [0]);
    }
}
