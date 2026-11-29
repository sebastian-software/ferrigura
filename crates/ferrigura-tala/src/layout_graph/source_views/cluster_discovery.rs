// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/cluster_discovery.go.

use std::collections::{HashMap, HashSet};

use super::{GraphArena, SequenceId, ViewId};
use crate::Error;
use crate::layout_graph::{LayoutEdge, MAX_NODES};
use crate::limits::{WorkError, WorkGuard};

#[derive(Debug, Default)]
pub(in crate::layout_graph) struct Signature {
    pub(in crate::layout_graph) from: usize,
    pub(in crate::layout_graph) to: usize,
    pub(in crate::layout_graph) bidirectional: usize,
    pub(in crate::layout_graph) undirected: usize,
    pub(in crate::layout_graph) directed: usize,
    pub(in crate::layout_graph) from_arrowheads: HashSet<String>,
    pub(in crate::layout_graph) to_arrowheads: HashSet<String>,
}

impl Signature {
    fn add(&mut self, node: usize, edge: &LayoutEdge, names: [&str; 2]) {
        self.from += usize::from(edge.from == node);
        self.to += usize::from(edge.to == node);
        match names.map(|arrow| !arrow.is_empty() && arrow != "none") {
            [true, true] => self.bidirectional += 1,
            [false, false] => self.undirected += 1,
            _ => self.directed += 1,
        }
        let [from, to] = if edge.from == node {
            names
        } else {
            [names[1], names[0]]
        };
        self.from_arrowheads.insert(from.to_owned());
        self.to_arrowheads.insert(to.to_owned());
    }

    fn arrow_type_count(&self) -> usize {
        usize::from(self.directed > 0)
            + usize::from(self.bidirectional > 0)
            + usize::from(self.undirected > 0)
    }

    pub(in crate::layout_graph) fn matches(&self, other: &Self) -> bool {
        self.from == other.from
            && self.to == other.to
            && self.bidirectional == other.bidirectional
            && self.undirected == other.undirected
            && self.arrow_type_count() <= 1
            && other.arrow_type_count() <= 1
            && self.from_arrowheads == other.from_arrowheads
            && self.to_arrowheads == other.to_arrowheads
    }
}

#[derive(Debug, Default)]
pub(in crate::layout_graph) struct DiscoveryInfo {
    pub(in crate::layout_graph) neighbors: Vec<Option<usize>>,
    pub(in crate::layout_graph) neighbor_set: HashSet<Option<usize>>,
    pub(in crate::layout_graph) edges: Vec<usize>,
    pub(in crate::layout_graph) signature: Signature,
    pub(in crate::layout_graph) estimated_width: f64,
    pub(in crate::layout_graph) estimated_height: f64,
    pub(in crate::layout_graph) no_clustering: bool,
    pub(in crate::layout_graph) to_table_column: bool,
}

pub(in crate::layout_graph) struct ClusterDiscovery {
    pub(in crate::layout_graph) ordered_nodes: Vec<usize>,
    pub(in crate::layout_graph) infos: HashMap<usize, DiscoveryInfo>,
    edge_order: HashMap<usize, usize>,
    edge_nodes: HashMap<usize, Vec<usize>>,
    sequence_edges: HashMap<SequenceId, HashMap<usize, Option<usize>>>,
}

impl ClusterDiscovery {
    pub(in crate::layout_graph) fn build(
        arena: &GraphArena,
        source: ViewId,
        container_order: &[usize],
        guard: &mut WorkGuard<'_>,
    ) -> Result<Self, Error> {
        let mut ordered_nodes = Vec::with_capacity(arena.view(source).nodes.len());
        let mut seen = HashSet::new();
        let containers = arena.containers(source);
        let roots = containers.get(&None).into_iter().flatten().copied();
        for node in container_order
            .iter()
            .copied()
            .flat_map(|container| {
                std::iter::once(container).chain(
                    containers
                        .get(&Some(container))
                        .into_iter()
                        .flatten()
                        .copied(),
                )
            })
            .chain(roots)
        {
            step(guard)?;
            if seen.insert(node) {
                if ordered_nodes.len() >= MAX_NODES {
                    return Err(Error::WorkLimit);
                }
                ordered_nodes.push(node);
            }
        }

        let mut index = Self {
            infos: ordered_nodes
                .iter()
                .map(|&node| {
                    let record = &arena.ordered_graph.nodes[node];
                    (
                        node,
                        DiscoveryInfo {
                            estimated_width: record.width,
                            estimated_height: record.height,
                            ..DiscoveryInfo::default()
                        },
                    )
                })
                .collect(),
            ordered_nodes,
            edge_order: HashMap::new(),
            edge_nodes: HashMap::new(),
            sequence_edges: HashMap::new(),
        };

        for ordinal in 0..index.ordered_nodes.len() {
            let node = index.ordered_nodes[ordinal];
            let record = &arena.ordered_graph.nodes[node];
            let mut has_loop = false;
            let info = index.infos.get_mut(&node).expect("indexed candidate");
            for &edge in &record.incident_edges {
                step(guard)?;
                index.edge_nodes.entry(edge).or_default().push(node);
                let body = &arena.ordered_graph.edges[edge];
                has_loop |= body.from == body.to;
                info.to_table_column |= arena
                    .sequence_edge_facts
                    .get(&edge)
                    .is_some_and(|facts| facts.table_column);
            }
            index.refresh_neighbors(arena, source, node, guard)?;
            let leaky = has_leaky_edge(arena, source, node, guard)?;
            let state = &arena.node_state[node];
            index
                .infos
                .get_mut(&node)
                .expect("indexed candidate")
                .no_clustering = arena.trees(source).contains_key(&Some(node))
                || state.is_cluster_vessel
                || arena.sequences(source).contains_key(&node)
                || arena.source_shape_kind(node) == crate::node_shape::D2ShapeKind::Table
                || state.hierarchy.is_some()
                || record.fixed_top_left.is_some()
                || leaky
                || has_loop;
        }

        for (order, &edge) in arena.view(source).edges.iter().enumerate() {
            step(guard)?;
            index.edge_order.entry(edge).or_insert(order);
            let body = &arena.ordered_graph.edges[edge];
            let names = arena.edge_arrowheads.get(&edge).map_or_else(
                || {
                    [
                        default_arrow(body.source_arrow),
                        default_arrow(body.target_arrow),
                    ]
                },
                |names| names.each_ref().map(String::as_str),
            );
            for node in [Some(body.from), (body.from != body.to).then_some(body.to)]
                .into_iter()
                .flatten()
            {
                if let Some(info) = index.infos.get_mut(&node) {
                    info.edges.push(edge);
                    info.signature.add(node, body, names);
                }
            }
        }
        guard.finish().map_err(WorkError::into_layout_error)?;
        Ok(index)
    }

    fn sequence_original(
        &mut self,
        arena: &GraphArena,
        sequence: SequenceId,
        edge: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<Option<usize>, Error> {
        if let std::collections::hash_map::Entry::Vacant(entry) =
            self.sequence_edges.entry(sequence)
        {
            let record = &arena.sequence_records[sequence.0];
            let mut by_edge = HashMap::with_capacity(record.abductions.len());
            for abduction in &record.abductions {
                step(guard)?;
                if abduction.current_from == record.vessel {
                    by_edge
                        .entry(abduction.edge)
                        .or_insert(abduction.original_from);
                } else if abduction.current_to == record.vessel {
                    by_edge
                        .entry(abduction.edge)
                        .or_insert(abduction.original_to);
                }
            }
            entry.insert(by_edge);
        }
        Ok(self.sequence_edges[&sequence].get(&edge).copied().flatten())
    }

    fn refresh_neighbors(
        &mut self,
        arena: &GraphArena,
        source: ViewId,
        node: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let incident = &arena.ordered_graph.nodes[node].incident_edges;
        let mut neighbors = Vec::with_capacity(incident.len());
        let mut neighbor_set = HashSet::with_capacity(incident.len());
        for &edge in incident {
            step(guard)?;
            let slot = adjacent(&arena.ordered_graph.edges[edge], node);
            let neighbor = if let Some(&sequence) = arena.sequences(source).get(&slot) {
                self.sequence_original(arena, sequence, edge, guard)?
            } else {
                Some(slot)
            };
            if neighbor_set.insert(neighbor) {
                neighbors.push(neighbor);
            }
        }
        let info = self.infos.get_mut(&node).ok_or(Error::InvalidGraph)?;
        info.neighbors = neighbors;
        info.neighbor_set = neighbor_set;
        guard.finish().map_err(WorkError::into_layout_error)
    }

    pub(in crate::layout_graph) fn refresh_after_abduction(
        &mut self,
        arena: &GraphArena,
        source: ViewId,
        vessel: usize,
        edges: &[usize],
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut affected = Vec::new();
        let mut seen = HashSet::new();
        for edge in edges {
            for &node in self.edge_nodes.get(edge).into_iter().flatten() {
                step(guard)?;
                if node != vessel && self.infos.contains_key(&node) && seen.insert(node) {
                    affected.push(node);
                }
            }
        }
        for node in affected {
            self.refresh_neighbors(arena, source, node, guard)?;
        }
        guard.finish().map_err(WorkError::into_layout_error)
    }

    pub(in crate::layout_graph) fn incident_edges(
        &self,
        nodes: &[usize],
        guard: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut unique = HashSet::new();
        for node in nodes {
            step(guard)?;
            let info = self.infos.get(node).ok_or(Error::InvalidGraph)?;
            for &edge in &info.edges {
                step(guard)?;
                unique.insert(edge);
            }
        }
        let mut edges: Vec<_> = unique.into_iter().collect();
        charge_sort(edges.len(), guard)?;
        edges.sort_unstable_by_key(|edge| self.edge_order[edge]);
        guard.finish().map_err(WorkError::into_layout_error)?;
        Ok(edges)
    }
}

fn has_leaky_edge(
    arena: &GraphArena,
    source: ViewId,
    node: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    if !arena.node_state[node].is_container {
        return Ok(false);
    }
    for child in descendants(arena, source, node, guard)? {
        step(guard)?;
        for &edge in &arena.ordered_graph.nodes[child].incident_edges {
            step(guard)?;
            if !guarded_ancestor(
                arena,
                adjacent(&arena.ordered_graph.edges[edge], child),
                node,
                guard,
            )? {
                return Ok(true);
            }
        }
    }
    guard.finish().map_err(WorkError::into_layout_error)?;
    Ok(false)
}

pub(super) fn descendants(
    arena: &GraphArena,
    source: ViewId,
    root: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<Vec<usize>, Error> {
    let mut seen = HashSet::from([root]);
    let mut ordered = Vec::new();
    let mut pending = Vec::new();
    let mut parent = root;
    let mut units = 0;
    loop {
        let next = pending.len();
        if let Some(&sequence) = arena.sequences(source).get(&parent) {
            pending.extend(
                arena.sequence_records[sequence.0]
                    .nodes
                    .iter()
                    .rev()
                    .copied(),
            );
        }
        if arena.node_state[parent].is_cluster_vessel
            && let Some(&cluster) = arena.clusters(source).get(&parent)
        {
            pending.extend(arena.cluster_records[cluster.0].nodes.iter().rev().copied());
        }
        if arena.node_state[parent].is_container {
            pending.extend(
                arena
                    .containers(source)
                    .get(&Some(parent))
                    .into_iter()
                    .flatten()
                    .rev()
                    .copied(),
            );
        }
        units += pending.len() - next;
        parent = loop {
            let Some(child) = pending.pop() else {
                if units > 0 {
                    guard
                        .add(i64::try_from(units).map_err(|_| Error::WorkLimit)?)
                        .map_err(WorkError::into_layout_error)?;
                }
                guard.finish().map_err(WorkError::into_layout_error)?;
                return Ok(ordered);
            };
            units += 1;
            if seen.insert(child) {
                ordered.push(child);
                break child;
            }
        };
    }
}

pub(in crate::layout_graph) fn guarded_ancestor(
    arena: &GraphArena,
    mut descendant: usize,
    ancestor: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let mut seen = HashSet::new();
    loop {
        step(guard)?;
        if descendant == ancestor {
            return Ok(true);
        }
        if !seen.insert(descendant) {
            return Err(Error::InvalidGraph);
        }
        if seen.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        let state = &arena.node_state[descendant];
        let parent = arena.ordered_graph.nodes[descendant]
            .parent
            .or_else(|| {
                state
                    .cluster
                    .and_then(|id| arena.cluster_records[id.0].vessel)
            })
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| arena.sequence_records[id.0].vessel)
            });
        let Some(parent) = parent else {
            return Ok(false);
        };
        descendant = parent;
    }
}

pub(in crate::layout_graph) fn adjacent(edge: &LayoutEdge, node: usize) -> usize {
    if node == edge.from {
        edge.to
    } else {
        edge.from
    }
}

const fn default_arrow(arrow: bool) -> &'static str {
    if arrow { "triangle" } else { "none" }
}

pub(in crate::layout_graph) fn charge_sort(
    count: usize,
    guard: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut width = 1;
    while width < count {
        for _ in 0..count {
            step(guard)?;
        }
        if width > count / 2 {
            break;
        }
        width *= 2;
    }
    Ok(())
}

pub(in crate::layout_graph) fn step(guard: &mut WorkGuard<'_>) -> Result<(), Error> {
    guard.step().map_err(WorkError::into_layout_error)
}

#[cfg(test)]
mod tests;
