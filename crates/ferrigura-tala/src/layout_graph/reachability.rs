// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node}.go.

#[cfg(any(test, feature = "oracle-probes"))]
use std::collections::{BTreeSet, HashMap, HashSet};
#[cfg(any(test, feature = "oracle-probes"))]
use std::convert::Infallible;
#[cfg(any(test, feature = "oracle-probes"))]
use std::hash::Hash;

mod owners;
pub(crate) use owners::OwnerViews;

/// Near relationships are symmetric and visited in stable node-ID order.
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) struct Nears<Node> {
    lists: HashMap<Node, BTreeSet<Node>>,
}

#[cfg(any(test, feature = "oracle-probes"))]
impl<Node> Nears<Node> {
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn new() -> Self {
        Self {
            lists: HashMap::new(),
        }
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
impl<Node: Copy + Eq + Hash + Ord> Nears<Node> {
    /// Returns whether this pair introduced a new relationship.
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn add(&mut self, first: Option<Node>, second: Option<Node>) -> bool {
        let (Some(first), Some(second)) = (first, second) else {
            return false;
        };
        if first == second {
            return false;
        }
        let added = self.lists.entry(first).or_default().insert(second);
        if added {
            self.lists.entry(second).or_default().insert(first);
        }
        added
    }

    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn neighbors(&self, node: Node) -> impl Iterator<Item = Node> + '_ {
        self.lists.get(&node).into_iter().flatten().copied()
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) struct Subgraph<Node> {
    pub nodes: Vec<Node>,
    pub edges: Vec<usize>,
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn incident_neighbors(
    graph: &super::LayoutGraph,
    node: usize,
) -> impl Iterator<Item = usize> + '_ {
    graph.nodes[node].incident_edges.iter().map(move |&slot| {
        let edge = &graph.edges[slot];
        if node == edge.from {
            edge.to
        } else {
            edge.from
        }
    })
}

/// Traverses present neighbors breadth-first in the supplied incident order.
/// The admission predicate implements scope boundaries and ignored nodes.
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn reachable<Node, Neighbors, Failure>(
    start: Node,
    mut neighbors: impl FnMut(Node) -> Neighbors,
    mut admit: impl FnMut(Node) -> bool,
    step: &mut impl FnMut() -> Result<(), Failure>,
) -> Result<Vec<Node>, Failure>
where
    Node: Copy + Eq + Hash,
    Neighbors: IntoIterator<Item = Node>,
{
    let mut pending = vec![start];
    let mut seen = HashSet::from([start]);
    let mut head = 0;
    while let Some(&node) = pending.get(head) {
        step()?;
        head += 1;
        for neighbor in neighbors(node) {
            step()?;
            if !seen.contains(&neighbor) && admit(neighbor) {
                seen.insert(neighbor);
                pending.push(neighbor);
            }
        }
    }
    Ok(pending)
}

/// Splits an already projected scope. Edges are retained in source order, once
/// per edge record per subgraph. Distinct parallel edges keep their identities.
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn split<Node, Neighbors>(
    nodes: impl IntoIterator<Item = Node>,
    edges: impl IntoIterator<Item = (usize, Node, Node)>,
    neighbors: impl FnMut(Node) -> Neighbors,
) -> Vec<Subgraph<Node>>
where
    Node: Copy + Eq + Hash,
    Neighbors: IntoIterator<Item = Node>,
{
    let result = split_guarded(nodes, edges, neighbors, || Ok::<_, Infallible>(()));
    match result {
        Ok(groups) => groups,
        Err(never) => match never {},
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn split_guarded<Node, Neighbors, Failure>(
    nodes: impl IntoIterator<Item = Node>,
    edges: impl IntoIterator<Item = (usize, Node, Node)>,
    mut neighbors: impl FnMut(Node) -> Neighbors,
    mut step: impl FnMut() -> Result<(), Failure>,
) -> Result<Vec<Subgraph<Node>>, Failure>
where
    Node: Copy + Eq + Hash,
    Neighbors: IntoIterator<Item = Node>,
{
    let nodes = nodes.into_iter();
    let mut membership = HashMap::with_capacity(nodes.size_hint().0);
    let mut groups = Vec::new();
    for start in nodes {
        step()?;
        if membership.contains_key(&start) {
            continue;
        }
        let reached = reachable(start, &mut neighbors, |_| true, &mut step)?;
        let mut group = Subgraph {
            nodes: Vec::with_capacity(reached.len()),
            edges: Vec::new(),
        };
        let index = groups.len();
        for node in reached {
            step()?;
            if let std::collections::hash_map::Entry::Vacant(slot) = membership.entry(node) {
                slot.insert(index);
                group.nodes.push(node);
            }
        }
        groups.push(group);
    }
    let mut retained = HashSet::new();
    for (edge, from, to) in edges {
        step()?;
        if !retained.insert(edge) {
            continue;
        }
        let source = membership.get(&from).copied();
        let target = membership.get(&to).copied();
        if let Some(group) = source {
            groups[group].edges.push(edge);
        }
        if let Some(group) = target
            && target != source
        {
            groups[group].edges.push(edge);
        }
    }
    Ok(groups)
}

#[cfg(test)]
mod tests;
