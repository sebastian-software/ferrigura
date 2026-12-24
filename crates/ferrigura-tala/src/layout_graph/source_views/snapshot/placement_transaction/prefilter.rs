// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_prefilter.go.

use super::{Box, GraphArena, PlacementTransaction, commit::may_interact};
use crate::Point;
use crate::fast_hash::{FastBuildHasher, FastHashMap};
use crate::layout_graph::geometry::boxes_overlap;
use crate::limits::MAX_TOPOLOGY_DEPTH;

impl PlacementTransaction {
    /// Predicts overlap rejection for translations of independently stored
    /// node positions. A false result leaves the decision to Commit.
    pub(crate) fn placement_rejected(
        &self,
        arena: &GraphArena,
        moving: &[usize],
        positions: &[Point],
    ) -> bool {
        let view = self.view;
        if moving.is_empty()
            || moving.len() != positions.len()
            || !arena.clusters(view).is_empty()
            || !arena.sequences(view).is_empty()
        {
            return false;
        }
        let mut movers = FastHashMap::with_capacity_and_hasher(moving.len(), FastBuildHasher);
        for (&node, &point) in moving.iter().zip(positions) {
            if self.geometry.body(arena, node).is_none() || movers.insert(node, point).is_some() {
                return false;
            }
        }

        let nodes = &arena.view(view).nodes;
        let reuse_index = self.exceptions.ready && self.geometry.order.as_slice() == nodes;
        for &node in nodes {
            let Some(point) = movers.get(&node).copied() else {
                continue;
            };
            let state = &arena.node_state[node];
            let children = arena.containers(view);
            if state.top_left.is_none()
                || state.cluster.is_some()
                || state.sequence.is_some()
                || state.is_container
                || state.is_cluster_vessel
                || children.get(&Some(node)).is_some_and(|row| !row.is_empty())
            {
                continue;
            }
            let record = &arena.ordered_graph.nodes[node];
            let candidate = Box {
                x: point.x,
                y: point.y,
                width: record.width,
                height: record.height,
            };
            let prior = self.geometry.body(arena, node).expect("validated mover");
            if !candidate.valid()
                || prior.origin == Some(point)
                    && prior.width == candidate.width
                    && prior.height == candidate.height
            {
                continue;
            }
            let Some(ancestors) = prefilter_ancestors(arena, node) else {
                return false;
            };
            let set = &self.existing;
            let near = set.index.get(&node).map(|&i| set.near[i].as_slice());
            for (position, &other) in nodes.iter().enumerate() {
                if node == other
                    || movers.contains_key(&other)
                    || self.options.affect_containers
                        && (arena.node_state[other].is_container
                            || children
                                .get(&Some(other))
                                .is_some_and(|row| !row.is_empty()))
                {
                    continue;
                }
                let Ok(Some(area)) = arena.node_box(other) else {
                    continue;
                };
                if !area.valid()
                    || !may_interact(candidate, area)
                    || ancestors.contains(&other)
                    || reuse_index && self.exceptions.order.get(position) != Some(&other)
                    || near
                        .is_some_and(|near| set.index.get(&other).is_some_and(|i| near.contains(i)))
                {
                    continue;
                }
                let Ok(gap) = arena.node_gap_counted(node, other, point, &mut 0) else {
                    return false;
                };
                if boxes_overlap(candidate, area, gap as f64)
                    && self.geometry.owns_top_left(arena, node)
                    && self.geometry.owns_top_left(arena, other)
                {
                    return true;
                }
            }
        }
        false
    }
}

fn prefilter_ancestors(arena: &GraphArena, node: usize) -> Option<Vec<usize>> {
    let mut chain = Vec::new();
    let mut parent = arena.ancestry_parent(node);
    while let Some(slot) = parent {
        if slot == node || chain.contains(&slot) || chain.len() >= MAX_TOPOLOGY_DEPTH {
            return None;
        }
        chain.push(slot);
        parent = arena.ancestry_parent(slot);
    }
    Some(chain)
}
