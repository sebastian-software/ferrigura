// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/preflight.go.

use std::collections::{HashMap, HashSet};

use super::{GraphJsonError as Error, wire};
use crate::layout_graph::{MAX_EDGES, MAX_NODES, source_views::preflight::REFERENCE_LIMIT};
use crate::limits::{
    Cancellation, MAX_ENGINE_WORK_UNITS, MAX_POSITIONED_ROUTE_POINTS, MAX_TOPOLOGY_DEPTH, WorkGuard,
};

const STAGE: &str = "DeserializeGraph preflight";
const WORK_LIMIT: i64 = 8_000_000;

pub(super) fn validate(graph: &wire::Graph, cancellation: Cancellation<'_>) -> Result<(), Error> {
    let mut guard = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
    guard.set_limit(WORK_LIMIT);
    if graph.nodes.len() > MAX_NODES {
        return Err(limit("node records", MAX_NODES));
    }
    if graph.edges.len() > MAX_EDGES {
        return Err(limit("edge records", MAX_EDGES));
    }
    Inventory::new(guard).walk(graph)
}

struct Inventory<'a, 'c> {
    guard: WorkGuard<'c>,
    node_records: usize,
    edge_records: usize,
    references: usize,
    route_points: usize,
    nodes: HashMap<wire::Id, &'a wire::Node>,
    edges: HashMap<wire::Id, &'a wire::Edge>,
    effective_edges: HashMap<wire::Id, wire::Id>,
}

impl<'a, 'c> Inventory<'a, 'c> {
    fn new(guard: WorkGuard<'c>) -> Self {
        Self {
            guard,
            node_records: 0,
            edge_records: 0,
            references: 0,
            route_points: 0,
            nodes: HashMap::new(),
            edges: HashMap::new(),
            effective_edges: HashMap::new(),
        }
    }

    fn walk(&mut self, graph: &'a wire::Graph) -> Result<(), Error> {
        for (count, kind) in [
            (graph.containers.len(), "container map"),
            (graph.hubs.len(), "hub map"),
            (graph.clusters.len(), "cluster map"),
            (graph.sequences.len(), "sequence map"),
            (graph.cluster_vessels.len(), "cluster vessel map"),
            (graph.sequence_vessels.len(), "sequence vessel map"),
            (graph.trees.len(), "tree map"),
            (graph.hierarchies.len(), "hierarchy list"),
            (graph.directions.len(), "direction map"),
        ] {
            self.refs(count, kind)?;
        }
        let mut top_level_nodes = HashSet::with_capacity(graph.nodes.len());
        for (index, node) in graph.nodes.iter().enumerate() {
            if !top_level_nodes.insert(node.id) {
                return Err(Error::invalid(format!(
                    "TALA DeserializeGraph has duplicate node ID {} in top-level records",
                    node.id
                )));
            }
            self.node(node, &format!("node {index}"))?;
        }
        let mut top_level_edges = HashSet::with_capacity(graph.edges.len());
        for (index, edge) in graph.edges.iter().enumerate() {
            if !top_level_edges.insert(edge.id) {
                return Err(Error::invalid(format!(
                    "TALA DeserializeGraph has duplicate edge ID {} in top-level records",
                    edge.id
                )));
            }
            self.edge(edge, &format!("edge {index}"))?;
        }
        for (&id, children) in &graph.containers {
            self.guard.step()?;
            self.refs(children.len(), &format!("container {id}"))?;
        }
        for (&id, spokes) in &graph.hubs {
            self.guard.step()?;
            self.refs(spokes.len(), &format!("hub {id}"))?;
        }
        for (&id, node) in &graph.cluster_vessels {
            self.node(node, &format!("cluster vessel {id}"))?;
        }
        for (&id, node) in &graph.sequence_vessels {
            self.node(node, &format!("sequence vessel {id}"))?;
        }
        for (&id, cluster) in &graph.clusters {
            self.group(
                "cluster",
                id,
                cluster.container,
                cluster.nodes.len(),
                cluster.edge_abductions.len(),
            )?;
        }
        for (&id, sequence) in &graph.sequences {
            self.group(
                "sequence",
                id,
                sequence.container,
                sequence.nodes.len(),
                sequence.edge_abductions.len(),
            )?;
        }
        self.tree_forest(&graph.trees, &top_level_nodes)?;
        let mut hierarchy_owners = HashMap::new();
        for (index, hierarchy) in graph.hierarchies.iter().enumerate() {
            self.guard.step()?;
            self.refs(hierarchy.levels.len(), &format!("hierarchy {index}"))?;
            for &id in hierarchy.levels.keys() {
                if let Some(previous) = hierarchy_owners.insert(id, index) {
                    return Err(Error::invalid(format!(
                        "TALA DeserializeGraph hierarchy node {id} appears in both hierarchy {previous} and hierarchy {index}"
                    )));
                }
            }
        }
        self.guard.finish()?;
        Ok(())
    }

    fn group(
        &mut self,
        kind: &str,
        id: wire::Id,
        container: wire::Id,
        members: usize,
        links: usize,
    ) -> Result<(), Error> {
        self.guard.step()?;
        if container == id {
            return Err(Error::invalid(format!(
                "TALA DeserializeGraph {kind} {id} cannot contain itself"
            )));
        }
        self.refs(members.saturating_add(links), &format!("{kind} {id}"))
    }

    fn refs(&mut self, count: usize, kind: &str) -> Result<(), Error> {
        bounded(
            &self.guard,
            &mut self.references,
            count,
            REFERENCE_LIMIT,
            &format!("{kind} references"),
        )
    }

    fn node(&mut self, node: &'a wire::Node, location: &str) -> Result<(), Error> {
        self.guard.step()?;
        bounded(
            &self.guard,
            &mut self.node_records,
            1,
            MAX_NODES,
            "node records",
        )?;
        if node.id == 0 {
            return Err(Error::invalid(format!(
                "TALA DeserializeGraph {location} uses reserved node ID 0"
            )));
        }
        if let Some(&previous) = self.nodes.get(&node.id) {
            if previous != node {
                return Err(Error::invalid(format!(
                    "TALA DeserializeGraph node ID {} has inconsistent repeated records",
                    node.id
                )));
            }
        } else {
            self.nodes.insert(node.id, node);
        }
        self.refs(node.nears.as_ref().map_or(0, Vec::len), location)
    }

    fn edge(&mut self, edge: &'a wire::Edge, location: &str) -> Result<(), Error> {
        self.guard.step()?;
        bounded(
            &self.guard,
            &mut self.edge_records,
            1,
            MAX_EDGES,
            "edge records",
        )?;
        if edge.id == 0 {
            return Err(Error::invalid(format!(
                "TALA DeserializeGraph {location} uses reserved serialized edge ID 0"
            )));
        }
        if let Some(effective) = edge.original_id {
            if edge.id >= 0 || effective != 0 {
                return Err(Error::invalid(format!(
                    "TALA DeserializeGraph {location} has invalid original edge ID {effective} for serialized ID {}",
                    edge.id
                )));
            }
        } else if let Some(previous) = self.effective_edges.insert(edge.id, edge.id) {
            debug_assert_eq!(previous, edge.id);
        }
        if let Some(&previous) = self.edges.get(&edge.id) {
            if previous != edge {
                return Err(Error::invalid(format!(
                    "TALA DeserializeGraph edge ID {} has inconsistent repeated records",
                    edge.id
                )));
            }
        } else {
            self.edges.insert(edge.id, edge);
        }
        bounded(
            &self.guard,
            &mut self.route_points,
            edge.points.as_ref().map_or(0, Vec::len),
            MAX_POSITIONED_ROUTE_POINTS,
            "route points",
        )
    }

    fn tree_forest(
        &mut self,
        forest: &'a std::collections::BTreeMap<wire::Id, Vec<wire::Tree>>,
        top_level: &HashSet<wire::Id>,
    ) -> Result<(), Error> {
        let mut owners = HashMap::new();
        for (&root, trees) in forest {
            self.refs(trees.len(), &format!("tree root {root}"))?;
            let mut stack: Vec<_> = trees
                .iter()
                .enumerate()
                .rev()
                .map(|(index, tree)| (tree, 1, format!("tree {root}[{index}]")))
                .collect();
            while let Some((tree, depth, location)) = stack.pop() {
                self.guard.step()?;
                if depth > MAX_TOPOLOGY_DEPTH {
                    return Err(Error::invalid(format!(
                        "TALA DeserializeGraph tree depth exceeds limit {MAX_TOPOLOGY_DEPTH}"
                    )));
                }
                let id = tree.node.id;
                if let Some(previous) = owners.get(&id) {
                    return Err(Error::invalid(format!(
                        "TALA DeserializeGraph tree node {id} has more than one tree owner ({previous} and {location})"
                    )));
                }
                if self.nodes.contains_key(&id) && !top_level.contains(&id) {
                    return Err(Error::invalid(format!(
                        "TALA DeserializeGraph tree node {id} repeats a non-top-level node record"
                    )));
                }
                self.node(&tree.node, &format!("{location} node"))?;
                self.edge(&tree.sentinel_edge, &format!("{location} sentinel edge"))?;
                self.refs(tree.children.len(), &format!("{location} children"))?;
                stack.extend(
                    tree.children.iter().enumerate().rev().map(|(index, tree)| {
                        (tree, depth + 1, format!("{location} child {index}"))
                    }),
                );
                owners.insert(id, location);
            }
        }
        Ok(())
    }
}

fn bounded(
    guard: &WorkGuard<'_>,
    total: &mut usize,
    count: usize,
    max: usize,
    kind: &str,
) -> Result<(), Error> {
    *total = total
        .checked_add(count)
        .filter(|&total| total <= max)
        .ok_or_else(|| limit(kind, max))?;
    guard.check()?;
    Ok(())
}

fn limit(kind: &str, max: usize) -> Error {
    Error::invalid(format!("TALA DeserializeGraph {kind} exceed limit {max}"))
}
