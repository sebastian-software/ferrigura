// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{connected_set,node}.go.

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::layout_graph::ancestry::{Ownership, is_descendant_of};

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
        self.traverse(start, excluded, neighbors, ownership, step, false)
    }

    /// Returns the same membership using the source's owner index on larger
    /// nested graphs. Callers that depend on traversal order use `connected`.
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
        let indexed =
            self.node_count >= 32 && (!self.clusters.is_empty() || self.containers.len() > 1);
        self.traverse(start, excluded, neighbors, ownership, step, indexed)
    }

    fn traverse<Failure, Neighbors>(
        self,
        start: Node,
        exclude: &[Node],
        mut neighbors: impl FnMut(Node) -> Neighbors,
        mut ownership: impl FnMut(Node) -> Ownership<Node>,
        mut step: impl FnMut() -> Result<(), Failure>,
        indexed: bool,
    ) -> Result<Vec<Node>, Failure>
    where
        Neighbors: IntoIterator,
        Neighbors::Item: Borrow<Node>,
    {
        let excluded = exclude.iter().copied().collect::<HashSet<_>>();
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
        let owners = indexed.then(|| {
            let mut owners = HashMap::<Node, Vec<Node>>::new();
            for (owner, children) in containers.clone().chain(cluster_views.clone()) {
                for &child in children {
                    owners.entry(child).or_default().push(owner);
                }
            }
            owners
        });

        let mut pending = vec![start];
        let mut queued = HashSet::from([start]);
        let mut reached = Vec::new();
        let mut head = 0;
        while let Some(&node) = pending.get(head) {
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
                    pending.push(peer);
                }
            };
            neighbors(node)
                .into_iter()
                .map(|peer| *peer.borrow())
                .filter(|peer| !excluded.contains(peer))
                .chain(cluster_members(node))
                .for_each(&mut enqueue);
            if let Some(owners) = &owners {
                if let Some(owners) = owners.get(&node) {
                    owners.iter().copied().for_each(&mut enqueue);
                }
                if !excluded.contains(&node)
                    && let Some(children) =
                        self.children(node).filter(|rows| allowed_children(rows))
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
