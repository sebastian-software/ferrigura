// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{edge,node}.go.

use std::collections::HashMap;

use super::{GraphArena, overlap::box_orientation};
use crate::layout_graph::Shape;
use crate::node_shape::{
    D2ShapeKind, PortShape, PortSide, PositionedD2Shape, positioned_shape_ports,
    positioned_table_column_port,
};
use crate::{Graph, NodeGeometry, Point};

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
        column_port(policy, &body, side, column)
    }
}

fn column_port(
    shape: PortShape,
    body: &NodeGeometry,
    side: PortSide,
    column: usize,
) -> Option<Point> {
    if matches!(shape, PortShape::Table(_)) {
        return positioned_table_column_port(shape, body, side, u16::try_from(column).ok()?);
    }
    positioned_shape_ports(shape, body)
        .filter(|port| port.side == side)
        .nth(column)
        .map(|port| port.point)
}

#[derive(Clone, Copy)]
pub(crate) struct ColumnConnection {
    /// Original endpoints in authored edge orientation.
    pub(crate) endpoints: [usize; 2],
    pub(crate) columns: [Option<u16>; 2],
}

pub(crate) struct ColumnAbduction {
    pub(crate) edge: usize,
    pub(crate) endpoints: [Option<usize>; 2],
}

#[derive(Default)]
pub(crate) struct LocalTablePorts {
    pub(crate) shapes: Vec<PortShape>,
    pub(crate) connections: Vec<Option<ColumnConnection>>,
    pub(crate) abductions: Vec<ColumnAbduction>,
}

impl LocalTablePorts {
    pub(crate) fn for_authored(
        graph: &Graph,
        count: usize,
        indices: &HashMap<&str, usize>,
    ) -> Self {
        let mut shapes = vec![PortShape::Square; count];
        for node in &graph.nodes {
            if let Some(index) = indices.get(node.id.as_str())
                && let Ok(shape) = Shape::parse(node)
            {
                shapes[*index] = shape.into();
            }
        }
        Self {
            shapes,
            ..Self::default()
        }
    }

    pub(crate) fn is_table(&self, node: usize) -> bool {
        matches!(self.shapes.get(node), Some(PortShape::Table(_)))
    }

    pub(crate) fn connection(&self, edge: usize) -> Option<ColumnConnection> {
        self.connections.get(edge).copied().flatten()
    }

    pub(crate) fn facing_segment(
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
        // Column ports face along the horizontal component of the box orientation.
        let horizontal = i8::from(first.x > second.x + second.width)
            - i8::from(first.x + first.width < second.x);
        let [first_side, second_side] = match horizontal {
            -1 => [PortSide::Right, PortSide::Left],
            1 => [PortSide::Left, PortSide::Right],
            _ => return None,
        };
        Some([
            column_port(
                self.shapes[from],
                first,
                first_side,
                usize::from(from_column),
            )?,
            column_port(self.shapes[to], second, second_side, usize::from(to_column))?,
        ])
    }
}
