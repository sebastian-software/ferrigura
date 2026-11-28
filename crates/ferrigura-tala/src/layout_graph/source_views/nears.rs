// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/proximity/nears.go.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use super::{GraphArena, NodeState, SourceEdgeAbduction, ViewId, preflight::REFERENCE_LIMIT};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AssignNearsError {
    Work(WorkError),
    MissingAbduction,
    ReferenceLimit,
}

impl From<WorkError> for AssignNearsError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl AssignNearsError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Work(error) => error.into_layout_error(),
            Self::MissingAbduction => crate::Error::InvalidGraph,
            Self::ReferenceLimit => crate::Error::WorkLimit,
        }
    }
}

impl GraphArena {
    pub(crate) fn assign_nears(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        abductions: &[SourceEdgeAbduction],
        cancellation: Cancellation<'_>,
    ) -> Result<(), AssignNearsError> {
        let mut guard = WorkGuard::new(cancellation, "AssignNears", MAX_ENGINE_WORK_UNITS)?;
        self.assign_nears_guarded(view, root, abductions.iter().map(Some), &mut guard)
    }

    fn assign_nears_guarded<'a>(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        abductions: impl ExactSizeIterator<Item = Option<&'a SourceEdgeAbduction>>,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), AssignNearsError> {
        let mut replacements = self.plan_nears(view, root, abductions, guard)?;
        guard.finish()?;
        replacements.sort_unstable_by_key(|(node, _)| self.ordered_graph.nodes[*node].id);
        commit_nears(&mut self.node_state, replacements, |_| guard.finish())?;
        Ok(())
    }

    fn plan_nears<'a>(
        &self,
        view: ViewId,
        root: Option<usize>,
        abductions: impl ExactSizeIterator<Item = Option<&'a SourceEdgeAbduction>>,
        guard: &mut WorkGuard<'_>,
    ) -> Result<Vec<(usize, HashSet<usize>)>, AssignNearsError> {
        let children = self
            .containers(view)
            .get(&root)
            .map_or(&[][..], Vec::as_slice);
        let abduction_count = abductions.len();
        let mut uncles = HashMap::<usize, HashSet<usize>>::new();
        for abduction in abductions {
            guard.step()?;
            let abduction = abduction.ok_or(AssignNearsError::MissingAbduction)?;
            if children.len() < 2 || abduction_count < 2 {
                continue;
            }
            if let Some((uncle, child)) = self.find_uncle(root, children, abduction, guard)? {
                uncles.entry(uncle).or_default().insert(child);
            }
        }

        let order = |node: &usize| self.ordered_graph.nodes[*node].id;
        let mut ordered_uncles = Vec::with_capacity(uncles.len());
        for &uncle in uncles.keys() {
            guard.step()?;
            ordered_uncles.push(uncle);
        }
        ordered_uncles.sort_unstable_by_key(order);

        let mut replacements = NearReplacements::default();
        for uncle in ordered_uncles {
            let relatives = &uncles[&uncle];
            let mut nodes = Vec::with_capacity(relatives.len());
            for &node in relatives {
                guard.step()?;
                nodes.push(node);
            }
            nodes.sort_unstable_by_key(order);
            for (index, &first) in nodes.iter().enumerate() {
                for &second in &nodes[index + 1..] {
                    guard.step()?;
                    if self.node_state[first].has_hierarchy || self.node_state[second].has_hierarchy
                    {
                        continue;
                    }
                    if self.has_near_connection(first, second, guard)? {
                        continue;
                    }
                    replacements.prepare(self, first, guard)?;
                    replacements.prepare(self, second, guard)?;
                    replacements.insert(first, second)?;
                    replacements.insert(second, first)?;
                }
            }
        }
        Ok(replacements.entries.into_iter().collect())
    }

    fn find_uncle(
        &self,
        root: Option<usize>,
        children: &[usize],
        abduction: &SourceEdgeAbduction,
        guard: &mut WorkGuard<'_>,
    ) -> Result<Option<(usize, usize)>, WorkError> {
        let from = abduction
            .original_from
            .and_then(|node| self.near_group_vessel(node));
        let to = abduction
            .original_to
            .and_then(|node| self.near_group_vessel(node));
        let shallow = |node: Option<usize>| {
            let parent = node.and_then(|node| self.near_ancestry_parent(node));
            parent.is_none() || parent == root
        };
        let direct = shallow(from) && shallow(to);
        for &child in children {
            guard.step()?;
            let (owns_from, owns_to) = if direct {
                (from == Some(child), to == Some(child))
            } else {
                (
                    self.is_near_descendant(from, child, guard)?,
                    self.is_near_descendant(to, child, guard)?,
                )
            };
            if owns_from {
                return Ok(abduction.current_to.map(|uncle| (uncle, child)));
            }
            if owns_to {
                return Ok(abduction.current_from.map(|uncle| (uncle, child)));
            }
        }
        Ok(None)
    }

    fn near_group_vessel(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        if let Some(cluster) = state.cluster {
            self.cluster_records[cluster.0].vessel
        } else if let Some(sequence) = state.sequence {
            self.sequence_records[sequence.0].vessel
        } else {
            Some(node)
        }
    }

    fn near_ancestry_parent(&self, node: usize) -> Option<usize> {
        let state = &self.node_state[node];
        self.ordered_graph.nodes[node].parent.or_else(|| {
            if let Some(cluster) = state.cluster {
                self.cluster_records[cluster.0].vessel
            } else {
                state
                    .sequence
                    .and_then(|sequence| self.sequence_records[sequence.0].vessel)
            }
        })
    }

    fn is_near_descendant(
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
            node = self.near_ancestry_parent(slot);
        }
    }

    fn has_near_connection(
        &self,
        node: usize,
        other: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<bool, WorkError> {
        for &edge in &self.ordered_graph.nodes[node].incident_edges {
            guard.step()?;
            let edge = &self.ordered_graph.edges[edge];
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            if adjacent == other {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
struct NearReplacements {
    entries: HashMap<usize, HashSet<usize>>,
    references: usize,
}

impl NearReplacements {
    fn prepare(
        &mut self,
        arena: &GraphArena,
        node: usize,
        guard: &mut WorkGuard<'_>,
    ) -> Result<(), AssignNearsError> {
        if let Entry::Vacant(entry) = self.entries.entry(node) {
            let old = &arena.node_state[node].nears;
            if old.len() > REFERENCE_LIMIT - self.references {
                return Err(AssignNearsError::ReferenceLimit);
            }
            self.references += old.len();
            let mut new = HashSet::with_capacity(old.len() + 1);
            for &neighbor in old {
                guard.step()?;
                new.insert(neighbor);
            }
            entry.insert(new);
        }
        Ok(())
    }

    fn insert(&mut self, node: usize, neighbor: usize) -> Result<(), AssignNearsError> {
        let row = self.entries.get_mut(&node).expect("prepared near row");
        if !row.contains(&neighbor) {
            if self.references == REFERENCE_LIMIT {
                return Err(AssignNearsError::ReferenceLimit);
            }
            row.insert(neighbor);
            self.references += 1;
        }
        Ok(())
    }
}

fn commit_nears(
    states: &mut [NodeState],
    replacements: Vec<(usize, HashSet<usize>)>,
    mut finish: impl FnMut(&[NodeState]) -> Result<(), WorkError>,
) -> Result<(), WorkError> {
    let mut pending = NearCommit {
        states,
        originals: Vec::with_capacity(replacements.len()),
    };
    for (node, new) in replacements {
        let original = std::mem::replace(&mut pending.states[node].nears, new);
        pending.originals.push((node, original));
        finish(pending.states)?;
    }
    pending.originals.clear();
    Ok(())
}

struct NearCommit<'a> {
    states: &'a mut [NodeState],
    originals: Vec<(usize, HashSet<usize>)>,
}

impl Drop for NearCommit<'_> {
    fn drop(&mut self) {
        for (node, orig) in self.originals.drain(..) {
            self.states[node].nears = orig;
        }
    }
}

#[cfg(test)]
mod tests;
