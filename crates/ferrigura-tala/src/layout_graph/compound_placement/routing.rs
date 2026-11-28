// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/layoutgraph/{graph,layout,node}.go
// and internal/placement/node_placement.go.

use std::collections::HashMap;

use serde::Serialize;

use super::{MAX_NEAR_WORK, ScopePlan, Visit, assign_nears};
use crate::Error;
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
        let plan = ScopePlan::for_topology(graph, &topology, true)?;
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
        let mut near_work = MAX_NEAR_WORK;
        for visit in plan.visits() {
            let Visit::Place { slot, parent } = visit else {
                continue;
            };
            let scope = &plan.scopes[slot];
            let hints = assign_nears(
                graph,
                &node_slots,
                scope,
                plan.inherited(parent),
                &mut near_work,
            )?;
            for hint in hints {
                let links = &mut nears[node_slots[&hint.id]];
                links.extend(hint.nears.into_iter().map(|id| node_slots[&id]));
                links.sort_unstable_by_key(|&index| graph.nodes[index].id);
                links.dedup();
            }
            // Abduction removes the original incidence without changing the
            // parent graph's edge inventory. Restoring appends each rebound
            // endpoint's incidence in the scope's abduction order.
            for abduction in &scope.abductions {
                let edge = edge_slots[&abduction.id];
                for id in [abduction.original_from, abduction.original_to]
                    .into_iter()
                    .flatten()
                {
                    let incident = &mut topology.incident[node_slots[&id]];
                    incident.retain(|&index| index != edge);
                    incident.push(edge);
                }
            }
        }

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
        for &index in &self.edges {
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
