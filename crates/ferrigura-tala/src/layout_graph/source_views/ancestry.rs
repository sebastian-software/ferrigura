// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,layout}.go.

use std::cell::Cell;
use std::thread::LocalKey;

use super::{GraphArena, ViewId};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease};
use crate::limits::{WorkError, WorkGuard};

#[derive(Default)]
pub(super) struct DescendantScratch {
    pending: Vec<(usize, bool)>,
    visited: Vec<usize>,
    seen: FastHashSet<usize>,
    pub(super) descendants: Vec<usize>,
    pub(super) exceptions: Vec<usize>,
}

thread_local! {
    static DESCENDANT_SCRATCH: Cell<Option<DescendantScratch>> = const { Cell::new(None) };
}

impl DescendantScratch {
    fn visit(&mut self, node: usize) -> bool {
        if !self.seen.insert(node) {
            return false;
        }
        self.visited.push(node);
        true
    }

    pub(super) fn except_descendants(&mut self) {
        self.exceptions.extend_from_slice(&self.descendants);
    }
}

impl Scratch for DescendantScratch {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &DESCENDANT_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        if [
            self.pending.capacity(),
            self.visited.capacity(),
            self.seen.capacity(),
            self.descendants.capacity(),
            self.exceptions.capacity(),
        ]
        .into_iter()
        .any(|capacity| capacity > MAX_RETAINED_ENTRIES)
        {
            return false;
        }
        self.pending.clear();
        for node in self.visited.drain(..) {
            self.seen.remove(&node);
        }
        self.descendants.clear();
        self.exceptions.clear();
        true
    }
}

impl GraphArena {
    pub(super) fn source_shared_container(&self, node: usize, other: usize) -> Option<usize> {
        let mut a = self.owning_container(node);
        let mut b = self.owning_container(other);
        let depth =
            |slot| std::iter::successors(slot, |&parent| self.owning_container(parent)).count();
        let mut a_depth = depth(a);
        let mut b_depth = depth(b);
        while a != b {
            if a_depth >= b_depth {
                a = self.owning_container(a?);
                a_depth -= 1;
            } else {
                b = self.owning_container(b?);
                b_depth -= 1;
            }
        }
        a
    }

    pub(crate) fn source_has_leaky_edge(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        if !state.is_container {
            return false;
        }
        self.nested_postorder(node)
            .into_iter()
            .filter(|&child| child != node)
            .any(|child| {
                self.ordered_graph.nodes[child]
                    .incident_edges
                    .iter()
                    .any(|&edge| {
                        let edge = &self.ordered_graph.edges[edge];
                        let other = if edge.from == child {
                            edge.to
                        } else {
                            edge.from
                        };
                        !self.is_descendant_of(other, node)
                    })
            })
    }

    pub(crate) fn nested_postorder(&self, start: usize) -> Vec<usize> {
        let mut result = Vec::new();
        let mut pending = vec![(start, false)];
        while let Some((node, added)) = pending.pop() {
            if added {
                result.push(node);
                continue;
            }
            pending.push((node, true));
            let state = &self.node_state[node];
            if let Some(view) = state.graph {
                let members = if state.is_cluster_vessel {
                    self.clusters(view)
                        .get(&node)
                        .map(|id| &self.cluster_records[id.0].nodes)
                } else {
                    self.sequences(view)
                        .get(&node)
                        .map(|id| &self.sequence_records[id.0].nodes)
                };
                if let Some(members) = members {
                    pending.extend(members.iter().rev().map(|&child| (child, false)));
                }
                if state.is_container
                    && let Some(children) = self.containers(view).get(&Some(node))
                {
                    pending.extend(children.iter().rev().map(|&child| (child, false)));
                }
            }
        }
        result
    }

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
        let mut scratch = ScratchLease::<DescendantScratch>::new();
        let units = self.walk_descendants(view, root, include_group_members, &mut scratch);
        if units > 0 {
            work.add(units)?;
        }
        work.finish()?;
        Ok(scratch.descendants.clone())
    }

    /// Tree geometry charges every authored child visit individually and
    /// lets its caller decide when to poll after a completed walk.
    pub(crate) fn tree_placement_descendants(
        &self,
        view: ViewId,
        root: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, WorkError> {
        let mut scratch = ScratchLease::<DescendantScratch>::new();
        scratch.visit(root);
        let push = |parent, pending: &mut Vec<_>, work: &mut WorkGuard<'_>| {
            let before = pending.len();
            self.push_children(view, Some(parent), true, pending);
            for _ in before..pending.len() {
                work.step()?;
            }
            Ok::<_, WorkError>(())
        };
        push(root, &mut scratch.pending, work)?;
        while let Some((node, _)) = scratch.pending.pop() {
            work.step()?;
            if scratch.visit(node) {
                scratch.descendants.push(node);
                push(node, &mut scratch.pending, work)?;
            }
        }
        Ok(scratch.descendants.clone())
    }

    pub(super) fn descendants(
        &self,
        view: ViewId,
        root: Option<usize>,
        include_group_members: bool,
    ) -> (Vec<usize>, i64) {
        let mut scratch = ScratchLease::<DescendantScratch>::new();
        let units = self.walk_descendants(view, root, include_group_members, &mut scratch);
        (scratch.descendants.clone(), units)
    }

    pub(super) fn walk_descendants(
        &self,
        view: ViewId,
        root: Option<usize>,
        include_group_members: bool,
        scratch: &mut DescendantScratch,
    ) -> i64 {
        self.push_children(view, root, include_group_members, &mut scratch.pending);
        if scratch.pending.is_empty() {
            return 0;
        }
        if let Some(root) = root {
            scratch.visit(root);
        }
        let mut units = scratch.pending.len() as i64;
        while let Some((node, emit)) = scratch.pending.pop() {
            units += 1;
            if scratch.visit(node) {
                if emit {
                    scratch.descendants.push(node);
                }
                let before = scratch.pending.len();
                self.push_children(
                    view,
                    Some(node),
                    include_group_members,
                    &mut scratch.pending,
                );
                units += (scratch.pending.len() - before) as i64;
            }
        }
        units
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

    pub(super) fn is_descendant_with_work(
        &self,
        mut node: Option<usize>,
        ancestor: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<bool, WorkError> {
        loop {
            guard.step()?;
            let Some(slot) = node else {
                return Ok(false);
            };
            if slot == ancestor {
                return Ok(true);
            }
            node = self.ancestry_parent(slot);
        }
    }

    pub(crate) fn ancestry_parent(&self, node: usize) -> Option<usize> {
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod scratch_tests;
