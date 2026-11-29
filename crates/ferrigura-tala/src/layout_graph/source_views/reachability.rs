// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go.

use std::collections::HashSet;
use std::convert::Infallible;

use super::{GraphArena, ViewId};
use crate::Error;
use crate::layout_graph::OwnerViews;
use crate::layout_graph::ancestry::{Ownership, Vessel};
use crate::limits::{WorkError, WorkGuard};

impl GraphArena {
    pub(crate) fn source_connected_nodes(
        &self,
        view: ViewId,
        start: usize,
        exclude: &[usize],
    ) -> Vec<usize> {
        self.source_connected_nodes_mode(view, start, exclude, false)
    }

    pub(crate) fn source_connected_node_set(
        &self,
        view: ViewId,
        start: usize,
        exclude: &[usize],
    ) -> Vec<usize> {
        self.source_connected_nodes_mode(view, start, exclude, true)
    }

    fn source_connected_nodes_mode(
        &self,
        view: ViewId,
        start: usize,
        exclude: &[usize],
        indexed: bool,
    ) -> Vec<usize> {
        let containers = self
            .containers(view)
            .iter()
            .map(|(&owner, children)| (owner, children.as_slice()))
            .collect::<Vec<_>>();
        let clusters = self
            .clusters(view)
            .iter()
            .map(|(&vessel, &id)| {
                let members = self.cluster_records[id.0]
                    .nodes
                    .iter()
                    .copied()
                    .filter(|&member| self.node_state[member].is_container)
                    .collect::<Vec<_>>();
                (vessel, members)
            })
            .collect::<Vec<_>>();
        let cluster_rows = clusters
            .iter()
            .map(|(vessel, members)| (*vessel, members.as_slice()))
            .collect::<Vec<_>>();
        let source = OwnerViews {
            node_count: self.view(view).nodes.len(),
            containers: &containers,
            clusters: &cluster_rows,
        };
        let neighbors = |node: usize| {
            self.ordered_graph.nodes[node]
                .incident_edges
                .iter()
                .map(move |&edge| {
                    let edge = &self.ordered_graph.edges[edge];
                    if edge.from == node {
                        edge.to
                    } else {
                        edge.from
                    }
                })
        };
        let ownership = |node: usize| {
            let state = &self.node_state[node];
            Ownership {
                container: self.ordered_graph.nodes[node].parent,
                cluster: state.cluster.map(|id| Vessel {
                    node: self.cluster_records[id.0].vessel,
                }),
                sequence: state.sequence.map(|id| Vessel {
                    node: self.sequence_records[id.0].vessel,
                }),
            }
        };
        let unchanged = || Ok::<_, Infallible>(());
        let result = if indexed {
            source.source_connected_set(start, exclude, neighbors, ownership, unchanged)
        } else {
            source.connected(start, exclude, neighbors, ownership, unchanged)
        };
        match result {
            Ok(nodes) => nodes,
            Err(never) => match never {},
        }
    }

    /// The reachability mode used by MirrorAxes includes containers and
    /// ordered Nears and traverses the graph's ordinary edges directly.
    pub(crate) fn reachable_for_mirror(
        &self,
        start: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let owner = self.node_state[start].graph.ok_or(Error::InvalidGraph)?;
        let scope = self.ordered_graph.nodes[start].parent;
        let mut reached = HashSet::from([start]);
        let mut queue = vec![start];
        for cursor in 0.. {
            let Some(&node) = queue.get(cursor) else {
                break;
            };
            guard.step().map_err(WorkError::into_layout_error)?;
            let mut visit = |slot| {
                if reached.insert(slot) {
                    queue.push(slot);
                }
            };
            let record = &self.ordered_graph.nodes[node];
            let state = &self.node_state[node];
            for &edge in &record.incident_edges {
                guard.step().map_err(WorkError::into_layout_error)?;
                let edge = &self.ordered_graph.edges[edge];
                visit(if edge.from == node {
                    edge.to
                } else {
                    edge.from
                });
            }

            let cluster = state
                .is_cluster_vessel
                .then(|| {
                    self.clusters(owner)
                        .get(&node)
                        .map(|id| &self.cluster_records[id.0].nodes)
                })
                .flatten();
            let mut nears = self.ordered_nears(node);
            if let Some(members) = cluster {
                for &member in members {
                    nears.extend(self.ordered_nears(member));
                }
            }
            for near in nears {
                guard.step().map_err(WorkError::into_layout_error)?;
                let near = self.active_group_vessel(near).unwrap_or(near);
                if self.ordered_graph.nodes[near].parent == scope {
                    visit(near);
                }
            }

            if let Some(sequence) = state.sequence {
                for &step in &self.sequence_records[sequence.0].nodes {
                    guard.step().map_err(WorkError::into_layout_error)?;
                    visit(step);
                }
            }
            if let Some(members) = cluster {
                for &member in members {
                    guard.step().map_err(WorkError::into_layout_error)?;
                    visit(member);
                }
            }
            for &other in &self.view(owner).nodes {
                guard.step().map_err(WorkError::into_layout_error)?;
                if reached.contains(&other) {
                    continue;
                }
                if self
                    .is_descendant_with_work(Some(node), other, guard)
                    .map_err(WorkError::into_layout_error)?
                    || self
                        .is_descendant_with_work(Some(other), node, guard)
                        .map_err(WorkError::into_layout_error)?
                {
                    reached.insert(other);
                    queue.push(other);
                }
            }
        }
        Ok(queue)
    }

    fn ordered_nears(&self, node: usize) -> Vec<usize> {
        let mut nears: Vec<_> = self.node_state[node].nears.iter().copied().collect();
        nears.sort_unstable_by_key(|&near| self.ordered_graph.nodes[near].id);
        nears
    }

    fn active_group_vessel(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        let active = |slot: &usize| self.node_state[*slot].graph.is_some();
        state
            .cluster
            .and_then(|id| self.cluster_records[id.0].vessel)
            .filter(active)
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| self.sequence_records[id.0].vessel)
                    .filter(active)
            })
    }
}

#[cfg(test)]
mod connected_tests {
    use super::super::{ClusterId, ClusterView, tests::arena};
    use super::*;
    use crate::go_rand::GoRand;

    fn fixture(children: usize, aliases: usize) -> GraphArena {
        let edges = (2..=children)
            .map(|slot| [slot - 1, slot])
            .collect::<Vec<_>>();
        let mut arena = arena(children + 1 + aliases, &edges);
        let view = arena.root();
        let slots = (1..=children).collect::<Vec<_>>();
        arena.node_state[0].is_container = true;
        arena.containers_mut(view).insert(Some(0), slots.clone());
        arena
            .containers_mut(view)
            .get_mut(&None)
            .unwrap()
            .retain(|slot| *slot == 0 || *slot > children);
        for slot in slots {
            arena.ordered_graph.nodes[slot].parent = Some(0);
            // This source fixture uses AddEdge(NewEdge), which appends to the
            // graph's edge list without changing per-node incidence.
            arena.ordered_graph.nodes[slot].incident_edges.clear();
        }
        arena
    }

    fn compare(arena: &GraphArena, start: usize, excluded: &[usize]) {
        let view = arena.root();
        let mut indexed = arena.source_connected_node_set(view, start, excluded);
        let mut ordered = arena.source_connected_nodes(view, start, excluded);
        indexed.sort_unstable();
        ordered.sort_unstable();
        assert_eq!(indexed, ordered, "start {start}, excluded {excluded:?}");
    }

    #[test]
    fn arena_connected_set_matches_walk_under_source_exclusions() {
        for children in [4, 12, 128] {
            let arena = fixture(children, 0);
            for excluded in [&[][..], &[0], &[1], &[children], &[2, 3]] {
                compare(&arena, 1, excluded);
            }
            assert_eq!(
                arena.source_connected_nodes(arena.root(), 1, &[]).len(),
                children + 1
            );
            assert_eq!(
                arena.source_connected_nodes(arena.root(), 1, &[children]),
                [1]
            );
        }
    }

    #[test]
    fn arena_connected_set_keeps_overlapping_runtime_owner_rows() {
        let mut random = GoRand::new(1);
        for _ in 0..30 {
            let mut arena = fixture(40, 2);
            let view = arena.root();
            let (container, vessel) = (41, 42);
            arena.node_state[container].is_container = true;
            arena.node_state[vessel].is_cluster_vessel = true;
            arena.containers_mut(view).insert(
                Some(container),
                (0..20).map(|_| 1 + random.int31n(40)).collect(),
            );
            arena.cluster_records.push(ClusterView {
                owner: Some(view),
                vessel: Some(vessel),
                nodes: vec![container].into(),
                ..Default::default()
            });
            arena.clusters_mut(view).insert(vessel, ClusterId(0));
            for start in 0..43 {
                for excluded in [&[][..], &[11], &[container], &[vessel], &[40]] {
                    compare(&arena, start, excluded);
                }
            }
        }
    }
}
