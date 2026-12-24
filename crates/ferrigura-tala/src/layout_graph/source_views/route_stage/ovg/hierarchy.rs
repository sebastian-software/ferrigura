// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_hierarchy.go.

use std::collections::hash_map::Entry;

use super::{SourceOvgBuild, SourceRouteGuard, ports::SourceOvg};
use crate::Error;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::source_views::{GraphArena, HierarchyId, ViewId};

const OVG_PADDING: f64 = 20.0;
const MAX_SEARCH_WORK: f64 = 120_000_000.0;

mod build;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) mod proof;
mod ranks;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(crate) enum RoutingHierarchy {
    Whole(HierarchyId),
    Local(HierarchyId, Option<usize>),
}

impl RoutingHierarchy {
    pub(crate) fn levels(self, arena: &GraphArena, view: ViewId) -> FastHashMap<usize, usize> {
        match self {
            Self::Whole(hierarchy) => arena.hierarchy_records[hierarchy.0].levels.clone(),
            Self::Local(hierarchy, parent) => arena
                .view(view)
                .nodes
                .iter()
                .filter(|&&node| {
                    arena.node_state[node].hierarchy == Some(hierarchy)
                        && arena.ordered_graph.nodes[node].parent == parent
                })
                .map(|&node| {
                    (
                        node,
                        arena.hierarchy_records[hierarchy.0]
                            .levels
                            .get(&node)
                            .copied()
                            .unwrap_or_default(),
                    )
                })
                .collect(),
        }
    }
}

impl GraphArena {
    pub(crate) fn source_routing_hierarchies(
        &self,
        view: ViewId,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<FastHashMap<usize, RoutingHierarchy>, Error> {
        let graph = self.view(view);
        let mut membership = FastHashMap::default();
        let mut whole = FastHashMap::default();
        let mut local_needed = false;
        for &node in &graph.nodes {
            work.step(stage)?;
            let Some(hierarchy) = self.node_state[node].hierarchy else {
                continue;
            };
            let keep = match whole.entry(hierarchy) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let keep = self.keep_source_hierarchy_lanes(
                        hierarchy,
                        self.ordered_graph.nodes[node].parent,
                        graph.edges.len(),
                        work,
                        stage,
                    )?;
                    *entry.insert(keep)
                }
            };
            local_needed |= !keep;
            if keep {
                membership.insert(node, RoutingHierarchy::Whole(hierarchy));
            }
        }
        if local_needed {
            let mut groups = FastHashSet::default();
            for &edge in &graph.edges {
                work.step(stage)?;
                let edge = &self.ordered_graph.edges[edge];
                if let Some(hierarchy) = self.node_state[edge.from].hierarchy
                    && edge.from != edge.to
                    && !whole.get(&hierarchy).copied().unwrap_or(false)
                    && self.node_state[edge.to].hierarchy == Some(hierarchy)
                {
                    let [from, to] =
                        [edge.from, edge.to].map(|node| self.ordered_graph.nodes[node].parent);
                    if from == to {
                        groups.insert(RoutingHierarchy::Local(hierarchy, from));
                    }
                }
            }
            for &node in &graph.nodes {
                work.step(stage)?;
                if let Some(hierarchy) = self.node_state[node].hierarchy {
                    let group =
                        RoutingHierarchy::Local(hierarchy, self.ordered_graph.nodes[node].parent);
                    if groups.contains(&group) {
                        membership.insert(node, group);
                    }
                }
            }
        }
        work.check()?;
        Ok(membership)
    }

    fn keep_source_hierarchy_lanes(
        &self,
        hierarchy: HierarchyId,
        parent: Option<usize>,
        edge_count: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut left = f64::INFINITY;
        let mut top = f64::INFINITY;
        let mut right = f64::NEG_INFINITY;
        let mut bottom = f64::NEG_INFINITY;
        let mut single_container = true;
        for &node in self.hierarchy_records[hierarchy.0].levels.keys() {
            work.step(stage)?;
            let point = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            let record = &self.ordered_graph.nodes[node];
            single_container &= record.parent == parent;
            left = left.min(point.x);
            top = top.min(point.y);
            right = right.max(point.x + record.width);
            bottom = bottom.max(point.y + record.height);
        }
        if single_container {
            return Ok(true);
        }
        let columns = 1.0 + ((right - left) / OVG_PADDING).ceil();
        let rows = 1.0 + ((bottom - top) / OVG_PADDING).ceil();
        let points = columns * rows;
        let heap_levels = 1.0 + points.log2().ceil();
        Ok(2.0 * points * heap_levels * edge_count as f64 <= MAX_SEARCH_WORK)
    }
}

#[cfg(test)]
mod build_tests;
