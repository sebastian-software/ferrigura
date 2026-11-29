// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go and internal/layoutgraph/edge.go.

use std::collections::HashMap;

use super::{Bounds, EdgeCost};
use crate::layout_graph::{
    count_segment_crossings,
    source_views::{GraphArena, ViewId, source_table_port_distance},
};
use crate::limits::{Cancellation, WorkError, scoring::ScoringPoll};
use crate::ovg_seed::{
    D2ShapeKind, PortShape, PortSide, PositionedD2Shape, positioned_shape_ports,
    positioned_table_column_port,
};
use crate::placement::{BoundsNode, bounding_box_values};
use crate::quality::Box;
use crate::{Error, NodeGeometry, Point};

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
pub(crate) struct TablePorts {
    pub(super) shapes: Vec<PortShape>,
    pub(super) connections: Vec<Option<ColumnConnection>>,
    pub(super) abductions: Vec<ColumnAbduction>,
    source_geometry: HashMap<i64, (PortShape, BoundsNode)>,
    local_ids: Vec<i64>,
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
    pub(super) fn without_source(shapes: Vec<PortShape>) -> Self {
        Self {
            shapes,
            ..Self::default()
        }
    }

    pub(crate) fn from_source(arena: &GraphArena, view: ViewId) -> Result<Option<Self>, Error> {
        let graph = arena.view(view);
        if !graph
            .nodes
            .iter()
            .any(|&node| arena.source_shape_kind(node) == D2ShapeKind::Table)
            && !graph.edges.iter().any(|edge| {
                arena
                    .edge_columns
                    .get(edge)
                    .is_some_and(|columns| columns.iter().any(Option::is_some))
            })
        {
            return Ok(None);
        }
        let local: HashMap<_, _> = graph.nodes.iter().copied().zip(0..).collect();
        let mut source_geometry = HashMap::new();
        let mut source_nodes = graph.nodes.clone();
        for &owner in &graph.nodes {
            source_nodes.extend(arena.all_descendants(view, Some(owner), true));
        }
        for slot in source_nodes {
            let id = arena.ordered_graph.nodes[slot].id;
            let bounds = arena.bounds_node(slot).ok_or(Error::InvalidGraph)?;
            let sample = NodeGeometry {
                id: String::new(),
                x: 0.0,
                y: 0.0,
                width: bounds.width,
                height: bounds.height,
            };
            let kind = arena.source_shape_kind(slot);
            let mut shape =
                PositionedD2Shape::new(kind.type_name(), &sample).ok_or(Error::InvalidGraph)?;
            if kind == D2ShapeKind::Table {
                shape.set_table_columns(
                    u16::try_from(arena.node_state[slot].table_columns)
                        .map_err(|_| Error::InvalidGraph)?,
                );
            }
            let policy = shape
                .port_policy()
                .unwrap_or_else(|| arena.ordered_graph.nodes[slot].shape.into());
            source_geometry.insert(id, (policy, bounds));
        }
        let local_ids: Vec<_> = graph
            .nodes
            .iter()
            .map(|&slot| arena.ordered_graph.nodes[slot].id)
            .collect();
        let shapes = local_ids.iter().map(|id| source_geometry[id].0).collect();
        let connections = graph
            .edges
            .iter()
            .map(|edge| {
                let Some(&columns) = arena.edge_columns.get(edge) else {
                    return Ok(None);
                };
                if columns == [None; 2] {
                    return Ok(None);
                }
                let columns = columns.map(|value| value.map(u16::try_from).transpose());
                let [first, second] = columns;
                let edge = &arena.ordered_graph.edges[*edge];
                Ok(Some(ColumnConnection {
                    endpoints: [local[&edge.from], local[&edge.to]],
                    columns: [
                        first.map_err(|_| Error::InvalidGraph)?,
                        second.map_err(|_| Error::InvalidGraph)?,
                    ],
                }))
            })
            .collect::<Result<_, Error>>()?;
        Ok(Some(Self {
            shapes,
            connections,
            source_geometry,
            local_ids,
            ..Self::default()
        }))
    }

    pub(super) fn source_table(&self, node: usize) -> bool {
        !self.local_ids.is_empty() && matches!(self.shapes.get(node), Some(PortShape::Table(_)))
    }

    pub(super) fn connection(&self, edge: usize) -> Option<ColumnConnection> {
        self.connections.get(edge).copied().flatten()
    }

    pub(super) fn distance(
        &self,
        connection: ColumnConnection,
        node: usize,
        resolved_ids: Option<[i64; 2]>,
        [mut from, mut to]: [Bounds; 2],
        cell_size: f64,
    ) -> Option<f64> {
        if self.local_ids.is_empty() {
            return None;
        }
        let mut ids = resolved_ids.unwrap_or_else(|| {
            let [from, to] = connection.endpoints.map(|local| self.local_ids[local]);
            if node == connection.endpoints[0] {
                [from, to]
            } else {
                [to, from]
            }
        });
        if node != connection.endpoints[0] {
            std::mem::swap(&mut from, &mut to);
            ids.swap(0, 1);
        }
        let [first, second] = ids.map(|id| self.source_geometry.get(&id).copied());
        let [first, second] = [first?, second?];
        let [bounds_a, bounds_b] = [from, to];
        let areas = [bounds_a, bounds_b].map(|box_| Box {
            x: box_.left,
            y: box_.top,
            width: box_.width(),
            height: box_.height(),
        });
        let orientation = from
            .direction_relative_to(to)
            .and_then(|orientation| i8::try_from(orientation).ok())
            .filter(|orientation| matches!(orientation, -3..=-1 | 1..=3));
        let ports = orientation.map_or([None; 2], |orientation| {
            let sides = if orientation < 0 {
                [PortSide::Right, PortSide::Left]
            } else {
                [PortSide::Left, PortSide::Right]
            };
            let shapes = [first.0, second.0];
            [0, 1].map(|i| {
                let area = areas[i];
                let body = NodeGeometry {
                    id: String::new(),
                    x: area.x,
                    y: area.y,
                    width: area.width,
                    height: area.height,
                };
                column_port(shapes[i], &body, sides[i], connection.columns[i]?)
            })
        });
        Some(source_table_port_distance(
            orientation,
            ports,
            areas,
            cell_size,
            || {
                let decorated = [first.1, second.1];
                bounding_box_values(&[0, 1], |index| {
                    let mut body = decorated[index];
                    let area = areas[index];
                    body.top_left = Some(Point {
                        x: area.x,
                        y: area.y,
                    });
                    body.width = area.width;
                    body.height = area.height;
                    Some(body)
                })
                .expect("column endpoints have positions")
            },
        ))
    }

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
