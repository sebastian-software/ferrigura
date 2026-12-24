// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sized_optimizer.go.

use super::*;
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::layout_graph::MAX_EDGES;
use crate::layout_graph::source_views::{LongDistanceNeighborRequirements, SourceEdgeAbduction};
use crate::limits::{Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

impl GraphArena {
    /// Prepare the sized solver from the already aligned, positioned source view.
    pub(crate) fn prepare_sized_optimizer(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        abductions: &[SourceEdgeAbduction],
        obstacle_count: usize,
        cancellation: Cancellation<'_>,
    ) -> Result<Option<Point>, GuardedOptimizerError> {
        let graph = self.view(view);
        if graph.nodes.len() > MAX_NODES
            || graph.edges.len() > MAX_EDGES
            || abductions.len() > MAX_EDGES
            || obstacle_count > crate::layout_graph::source_views::preflight::REFERENCE_LIMIT
        {
            return Err(Error::WorkLimit.into());
        }
        let cell = graph.cell_size;
        if !cell.is_finite() || cell < 1.0 || cell.trunc() != cell {
            return Err(Error::InvalidGraph.into());
        }
        let mut work = OptimizationWorkGuard::new(
            cancellation,
            "LocalOptimizeSetup",
            MAX_OPTIMIZATION_WORK_UNITS,
        )?;
        self.validate_optimizer_nodes(view, &mut work)?;
        let fixed_origin = self.view(view).nodes.iter().find_map(|&node| {
            if self.owning_container(node) != root {
                return None;
            }
            self.node_state[node]
                .top_left
                .and_then(|point| self.ordered_graph.nodes[node].fixed_origin(point))
        });
        for index in 0..self.view(view).nodes.len() {
            work.step()?;
            let slot = self.view(view).nodes[index];
            let requirements =
                self.sized_neighbor_requirements(slot, cell as i64, abductions, &mut work)?;
            if let Some(requirements) = requirements {
                self.node_state[slot].long_distance_neighbors = requirements;
            }
        }
        work.finish()?;
        Ok(fixed_origin)
    }

    fn sized_neighbor_requirements(
        &self,
        node: usize,
        cell: i64,
        abductions: &[SourceEdgeAbduction],
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<Option<FastHashMap<usize, LongDistanceNeighborRequirements>>, GuardedOptimizerError>
    {
        let mut abducted = FastHashSet::default();
        for abduction in abductions {
            work.step()?;
            self.ordered_graph
                .edges
                .get(abduction.edge)
                .ok_or(Error::InvalidGraph)?;
            let current =
                abduction.current_from == Some(node) || abduction.current_to == Some(node);
            let original = abduction.original_from.is_some() || abduction.original_to.is_some();
            // In Go any remembered original endpoint takes its earlier skip branch.
            if current && original {
                abducted.insert(abduction.edge);
            }
        }
        let edges = &self.ordered_graph.nodes[node].incident_edges;
        let mut requirements =
            FastHashMap::<usize, LongDistanceNeighborRequirements>::with_capacity_and_hasher(
                edges.len(),
                FastBuildHasher,
            );
        for &slot in edges {
            work.step()?;
            let edge = self
                .ordered_graph
                .edges
                .get(slot)
                .ok_or(Error::InvalidGraph)?;
            let adjacent = if edge.from == node {
                edge.to
            } else if edge.to == node {
                edge.from
            } else {
                return Err(Error::InvalidGraph.into());
            };
            if abducted.contains(&slot) {
                continue;
            }
            let entry = requirements.entry(adjacent).or_default();
            entry.edge_count += 1;
            entry.max_width = entry.max_width.max(edge.min_width as i64);
            entry.max_height = entry.max_height.max(edge.min_height as i64);
        }
        for requirement in requirements.values() {
            work.step()?;
            if requirement.edge_count >= 3
                && (requirement.max_width > cell || requirement.max_height > cell)
            {
                return Ok(Some(requirements));
            }
        }
        Ok(None)
    }
}
