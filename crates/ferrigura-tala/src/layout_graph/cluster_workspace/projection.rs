// SPDX-License-Identifier: MPL-2.0
// Projects the active D2 grouping graph before internal placement and routing.

use super::*;
use crate::layout_graph::{LayoutNode, Shape};

impl ClusterWorkspace {
    /// Tree roots remain authored while the active graph uses compact slots.
    pub(in crate::layout_graph) fn projected_tree_sentinels(
        &self,
        forest: &TreePreprocess,
    ) -> Vec<bool> {
        self.nodes
            .iter()
            .map(|node| matches!(node, Endpoint::Node(index) if !forest.tree_roots[*index].is_empty()))
            .collect()
    }

    /// Exposes the active, rebound graph in solver order. Detached members stay
    /// in the workspace so cleanup can restore their authored slots.
    pub(crate) fn project_layout(&self, authored: &LayoutGraph) -> Result<LayoutGraph, Error> {
        let node_slots: HashMap<_, _> = self.nodes.iter().copied().zip(0..).collect();
        let edge_slots: HashMap<_, _> = self.edges.iter().copied().zip(0..).collect();
        let node_slot = |node| node_slots.get(&node).copied().ok_or(Error::InvalidGraph);
        let edge_slot = |edge| edge_slots.get(&edge).copied().ok_or(Error::InvalidGraph);
        let children = |scope: usize| {
            self.containers[scope]
                .iter()
                .map(|&node| node_slot(node))
                .collect::<Result<Vec<_>, _>>()
        };
        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .map(|(input_index, &endpoint)| {
                let placed = self.node(endpoint);
                let parent = placed
                    .parent
                    .map(|parent| node_slot(Endpoint::Node(parent)))
                    .transpose()?;
                let incident_edges = placed
                    .incident
                    .iter()
                    .map(|&edge| edge_slot(edge))
                    .collect::<Result<_, _>>()?;
                let (absolute_id, direction, shape, label, children, original) = match endpoint {
                    Endpoint::Node(index) => {
                        let node = &authored.nodes[index];
                        (
                            node.absolute_id.clone(),
                            node.direction,
                            node.shape,
                            node.label.clone(),
                            children(index + 1)?,
                            Some(node),
                        )
                    }
                    Endpoint::Vessel(_) => (
                        placed.id.to_string(),
                        None,
                        Shape::Square,
                        None,
                        Vec::new(),
                        None,
                    ),
                };
                Ok(LayoutNode {
                    id: placed.id,
                    input_index,
                    absolute_id,
                    parent,
                    children,
                    incident_edges,
                    direction,
                    shape,
                    width: placed.width,
                    height: placed.height,
                    label,
                    desired_width: original.and_then(|node| node.desired_width),
                    desired_height: original.and_then(|node| node.desired_height),
                    fixed_top_left: original.and_then(|node| node.fixed_top_left),
                    packing_decoration: original
                        .map_or_else(Default::default, |node| node.packing_decoration),
                })
            })
            .collect::<Result<_, Error>>()?;
        let edges = self
            .edges
            .iter()
            .map(|&edge| {
                let mut rebound = authored.edges[edge].clone();
                let (from, to) = self.endpoints[edge];
                rebound.from = node_slot(from)?;
                rebound.to = node_slot(to)?;
                Ok(rebound)
            })
            .collect::<Result<_, Error>>()?;
        Ok(LayoutGraph {
            direction: authored.direction,
            roots: children(0)?,
            nodes,
            edges,
        })
    }
}
