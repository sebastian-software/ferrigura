// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;

use super::{
    geometry_order_ranks, preferred_direction,
    sized_cost::{EdgeCost, LocalScoringEdge},
};
use crate::layout_graph::source_views::table_ports::LocalTablePorts;
use crate::{Error, Graph, NodeGeometry};

impl EdgeCost {
    pub(super) fn new(
        graph: &Graph,
        nodes: &[NodeGeometry],
        cell_size: f64,
        obstacle_order: &[usize],
    ) -> Result<Self, Error> {
        geometry_order_ranks(nodes.len(), obstacle_order)?;
        let indices: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let edges = graph.edges.iter().map(|edge| {
            let from = *indices
                .get(edge.source.as_str())
                .ok_or(Error::InvalidGraph)?;
            let to = *indices
                .get(edge.target.as_str())
                .ok_or(Error::InvalidGraph)?;
            let directed = edge.source_arrow != edge.target_arrow;
            Ok(LocalScoringEdge {
                endpoints: [from, to],
                directed,
                reversed: directed && edge.source_arrow,
                labeled: !edge.label.is_empty(),
            })
        });
        let table_ports = LocalTablePorts::for_authored(graph, nodes.len(), &indices);
        Self::from_prepared_graph(
            edges,
            nodes,
            cell_size,
            obstacle_order,
            preferred_direction(graph)?,
            table_ports,
        )
    }
}
