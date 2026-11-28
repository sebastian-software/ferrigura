// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go and internal/layoutgraph/edge.go.

use std::collections::HashMap;

use super::{Bounds, EdgeCost};
use crate::layout_graph::count_segment_crossings;
use crate::limits::{Cancellation, WorkError, scoring::ScoringPoll};
use crate::ovg_seed::{PortShape, PortSide, positioned_shape_ports, positioned_table_column_port};
use crate::{NodeGeometry, Point};

#[cfg(test)]
mod tests;

/// The source uses the same weight for graph and local column crossings.
pub(in crate::sizeless) const CROSSING_COST_WEIGHT: f64 = 0.110_592;

#[derive(Clone, Copy)]
pub(super) struct ColumnConnection {
    /// Original endpoints in authored edge orientation.
    pub(super) endpoints: [usize; 2],
    pub(super) columns: [Option<u16>; 2],
}

pub(super) struct ColumnAbduction {
    pub(super) edge: usize,
    pub(super) endpoints: [Option<usize>; 2],
}

#[derive(Default)]
pub(super) struct TablePorts {
    pub(super) shapes: Vec<PortShape>,
    pub(super) connections: Vec<Option<ColumnConnection>>,
    pub(super) abductions: Vec<ColumnAbduction>,
}

impl EdgeCost {
    pub(in crate::sizeless) fn table_column_crossing(
        &self,
        node: usize,
        positions: &[NodeGeometry],
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let poll = ScoringPoll::new(cancellation)?;
        let tables = &self.table_ports;
        if !matches!(tables.shapes.get(node), Some(PortShape::Table(_))) {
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
        let count = count_segment_crossings(&segments, cancellation)?;
        // The count is bounded by the number of pairs of prepared graph edges.
        #[allow(clippy::cast_precision_loss)]
        Ok(CROSSING_COST_WEIGHT * count as f64 * self.cell_size)
    }
}

impl TablePorts {
    fn facing_segment(
        &self,
        connection: ColumnConnection,
        replacements: [Option<usize>; 2],
        positions: &[NodeGeometry],
    ) -> Option<[Point; 2]> {
        let [Some(from_column), Some(to_column)] = connection.columns else {
            return None;
        };
        let [from, to] = [
            replacements[0].unwrap_or(connection.endpoints[0]),
            replacements[1].unwrap_or(connection.endpoints[1]),
        ];
        let first = &positions[from];
        let second = &positions[to];
        let [source_side, target_side] =
            match Bounds::from(first).direction_relative_to(Bounds::from(second))? {
                -3..=-1 => [PortSide::Right, PortSide::Left],
                1..=3 => [PortSide::Left, PortSide::Right],
                _ => return None,
            };
        Some([
            column_port(self.shapes[from], first, source_side, from_column)?,
            column_port(self.shapes[to], second, target_side, to_column)?,
        ])
    }
}

fn column_port(
    shape: PortShape,
    node: &NodeGeometry,
    side: PortSide,
    column: u16,
) -> Option<Point> {
    if matches!(shape, PortShape::Table(_)) {
        return positioned_table_column_port(shape, node, side, column);
    }
    // The source uses the indexed side port for a non-table endpoint.
    positioned_shape_ports(shape, node)
        .filter(|port| port.side == side)
        .nth(usize::from(column))
        .map(|port| port.point)
}
