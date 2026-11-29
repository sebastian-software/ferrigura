// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/{layout,edge,node}.go.

use std::collections::HashSet;

use super::{GraphArena, SourceEdgeAbduction, ViewId};

#[derive(Clone, Copy)]
pub(in crate::layout_graph) enum Endpoint {
    From,
    To,
}

#[derive(Default)]
struct ChildEndpoint {
    direct: bool,
    descendant: Option<usize>,
}

struct GroupAbductions(Vec<Option<SourceEdgeAbduction>>);

impl GroupAbductions {
    fn from_view(arena: &GraphArena, view: ViewId) -> Self {
        let mut clusters: Vec<_> = arena.clusters(view).values().copied().collect();
        let mut sequences: Vec<_> = arena.sequences(view).values().copied().collect();
        // Preserve each group's recorded abduction order. Traversal of the
        // separate Go group maps is unspecified; the arena uses insertion order.
        clusters.sort_unstable_by_key(|id| id.0);
        sequences.sort_unstable_by_key(|id| id.0);
        Self(
            clusters
                .into_iter()
                .flat_map(|id| &arena.cluster_records[id.0].abductions)
                .chain(
                    sequences
                        .into_iter()
                        .flat_map(|id| &arena.sequence_records[id.0].abductions),
                )
                .copied()
                .map(Some)
                .collect(),
        )
    }

    fn take_matching(
        &mut self,
        from: Option<usize>,
        to: Option<usize>,
    ) -> Option<SourceEdgeAbduction> {
        for entry in &mut self.0 {
            if entry.is_some_and(|abduction| {
                abduction.current_from == from && abduction.current_to == to
            }) {
                return entry.take();
            }
        }
        None
    }
}

fn inherit_original(group: SourceEdgeAbduction, scope: &mut SourceEdgeAbduction) {
    if group.original_from.is_some() {
        scope.original_from = group.original_from;
    } else {
        scope.original_to = group.original_to;
    }
}

impl GraphArena {
    /// Projects the source view's edges onto the direct children of a placement
    /// scope. Current endpoint slots address the shared edge records.
    pub(crate) fn abduct_container_edges(
        &mut self,
        source: ViewId,
        container: Option<usize>,
        target: ViewId,
    ) -> Vec<SourceEdgeAbduction> {
        let children = self
            .containers(source)
            .get(&container)
            .cloned()
            .unwrap_or_default();
        let mut inherited = GroupAbductions::from_view(self, source);
        let mut abductions = Vec::new();
        for edge in self.view(source).edges.clone() {
            let record = &self.ordered_graph.edges[edge];
            let (from, to) = (record.from, record.to);
            let from_child = self.child_endpoint(from, &children);
            let to_child = self.child_endpoint(to, &children);

            if (from_child.direct && to_child.descendant == Some(from))
                || (to_child.direct && from_child.descendant == Some(to))
            {
                abductions.push(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge,
                    original_from: Some(from),
                    original_to: Some(to),
                    current_from: None,
                    current_to: None,
                });
                self.remove_edge_incidence(from, edge);
                self.remove_edge_incidence(to, edge);
            } else if from_child.direct && to_child.direct {
                self.add_edge_to_view(target, edge);
                if let Some(group) = inherited.take_matching(Some(from), Some(to)) {
                    let mut abduction = SourceEdgeAbduction {
                        identity: SourceEdgeAbduction::new_identity(),
                        edge,
                        original_from: None,
                        original_to: None,
                        current_from: Some(from),
                        current_to: Some(to),
                    };
                    inherit_original(group, &mut abduction);
                    abductions.push(abduction);
                }
            } else {
                let (new_from, new_to) = match (from_child, to_child) {
                    (
                        ChildEndpoint {
                            descendant: Some(owner),
                            ..
                        },
                        ChildEndpoint { direct: true, .. },
                    ) => (Some(owner), None),
                    (
                        ChildEndpoint { direct: true, .. },
                        ChildEndpoint {
                            descendant: Some(owner),
                            ..
                        },
                    ) => (None, Some(owner)),
                    (
                        ChildEndpoint {
                            descendant: Some(from),
                            ..
                        },
                        ChildEndpoint {
                            descendant: Some(to),
                            ..
                        },
                    ) if from != to => (Some(from), Some(to)),
                    _ => continue,
                };
                abductions.push(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge,
                    original_from: new_from.map(|_| from),
                    original_to: new_to.map(|_| to),
                    current_from: new_from.or(Some(from)),
                    current_to: new_to.or(Some(to)),
                });
                if let Some(owner) = new_from {
                    self.reconnect_edge(edge, owner, Endpoint::From);
                }
                if let Some(owner) = new_to {
                    self.reconnect_edge(edge, owner, Endpoint::To);
                }
                self.add_edge_to_view(target, edge);
            }
        }
        for abduction in &mut abductions {
            let (from, to) = match (abduction.original_from, abduction.original_to) {
                (None, to) => (abduction.current_from, to),
                (from, None) => (from, abduction.current_to),
                pair => pair,
            };
            if let Some(group) = inherited.take_matching(from, to) {
                inherit_original(group, abduction);
            }
        }
        abductions
    }

    /// Reapplies temporary endpoints after scoped orientation uses authored edges.
    pub(crate) fn apply_edge_abductions(&mut self, abductions: &[SourceEdgeAbduction]) {
        for abduction in abductions {
            if let (Some(original), Some(current)) =
                (abduction.original_from, abduction.current_from)
                && original != current
            {
                self.reconnect_edge(abduction.edge, current, Endpoint::From);
            }
            if let (Some(original), Some(current)) = (abduction.original_to, abduction.current_to)
                && original != current
            {
                self.reconnect_edge(abduction.edge, current, Endpoint::To);
            }
        }
    }

    /// Restores only abductions whose authored endpoints are both owned by this
    /// view or by its contained nodes; retains the remaining entries in order.
    pub(crate) fn restore_edge_abductions(
        &mut self,
        view: ViewId,
        abductions: &mut [SourceEdgeAbduction],
    ) -> Vec<SourceEdgeAbduction> {
        if abductions.is_empty() {
            return Vec::new();
        }
        let owned = self.owned_abduction_nodes(view);
        let mut remaining = Vec::new();
        for abduction in abductions {
            let from = abduction.original_from.or(abduction.current_from);
            let to = abduction.original_to.or(abduction.current_to);
            if !from.is_some_and(|node| owned.contains(&node))
                || !to.is_some_and(|node| owned.contains(&node))
            {
                remaining.push(*abduction);
                continue;
            }
            if let Some(original) = abduction.original_from {
                abduction.original_from = self.abduction_vessel(original);
                if abduction.current_from != abduction.original_from {
                    self.reconnect_edge(
                        abduction.edge,
                        abduction.original_from.expect("valid abduction vessel"),
                        Endpoint::From,
                    );
                }
            }
            if let Some(original) = abduction.original_to {
                abduction.original_to = self.abduction_vessel(original);
                if abduction.current_to != abduction.original_to {
                    self.reconnect_edge(
                        abduction.edge,
                        abduction.original_to.expect("valid abduction vessel"),
                        Endpoint::To,
                    );
                }
            }
        }
        remaining
    }

    pub(in crate::layout_graph) fn reconnect_edge(
        &mut self,
        edge: usize,
        node: usize,
        end: Endpoint,
    ) {
        let record = &self.ordered_graph.edges[edge];
        let previous = match end {
            Endpoint::From => record.from,
            Endpoint::To => record.to,
        };
        self.remove_edge_incidence(previous, edge);
        self.ordered_graph.nodes[node].incident_edges.push(edge);
        let record = &mut self.ordered_graph.edges[edge];
        match end {
            Endpoint::From => record.from = node,
            Endpoint::To => record.to = node,
        }
    }

    pub(in crate::layout_graph) fn remove_edge_incidence(&mut self, node: usize, edge: usize) {
        let incident = &mut self.ordered_graph.nodes[node].incident_edges;
        if let Some(index) = incident.iter().position(|&item| item == edge) {
            incident.remove(index);
        }
    }

    fn add_edge_to_view(&mut self, view: ViewId, edge: usize) {
        let edges = &mut self.view_mut(view).edges;
        if !edges.contains(&edge) {
            edges.push(edge);
        }
    }

    fn child_endpoint(&self, endpoint: usize, children: &[usize]) -> ChildEndpoint {
        let mut result = ChildEndpoint::default();
        for &child in children {
            if child == endpoint {
                result.direct = true;
            } else if self.is_abduction_descendant(endpoint, child) {
                result.descendant = Some(child);
            }
        }
        result
    }

    fn is_abduction_descendant(&self, node: usize, ancestor: usize) -> bool {
        let mut current = Some(node);
        while let Some(node) = current {
            if node == ancestor {
                return true;
            }
            current = self.ordered_graph.nodes[node]
                .parent
                .or_else(|| self.group_parent(node));
        }
        false
    }

    fn group_parent(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        if let Some(cluster) = state.cluster {
            self.cluster_records[cluster.0].vessel
        } else if let Some(sequence) = state.sequence {
            self.sequence_records[sequence.0].vessel
        } else {
            None
        }
    }

    fn abduction_vessel(&self, node: usize) -> Option<usize> {
        let node = match self.node_state[node].cluster {
            Some(cluster) => self.cluster_records[cluster.0].vessel?,
            None => node,
        };
        match self.node_state[node].sequence {
            Some(sequence) => self.sequence_records[sequence.0].vessel,
            None => Some(node),
        }
    }

    fn owned_abduction_nodes(&self, view: ViewId) -> HashSet<usize> {
        let mut owned = HashSet::new();
        let mut pending = self.view(view).nodes.clone();
        let containers = self.containers(view);
        let sequences = self.sequences(view);
        let clusters = self.clusters(view);
        while let Some(node) = pending.pop() {
            if !owned.insert(node) {
                continue;
            }
            let state = &self.node_state[node];
            if state.is_container
                && let Some(children) = containers.get(&Some(node))
            {
                pending.extend(children.iter().copied());
            }
            if let Some(sequence) = sequences.get(&node) {
                pending.extend(self.sequence_records[sequence.0].nodes.iter().copied());
            }
            if state.is_cluster_vessel {
                pending.extend(
                    self.cluster_records[clusters[&node].0]
                        .nodes
                        .iter()
                        .copied(),
                );
            }
        }
        owned
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SplitOptions, tests::arena};
    use crate::limits::Cancellation;

    #[test]
    fn restores_abductions_one_owned_subgraph_at_a_time() {
        let edges = [[0, 2], [0, 3], [1, 2], [1, 3], [4, 5], [6, 5], [7, 5]];
        let mut graph = arena(8, &edges);
        let root = graph.root();
        let root_children = vec![0, 2, 4, 5];
        graph
            .containers_mut(root)
            .insert(None, root_children.clone());
        for (parent, child) in [(0, 1), (2, 3), (4, 6), (6, 7)] {
            graph.containers_mut(root).insert(Some(parent), vec![child]);
            graph.ordered_graph.nodes[parent].children.push(child);
            graph.ordered_graph.nodes[child].parent = Some(parent);
            graph.node_state[parent].is_container = true;
        }
        graph.ordered_graph.roots.clone_from(&root_children);
        let children = graph.new_view();
        graph.copy_entities_from(children, root);
        for &child in &root_children {
            graph.node_state[child].graph = Some(children);
        }
        graph.view_mut(children).nodes = root_children;

        let mut abductions = graph.abduct_container_edges(root, None, children);
        assert_eq!(abductions.len(), 5);
        let subgraphs = graph
            .split_subgraphs(children, SplitOptions::default(), Cancellation::None)
            .unwrap();
        assert_eq!(subgraphs.len(), 2);

        let incidences = |graph: &super::GraphArena| {
            graph
                .ordered_graph
                .nodes
                .iter()
                .map(|node| node.incident_edges.len())
                .collect::<Vec<_>>()
        };
        assert_eq!(incidences(&graph), [4, 0, 4, 0, 3, 3, 0, 0]);
        for _ in 0..2 {
            abductions = graph.restore_edge_abductions(subgraphs[0], &mut abductions);
            assert_eq!(abductions.len(), 2);
            assert_eq!(incidences(&graph), [2, 2, 2, 2, 3, 3, 0, 0]);
        }
        abductions = graph.restore_edge_abductions(subgraphs[1], &mut abductions);
        assert!(abductions.is_empty());
        assert_eq!(incidences(&graph), [2, 2, 2, 2, 1, 3, 1, 1]);
        assert_eq!(
            graph
                .view(root)
                .edges
                .iter()
                .map(|&edge| {
                    let edge = &graph.ordered_graph.edges[edge];
                    [edge.from, edge.to]
                })
                .collect::<Vec<_>>(),
            edges
        );
    }
}
