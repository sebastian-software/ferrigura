// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go and internal/layoutgraph/edge.go.

use std::collections::HashMap;

use super::{CROSSING_COST_WEIGHT, GraphArena, SourceEdgeAbduction, sizeless::box_orientation};
use crate::layout_graph::count_segment_crossings;
use crate::limits::{Cancellation, WorkError, scoring::ScoringPoll};
use crate::node_shape::{
    D2ShapeKind, PortShape, PortSide, PositionedD2Shape, positioned_shape_ports,
    positioned_table_column_port,
};
use crate::{NodeGeometry, Point};

#[derive(Clone, Copy, Default)]
pub(super) struct FacingColumnPorts {
    pub(super) orientation: Option<i8>,
    pub(super) ports: [Option<Point>; 2],
}

impl GraphArena {
    pub(crate) fn source_column_crossing_cost(
        &self,
        node: usize,
        abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let poll = ScoringPoll::new(cancellation)?;
        if self.source_shape_kind(node) != D2ShapeKind::Table {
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
        let count = count_segment_crossings(&segments, cancellation)?;
        let view = self.node_state[node]
            .graph
            .expect("source table belongs to a view");
        #[allow(clippy::cast_precision_loss)]
        let cost = CROSSING_COST_WEIGHT * count as f64 * self.view(view).cell_size;
        Ok(cost)
    }

    pub(in crate::layout_graph::source_views) fn source_alignment_column_ports(
        &self,
        edge: usize,
    ) -> [Option<Point>; 2] {
        self.source_facing_column_ports(edge, [None; 2]).ports
    }

    pub(super) fn source_facing_column_ports(
        &self,
        edge_slot: usize,
        replacements: [Option<usize>; 2],
    ) -> FacingColumnPorts {
        let Some(&columns) = self.edge_columns.get(&edge_slot) else {
            return FacingColumnPorts::default();
        };
        if columns == [None; 2] {
            return FacingColumnPorts::default();
        }
        let edge = &self.ordered_graph.edges[edge_slot];
        let endpoints = [
            replacements[0].unwrap_or(edge.from),
            replacements[1].unwrap_or(edge.to),
        ];
        let [from, to] = endpoints.map(|node| self.node_box(node).expect("edge endpoint exists"));
        let orientation = box_orientation(from, to);
        let sides = match orientation {
            Some(-3..=-1) => [PortSide::Right, PortSide::Left],
            Some(1..=3) => [PortSide::Left, PortSide::Right],
            _ => return FacingColumnPorts::default(),
        };
        let ports = [0, 1].map(|index| {
            let column = columns[index]?;
            self.source_column_port(endpoints[index], sides[index], column)
        });
        FacingColumnPorts { orientation, ports }
    }

    fn source_column_port(&self, node: usize, side: PortSide, column: usize) -> Option<Point> {
        let area = self.node_box(node).ok()??;
        let body = NodeGeometry {
            id: String::new(),
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
        };
        let kind = self.source_shape_kind(node);
        let mut shape = PositionedD2Shape::new(kind.type_name(), &body)?;
        if kind == D2ShapeKind::Table {
            shape.set_table_columns(u16::try_from(self.node_state[node].table_columns).ok()?);
        }
        let policy = shape.port_policy()?;
        if matches!(policy, PortShape::Table(_)) {
            let column = u16::try_from(column).ok()?;
            return positioned_table_column_port(policy, &body, side, column);
        }
        positioned_shape_ports(policy, &body)
            .filter(|port| port.side == side)
            .nth(column)
            .map(|port| port.point)
    }
}

#[cfg(test)]
mod tests;
