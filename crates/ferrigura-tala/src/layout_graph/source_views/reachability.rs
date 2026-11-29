// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node.go.

use std::collections::HashSet;

use super::GraphArena;
use crate::Error;
use crate::limits::{WorkError, WorkGuard};

impl GraphArena {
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
