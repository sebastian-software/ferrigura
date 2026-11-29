// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,layout}.go.

use std::collections::HashSet;

use super::{GraphArena, ViewId};
use crate::limits::{WorkError, WorkGuard};

impl GraphArena {
    /// Returns descendants in the Go graph's container/cluster/sequence
    /// preorder. A skipped vessel member can still own visible descendants.
    pub(crate) fn all_descendants(
        &self,
        view: ViewId,
        root: Option<usize>,
        include_group_members: bool,
    ) -> Vec<usize> {
        self.descendants(view, root, include_group_members).0
    }

    pub(crate) fn all_descendants_with_work(
        &self,
        view: ViewId,
        root: Option<usize>,
        include_group_members: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, WorkError> {
        let (nodes, units) = self.descendants(view, root, include_group_members);
        if units > 0 {
            work.add(units)?;
        }
        work.finish()?;
        Ok(nodes)
    }

    fn descendants(
        &self,
        view: ViewId,
        root: Option<usize>,
        include_group_members: bool,
    ) -> (Vec<usize>, i64) {
        let mut units = 0;
        let mut pending = Vec::new();
        let mut seen: HashSet<_> = root.into_iter().collect();
        let mut result = Vec::new();
        self.push_children(view, root, include_group_members, &mut pending);
        units += pending.len() as i64;
        while let Some((node, emit)) = pending.pop() {
            units += 1;
            if seen.insert(node) {
                if emit {
                    result.push(node);
                }
                let before = pending.len();
                self.push_children(view, Some(node), include_group_members, &mut pending);
                units += (pending.len() - before) as i64;
            }
        }
        (result, units)
    }

    fn push_children(
        &self,
        view: ViewId,
        parent: Option<usize>,
        include_group_members: bool,
        pending: &mut Vec<(usize, bool)>,
    ) {
        if let Some(node) = parent {
            if let Some(sequence) = self.sequences(view).get(&node) {
                pending.extend(
                    self.sequence_records[sequence.0]
                        .nodes
                        .iter()
                        .rev()
                        .map(|&member| (member, include_group_members)),
                );
            }
            if self.node_state[node].is_cluster_vessel
                && let Some(cluster) = self.clusters(view).get(&node)
            {
                pending.extend(
                    self.cluster_records[cluster.0]
                        .nodes
                        .iter()
                        .rev()
                        .map(|&member| (member, include_group_members)),
                );
            }
            if !self.node_state[node].is_container {
                return;
            }
        }
        if let Some(children) = self.containers(view).get(&parent) {
            pending.extend(children.iter().rev().map(|&child| (child, true)));
        }
    }

    /// Source descendant identity is inclusive. A raw container parent
    /// precedes owning cluster or sequence membership.
    pub(crate) fn is_descendant_of(&self, node: usize, ancestor: usize) -> bool {
        std::iter::successors(Some(node), |&current| self.ancestry_parent(current))
            .any(|current| current == ancestor)
    }

    pub(super) fn ancestry_parent(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        self.ordered_graph.nodes[node].parent.or_else(|| {
            if let Some(cluster) = state.cluster {
                self.cluster_records[cluster.0].vessel
            } else if let Some(sequence) = state.sequence {
                self.sequence_records[sequence.0].vessel
            } else {
                None
            }
        })
    }
}
