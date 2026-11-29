// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{compaction,moves}.go.

use super::{CompactionCost, CompactionScoreRequest, GraphArena, GuardedOptimizerError};
use crate::{
    Error, layout_graph::source_views::scoring::SourceEdgeLengthOptions, limits::Cancellation,
};

impl GraphArena {
    pub(crate) fn score_source_compaction(
        &mut self,
        request: CompactionScoreRequest<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, GuardedOptimizerError> {
        let options = |include_node_sizes| SourceEdgeLengthOptions {
            abductions: request.edge_abductions,
            include_node_sizes,
            enforce_minimum_gap: false,
            penalize_direction: true,
        };
        match request.cost {
            CompactionCost::EdgeLength { include_sizes } => {
                self.source_nodes_edge_length(request.nodes, options(include_sizes), cancellation)
            }
            CompactionCost::Symmetry => {
                self.source_nodes_symmetry(request.nodes, request.edge_abductions, cancellation)
            }
            CompactionCost::NodeEdgeLength { include_sizes } => {
                self.source_node_edge_length(request.node()?, options(include_sizes), cancellation)
            }
            CompactionCost::ColumnCrossing => self.source_column_crossing_cost(
                request.node()?,
                request.edge_abductions,
                cancellation,
            ),
            CompactionCost::NodeSymmetry => {
                self.source_node_symmetry(request.node()?, request.edge_abductions, cancellation)
            }
        }
        .map_err(GuardedOptimizerError::from)
    }
}

impl CompactionScoreRequest<'_> {
    fn node(&self) -> Result<usize, Error> {
        let &[node] = self.nodes else {
            return Err(Error::InvalidGraph);
        };
        Ok(node)
    }
}
