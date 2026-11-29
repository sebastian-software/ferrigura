// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{edge,node}.go.

use super::{GraphArena, overlap::box_orientation};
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
    pub(super) fn source_is_table(&self, node: usize) -> bool {
        self.source_shape_kind(node) == D2ShapeKind::Table
    }

    pub(super) fn source_alignment_column_ports(&self, edge: usize) -> [Option<Point>; 2] {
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
