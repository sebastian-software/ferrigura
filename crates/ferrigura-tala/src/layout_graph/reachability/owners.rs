// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{connected_set,node}.go.

use std::borrow::Borrow;
use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::hash::Hash;
use std::thread::LocalKey;

use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::{
    ancestry::{Ownership, is_descendant_of},
    scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease},
};

#[cfg(test)]
mod tests;

/// The graph can expose more than one owner view of the same child. These
/// lists are independent of the child's effective ancestry.
#[derive(Clone, Copy)]
pub(crate) struct OwnerViews<'a, Node> {
    pub(crate) node_count: usize,
    pub(crate) containers: &'a [(Option<Node>, &'a [Node])],
    /// Cluster vessels paired with their container members in source order.
    pub(crate) clusters: &'a [(Node, &'a [Node])],
}

struct ConnectedScratch<Node> {
    queue: Vec<Node>,
    queued: FastHashSet<Node>,
    excluded: FastHashSet<Node>,
    excluded_children: FastHashMap<Node, bool>,
    first_owner: FastHashMap<Node, Node>,
    extra_owners: FastHashMap<Node, Vec<Node>>,
}

impl<Node> Default for ConnectedScratch<Node> {
    fn default() -> Self {
        Self {
            queue: Vec::new(),
            queued: FastHashSet::default(),
            excluded: FastHashSet::default(),
            excluded_children: FastHashMap::default(),
            first_owner: FastHashMap::default(),
            extra_owners: FastHashMap::default(),
        }
    }
}

thread_local! {
    static CONNECTED_SCRATCH: Cell<Option<ConnectedScratch<usize>>> = const { Cell::new(None) };
}

impl Scratch for ConnectedScratch<usize> {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &CONNECTED_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        if [
            self.queue.capacity(),
            self.queued.capacity(),
            self.excluded.capacity(),
            self.excluded_children.capacity(),
            self.first_owner.capacity(),
            self.extra_owners.capacity(),
        ]
        .into_iter()
        .any(|capacity| capacity > MAX_RETAINED_ENTRIES)
        {
            return false;
        }
        self.queue.clear();
        self.queued.clear();
        self.excluded.clear();
        self.excluded_children.clear();
        self.first_owner.clear();
        self.extra_owners.clear();
        true
    }
}

impl OwnerViews<'_, usize> {
    pub(crate) fn source_connected_set<Failure, Neighbors>(
        self,
        start: usize,
        excluded: &[usize],
        neighbors: impl FnMut(usize) -> Neighbors,
        ownership: impl FnMut(usize) -> Ownership<usize>,
        step: impl FnMut() -> Result<(), Failure>,
    ) -> Result<Vec<usize>, Failure>
    where
        Neighbors: IntoIterator,
        Neighbors::Item: Borrow<usize>,
    {
        if !self.should_index() {
            return self.connected(start, excluded, neighbors, ownership, step);
        }
        let mut scratch = ScratchLease::<ConnectedScratch<usize>>::new();
        self.traverse(
            start,
            excluded,
            neighbors,
            ownership,
            step,
            (true, &mut scratch),
        )
    }
}

impl<'a, Node: Copy + Eq + Hash> OwnerViews<'a, Node> {
    /// Preserves the breadth-first order needed for movement tie breaking.
    pub(crate) fn connected<Failure, Neighbors>(
        self,
        start: Node,
        excluded: &[Node],
        neighbors: impl FnMut(Node) -> Neighbors,
        ownership: impl FnMut(Node) -> Ownership<Node>,
        step: impl FnMut() -> Result<(), Failure>,
    ) -> Result<Vec<Node>, Failure>
    where
        Neighbors: IntoIterator,
        Neighbors::Item: Borrow<Node>,
    {
        self.traverse(
            start,
            excluded,
            neighbors,
            ownership,
            step,
            (false, &mut ConnectedScratch::default()),
        )
    }

    /// Returns the same membership using the source's owner index on larger
    /// nested graphs. Callers that depend on traversal order use `connected`.
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(crate) fn connected_set<Failure, Neighbors>(
        self,
        start: Node,
        excluded: &[Node],
        neighbors: impl FnMut(Node) -> Neighbors,
        ownership: impl FnMut(Node) -> Ownership<Node>,
        step: impl FnMut() -> Result<(), Failure>,
    ) -> Result<Vec<Node>, Failure>
    where
        Neighbors: IntoIterator,
        Neighbors::Item: Borrow<Node>,
    {
        self.traverse(
            start,
            excluded,
            neighbors,
            ownership,
            step,
            (self.should_index(), &mut ConnectedScratch::default()),
        )
    }

    fn should_index(self) -> bool {
        self.node_count >= 32 && (!self.clusters.is_empty() || self.containers.len() > 1)
    }

    fn traverse<Failure, Neighbors>(
        self,
        start: Node,
        exclude: &[Node],
        mut neighbors: impl FnMut(Node) -> Neighbors,
        mut ownership: impl FnMut(Node) -> Ownership<Node>,
        mut step: impl FnMut() -> Result<(), Failure>,
        (indexed, scratch): (bool, &mut ConnectedScratch<Node>),
    ) -> Result<Vec<Node>, Failure>
    where
        Neighbors: IntoIterator,
        Neighbors::Item: Borrow<Node>,
    {
        let ConnectedScratch {
            queue,
            queued,
            excluded,
            excluded_children,
            first_owner,
            extra_owners,
        } = scratch;
        excluded.extend(exclude.iter().copied());
        let excluded = &*excluded;
        let allowed_children =
            |children: &[Node]| !children.iter().any(|child| excluded.contains(child));
        let containers = self.containers.iter().filter_map(|&(owner, children)| {
            let owner = owner.filter(|owner| !excluded.contains(owner))?;
            allowed_children(children).then_some((owner, children))
        });
        let cluster_members = |node| {
            let members = self.clusters.iter().find(|&&(vessel, _)| node == vessel);
            members
                .into_iter()
                .flat_map(|&(_, members)| {
                    members.iter().filter_map(|member| self.children(*member))
                })
                .flatten()
                .copied()
        };
        let cluster_views = self.clusters.iter().flat_map(|&(vessel, members)| {
            members.iter().filter_map(move |&member| {
                let children = self.children(member)?;
                allowed_children(children).then_some((vessel, children))
            })
        });
        if indexed {
            for &(owner, children) in self.containers {
                if let Some(owner) = owner {
                    excluded_children
                        .entry(owner)
                        .or_insert_with(|| !allowed_children(children));
                }
            }
            for (owner, children) in containers.clone().chain(cluster_views.clone()) {
                for &child in children {
                    match first_owner.entry(child) {
                        Entry::Vacant(entry) => {
                            entry.insert(owner);
                        }
                        Entry::Occupied(_) => extra_owners.entry(child).or_default().push(owner),
                    }
                }
            }
        }
        queue.push(start);
        queued.insert(start);
        let mut reached = Vec::new();
        let mut head = 0;
        while let Some(&node) = queue.get(head) {
            head += 1;
            step()?;
            if exclude.iter().any(|&blocked| {
                is_descendant_of(Some(node), Some(blocked), &mut ownership)
                    || is_descendant_of(Some(blocked), Some(node), &mut ownership)
                        && !is_descendant_of(Some(start), Some(node), &mut ownership)
            }) {
                continue;
            }
            reached.push(node);
            let mut enqueue = |peer| {
                if queued.insert(peer) {
                    queue.push(peer);
                }
            };
            neighbors(node)
                .into_iter()
                .map(|peer| *peer.borrow())
                .filter(|peer| !excluded.contains(peer))
                .chain(cluster_members(node))
                .for_each(&mut enqueue);
            if indexed {
                if let Some(&parent) = first_owner.get(&node) {
                    enqueue(parent);
                }
                if let Some(owners) = extra_owners.get(&node) {
                    owners.iter().copied().for_each(&mut enqueue);
                }
                if !excluded.contains(&node)
                    && !excluded_children.get(&node).copied().unwrap_or_default()
                    && let Some(children) = self.children(node)
                {
                    children.iter().copied().for_each(enqueue);
                }
            } else {
                for (owner, children) in cluster_views.clone() {
                    if children.contains(&node) {
                        enqueue(owner);
                    }
                }
                for (owner, children) in containers.clone() {
                    if children.contains(&node) {
                        enqueue(owner);
                    }
                    if owner == node {
                        children.iter().copied().for_each(&mut enqueue);
                    }
                }
            }
        }
        Ok(reached)
    }

    fn children(self, node: Node) -> Option<&'a [Node]> {
        self.containers
            .iter()
            .find_map(|&(owner, children)| (owner == Some(node)).then_some(children))
    }
}
