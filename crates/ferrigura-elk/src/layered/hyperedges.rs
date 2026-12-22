//! Ported from ELK (Eclipse Layout Kernel), commit 9bc93474e, Copyright (c) Kiel University and others.
//! SPDX-License-Identifier: EPL-2.0
//! Source: plugins/org.eclipse.elk.alg.layered/src/org/eclipse/elk/alg/layered/intermediate/HyperedgeDummyMerger.java
//!
//! `HyperedgeDummyMerger`: two long edge dummies next to each other in a layer that belong to one
//! hyperedge become one, so the edges of a shared port run together through the layers between
//! their ends. Dummies of edges with label dummies merge only on the side of the label dummy where
//! their ends are shared.

use crate::core::data::enums::{NodeType, PortSide};
use crate::layered::lgraph::LGraph;

/// `HyperedgeDummyMerger.process`.
pub fn merge_hyperedge_dummies(graph: &mut LGraph) {
    identify_hyperedges(graph);
    for layer in 0..graph.layers.len() {
        if graph.layers[layer].is_empty() {
            continue;
        }
        let mut last: Option<usize> = None;
        let mut node_index = 0;
        while node_index < graph.layers[layer].len() {
            let mut current = graph.layers[layer][node_index];
            if let Some(previous) = last
                && graph.nodes[current].node_type == NodeType::LONG_EDGE
                && graph.nodes[previous].node_type == NodeType::LONG_EDGE
            {
                let state = check_merge_allowed(graph, current, previous);
                if state.allow_merge {
                    merge_nodes(
                        graph,
                        current,
                        previous,
                        state.same_source,
                        state.same_target,
                    );
                    graph.layers[layer].remove(node_index);
                    node_index -= 1;
                    current = previous;
                }
            }
            last = Some(current);
            node_index += 1;
        }
    }
}

/// `MergeState`.
struct MergeState {
    allow_merge: bool,
    same_source: bool,
    same_target: bool,
}

/// `checkMergeAllowed`: dummies without label dummies merge when they belong to one hyperedge (their
/// first ports carry the same id); others when they share their source before their label dummies or
/// their target after them.
fn check_merge_allowed(graph: &LGraph, current: usize, last: usize) -> MergeState {
    let current_node = &graph.nodes[current];
    let last_node = &graph.nodes[last];
    let same_source = current_node.long_edge_source.is_some()
        && current_node.long_edge_source == last_node.long_edge_source;
    let same_target = current_node.long_edge_target.is_some()
        && current_node.long_edge_target == last_node.long_edge_target;
    if !current_node.long_edge_has_label_dummies && !last_node.long_edge_has_label_dummies {
        let first_id = |node: usize| {
            graph.nodes[node]
                .ports
                .first()
                .map(|&port| graph.ports[port].id)
        };
        return MergeState {
            allow_merge: first_id(current) == first_id(last),
            same_source,
            same_target,
        };
    }
    let eligible_for_source = (!current_node.long_edge_has_label_dummies
        || current_node.long_edge_before_label_dummy)
        && (!last_node.long_edge_has_label_dummies || last_node.long_edge_before_label_dummy);
    let eligible_for_target = (!current_node.long_edge_has_label_dummies
        || !current_node.long_edge_before_label_dummy)
        && (!last_node.long_edge_has_label_dummies || !last_node.long_edge_before_label_dummy);
    MergeState {
        allow_merge: (same_source && eligible_for_source) || (same_target && eligible_for_target),
        same_source,
        same_target,
    }
}

/// `mergeNodes`: the edges of `merge_source`'s ports move to the input (western) and the output
/// (eastern) port of `merge_target`, which forgets its long edge source or target where the two
/// differ.
fn merge_nodes(
    graph: &mut LGraph,
    merge_source: usize,
    merge_target: usize,
    keep_source_port: bool,
    keep_target_port: bool,
) {
    let first_on = |graph: &LGraph, side: PortSide| {
        graph.nodes[merge_target]
            .ports
            .iter()
            .copied()
            .find(|&port| graph.ports[port].side == side)
    };
    let (Some(input_port), Some(output_port)) = (
        first_on(graph, PortSide::WEST),
        first_on(graph, PortSide::EAST),
    ) else {
        return;
    };
    for port in graph.nodes[merge_source].ports.clone() {
        while let Some(&edge) = graph.ports[port].incoming.first() {
            graph.set_edge_target(edge, input_port);
        }
        while let Some(&edge) = graph.ports[port].outgoing.first() {
            graph.set_edge_source(edge, output_port);
        }
    }
    if !keep_source_port {
        graph.nodes[merge_target].long_edge_source = None;
    }
    if !keep_target_port {
        graph.nodes[merge_target].long_edge_target = None;
    }
}

/// `identifyHyperedges`: the ports of the layered nodes get the index of their hyperedge as their
/// id, the ports joined by edges or by a long edge dummy getting one index, numbered in the order
/// in which the ports are first met, layer by layer and node by node.
fn identify_hyperedges(graph: &mut LGraph) {
    let ports: Vec<usize> = graph
        .layers
        .iter()
        .flatten()
        .flat_map(|&node| graph.nodes[node].ports.iter().copied())
        .collect();
    // Only these ports are reset to -1 in Java; the visit does not enter any other.
    let mut seen = vec![true; graph.ports.len()];
    for &port in &ports {
        seen[port] = false;
    }
    let mut index = 0;
    for &port in &ports {
        if seen[port] {
            continue;
        }
        // `dfs`: the order of the visit changes no index, so a stack stands in for the recursion.
        let mut stack = vec![port];
        seen[port] = true;
        while let Some(current) = stack.pop() {
            graph.ports[current].id = index;
            let connected = graph.ports[current]
                .incoming
                .iter()
                .map(|&edge| graph.edges[edge].source)
                .chain(
                    graph.ports[current]
                        .outgoing
                        .iter()
                        .map(|&edge| graph.edges[edge].target),
                );
            let node = graph.ports[current].node;
            let siblings = (graph.nodes[node].node_type == NodeType::LONG_EDGE)
                .then(|| graph.nodes[node].ports.iter().copied())
                .into_iter()
                .flatten();
            let next: Vec<usize> = connected.chain(siblings).collect();
            for other in next {
                if !seen[other] {
                    seen[other] = true;
                    stack.push(other);
                }
            }
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layered::lgraph::{LEdge, LNode, LPort};

    fn add_node(graph: &mut LGraph, node_type: NodeType) -> usize {
        graph.nodes.push(LNode {
            node_type,
            ..LNode::default()
        });
        graph.nodes.len() - 1
    }

    fn add_port(graph: &mut LGraph, node: usize, side: PortSide) -> usize {
        graph.ports.push(LPort::new(node, side));
        let port = graph.ports.len() - 1;
        graph.nodes[node].ports.push(port);
        port
    }

    fn add_edge(graph: &mut LGraph, source: usize, target: usize) -> usize {
        graph.edges.push(LEdge {
            source,
            target,
            ..LEdge::default()
        });
        let edge = graph.edges.len() - 1;
        graph.ports[source].outgoing.push(edge);
        graph.ports[target].incoming.push(edge);
        edge
    }

    /// A source in layer 0 with two long edge dummies in layer 1 that leave the given ports, and
    /// two targets in layer 2.
    fn two_long_edges(shared: bool) -> (LGraph, [usize; 2]) {
        let mut graph = LGraph::default();
        let source = add_node(&mut graph, NodeType::NORMAL);
        let first = add_port(&mut graph, source, PortSide::EAST);
        let second = if shared {
            first
        } else {
            add_port(&mut graph, source, PortSide::EAST)
        };
        let mut dummies = [0; 2];
        let mut layer = Vec::new();
        let mut targets = Vec::new();
        for (index, port) in [first, second].into_iter().enumerate() {
            let dummy = add_node(&mut graph, NodeType::LONG_EDGE);
            let west = add_port(&mut graph, dummy, PortSide::WEST);
            let east = add_port(&mut graph, dummy, PortSide::EAST);
            graph.nodes[dummy].long_edge_source = Some(port);
            add_edge(&mut graph, port, west);
            let target = add_node(&mut graph, NodeType::NORMAL);
            let input = add_port(&mut graph, target, PortSide::WEST);
            graph.nodes[dummy].long_edge_target = Some(input);
            add_edge(&mut graph, east, input);
            dummies[index] = dummy;
            layer.push(dummy);
            targets.push(target);
        }
        graph.layers = vec![vec![source], layer, targets];
        (graph, dummies)
    }

    #[test]
    fn dummies_of_one_hyperedge_merge_into_the_first() {
        let (mut graph, [first, second]) = two_long_edges(true);
        merge_hyperedge_dummies(&mut graph);
        assert_eq!(graph.layers[1], vec![first]);
        let west = graph.nodes[first].ports[0];
        let east = graph.nodes[first].ports[1];
        assert_eq!(graph.ports[west].incoming.len(), 2);
        assert_eq!(graph.ports[east].outgoing.len(), 2);
        assert!(graph.nodes[second].ports.iter().all(|&port| {
            graph.ports[port].incoming.is_empty() && graph.ports[port].outgoing.is_empty()
        }));
        // The sources are shared, the targets are not.
        assert!(graph.nodes[first].long_edge_source.is_some());
        assert_eq!(graph.nodes[first].long_edge_target, None);
    }

    #[test]
    fn dummies_of_different_ports_stay_apart() {
        let (mut graph, dummies) = two_long_edges(false);
        merge_hyperedge_dummies(&mut graph);
        assert_eq!(graph.layers[1], dummies.to_vec());
    }
}
