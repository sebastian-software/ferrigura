// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go.

use std::collections::HashMap;

use super::EdgeCost;
use crate::NodeGeometry;
use crate::context::{Cancellation, Cancelled};
use crate::layout_graph::geometry::crossings::count_segment_crossings_context;
use crate::placement_cost::poll::ScoringPoll;

#[cfg(test)]
mod tests;

/// The source uses the same weight for graph and local column crossings.
pub(in crate::sizeless) const CROSSING_COST_WEIGHT: f64 = 0.110_592;

impl EdgeCost {
    pub(in crate::sizeless) fn table_column_crossing(
        &self,
        node: usize,
        positions: &[NodeGeometry],
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        let poll = ScoringPoll::new(cancellation)?;
        let tables = &self.table_ports;
        if !tables.is_table(node) {
            return Ok(0.0);
        }

        let mut replacements = HashMap::new();
        for (index, abduction) in tables.abductions.iter().enumerate() {
            poll.at(index)?;
            replacements.insert(abduction.edge, abduction.endpoints);
        }

        let mut segments = Vec::new();
        for (slot, edge) in self.adjacency[node].iter().enumerate() {
            poll.at(slot)?;
            let Some(connection) = tables.connections.get(edge.index).copied().flatten() else {
                continue;
            };
            let replacement = replacements.get(&edge.index).copied().unwrap_or_default();
            if let Some(segment) = tables.facing_segment(connection, replacement, positions) {
                segments.push(segment);
            }
        }
        let count = count_segment_crossings_context(&segments, cancellation)?;
        // The count is bounded by the number of pairs of prepared graph edges.
        #[allow(clippy::cast_precision_loss)]
        Ok(CROSSING_COST_WEIGHT * count as f64 * self.cell_size)
    }
}
