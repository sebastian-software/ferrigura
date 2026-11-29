// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go and internal/layoutgraph/edge.go.

use std::collections::HashMap;

use super::{CROSSING_COST_WEIGHT, GraphArena, SourceEdgeAbduction};
use crate::context::{Cancellation, Cancelled};
use crate::layout_graph::geometry::crossings::count_segment_crossings_context;
use crate::placement_cost::poll::ScoringPoll;

impl GraphArena {
    pub(crate) fn source_column_crossing_cost(
        &self,
        node: usize,
        abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        let poll = ScoringPoll::new(cancellation)?;
        if !self.source_is_table(node) {
            return Ok(0.0);
        }
        let mut replacements = HashMap::new();
        for (index, record) in abductions.unwrap_or_default().iter().enumerate() {
            poll.at(index)?;
            replacements.insert(record.edge, [record.original_from, record.original_to]);
        }
        let mut segments = Vec::new();
        for (index, &edge) in self.ordered_graph.nodes[node]
            .incident_edges
            .iter()
            .enumerate()
        {
            poll.at(index)?;
            let facing = self.source_facing_column_ports(
                edge,
                replacements.get(&edge).copied().unwrap_or_default(),
            );
            if let [Some(from), Some(to)] = facing.ports {
                segments.push([from, to]);
            }
        }
        let count = count_segment_crossings_context(&segments, cancellation)?;
        let view = self.node_state[node]
            .graph
            .expect("source table belongs to a view");
        #[allow(clippy::cast_precision_loss)]
        let cost = CROSSING_COST_WEIGHT * count as f64 * self.view(view).cell_size;
        Ok(cost)
    }
}

#[cfg(test)]
mod tests;
