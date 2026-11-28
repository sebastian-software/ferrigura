// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5:
// internal/placement/node_placement.go and internal/proximity/nears.go.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::hierarchy_preprocess::{Abduction, Scope};
use super::{LayoutGraph, Shape, tree_preprocess::TreePreprocess};
use crate::Error;

mod common_uncle;
pub(super) mod fitting;
mod herding;
pub(super) mod leaf;
mod near_assignment;
pub(super) mod orientation;
pub(super) mod routing;
mod trees;
pub(super) mod workspace;
pub use fitting::{FittedContainer, PlacedBody, PlacedContainer};
pub use herding::HerdSide;
use herding::Herds;
use near_assignment::assign_nears;

const MAX_NEAR_WORK: usize = 61_440_000;

#[derive(Serialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub(super) enum Checkpoint {
    Order {
        #[serde(flatten)]
        scope: Scope,
        #[serde(rename = "childOrder")]
        child_order: Vec<i64>,
    },
    Proximity {
        container: Option<i64>,
        nears: Vec<NodeNears>,
    },
}

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct NodeNears {
    id: i64,
    nears: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    herd: Option<HerdSide>,
}

pub(super) fn checkpoint(
    graph: &LayoutGraph,
    fitted: Option<&[FittedContainer]>,
) -> Result<Vec<Checkpoint>, Error> {
    if graph.nodes.len() <= 1 {
        return Ok(Vec::new());
    }
    let plan = ScopePlan::new(graph)?;
    trace_scopes(graph, &plan, fitted)
}

struct ScopePlan {
    scopes: Vec<Scope>,
    scope_slots: HashMap<Option<i64>, usize>,
}

enum Visit {
    Order { slot: usize, child_order: Vec<i64> },
    Place { slot: usize, parent: Option<usize> },
}

impl ScopePlan {
    fn new(graph: &LayoutGraph) -> Result<Self, Error> {
        Self::for_topology(graph, &graph.tree_preprocess()?, false)
    }

    fn for_topology(
        graph: &LayoutGraph,
        trees: &TreePreprocess,
        allow_unary_leaf: bool,
    ) -> Result<Self, Error> {
        if !graph.leaf_clusters(trees, &[])?.clusters.is_empty() {
            return Err(Error::UnsupportedGraph);
        }
        Self::after_grouping(graph, trees, allow_unary_leaf)
    }

    fn after_grouping(
        graph: &LayoutGraph,
        trees: &TreePreprocess,
        allow_unary_leaf: bool,
    ) -> Result<Self, Error> {
        Self::after_grouping_with_sentinels(graph, trees, allow_unary_leaf, &[])
    }

    fn after_grouping_with_sentinels(
        graph: &LayoutGraph,
        trees: &TreePreprocess,
        allow_unary_leaf: bool,
        sentinels: &[bool],
    ) -> Result<Self, Error> {
        if graph
            .nodes
            .iter()
            .any(|node| !node.children.is_empty() && node.shape != Shape::Square)
            || trees.nodes.len() != graph.nodes.len()
            || trees.edges.len() != graph.edges.len()
        {
            return Err(Error::UnsupportedGraph);
        }
        let hierarchy = graph.hierarchy_for_with_sentinels(trees, sentinels);
        let scope_slots: HashMap<_, _> = hierarchy
            .scopes
            .iter()
            .enumerate()
            .map(|(slot, scope)| (scope.container, slot))
            .collect();
        if graph.nodes.iter().any(|node| {
            !node.children.is_empty()
                && !scope_slots.contains_key(&Some(node.id))
                // A source hierarchy can own a unary leaf. That omitted
                // scope contributes neither sibling nears nor rebound edges
                // of its own at the restored routing stage.
                && (!allow_unary_leaf
                    || !matches!(node.children.as_slice(), [child] if graph.nodes[*child].children.is_empty()))
        }) {
            return Err(Error::UnsupportedGraph);
        }
        Ok(Self {
            scopes: hierarchy.scopes,
            scope_slots,
        })
    }

    fn visits(&self) -> Vec<Visit> {
        let mut visits = Vec::new();
        let mut pending = vec![(0, None, false)];
        while let Some((slot, parent, returning)) = pending.pop() {
            if returning {
                visits.push(Visit::Place { slot, parent });
                continue;
            }
            let scope = &self.scopes[slot];
            let child_order = place_children_order(&scope.nodes, &scope.abductions);
            pending.push((slot, parent, true));
            pending.extend(
                child_order
                    .iter()
                    .rev()
                    .filter_map(|&id| self.scope_slots.get(&Some(id)).copied())
                    .map(|child| (child, Some(slot), false)),
            );
            visits.push(Visit::Order { slot, child_order });
        }
        visits
    }

    fn inherited(&self, parent: Option<usize>) -> &[Abduction] {
        parent.map_or(&[], |parent| self.scopes[parent].abductions.as_slice())
    }
}

fn trace_scopes(
    graph: &LayoutGraph,
    plan: &ScopePlan,
    fitted: Option<&[FittedContainer]>,
) -> Result<Vec<Checkpoint>, Error> {
    let mut trace = Vec::new();
    let mut near_work = MAX_NEAR_WORK;
    let node_slots = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let mut herds = fitted
        .map(|fitted| Herds::new(graph, &node_slots, fitted))
        .transpose()?;
    for visit in plan.visits() {
        match visit {
            Visit::Order { slot, child_order } => {
                trace.push(Checkpoint::Order {
                    scope: plan.scopes[slot].clone(),
                    child_order,
                });
            }
            Visit::Place { slot, parent } => {
                let scope = &plan.scopes[slot];
                let inherited = plan.inherited(parent);
                let mut nears = assign_nears(graph, &node_slots, scope, inherited, &mut near_work)?;
                if let Some(herds) = &mut herds {
                    herds.assign(scope, inherited, &mut near_work)?;
                    for node in &mut nears {
                        node.herd = herds.side(node.id);
                    }
                    herds.complete(scope.container)?;
                }
                trace.push(Checkpoint::Proximity {
                    container: scope.container,
                    nears,
                });
            }
        }
    }
    Ok(trace)
}

fn place_children_order(nodes: &[i64], abductions: &[Abduction]) -> Vec<i64> {
    let slots: HashMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(slot, id)| (*id, slot))
        .collect();
    let mut adjacency = vec![Vec::new(); nodes.len()];
    let mut connected = HashSet::with_capacity(abductions.len());
    for edge in abductions {
        let (Some(from), Some(to)) = (edge.current_from, edge.current_to) else {
            continue;
        };
        let (Some(&from), Some(&to)) = (slots.get(&from), slots.get(&to)) else {
            continue;
        };
        if connected.insert((from.min(to), from.max(to))) {
            adjacency[from].push(to);
            if from != to {
                adjacency[to].push(from);
            }
        }
    }
    let mut starts: Vec<_> = (0..nodes.len()).collect();
    starts.sort_unstable_by_key(|&slot| (adjacency[slot].len(), slot));

    let mut order = Vec::with_capacity(nodes.len());
    let mut visited = vec![false; nodes.len()];
    let mut queue = Vec::new();
    for start in starts {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push(start);
        let mut next = 0;
        while let Some(&node) = queue.get(next) {
            order.push(nodes[node]);
            next += 1;
            for &adjacent in &adjacency[node] {
                if !visited[adjacent] {
                    visited[adjacent] = true;
                    queue.push(adjacent);
                }
            }
        }
    }
    order
}

#[cfg(test)]
mod tests;
