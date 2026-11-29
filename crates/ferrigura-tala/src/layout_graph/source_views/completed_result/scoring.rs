// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/quality/{scoring,labels,evaluation_guard}.go.

use std::collections::HashMap;

use super::{GraphArena, ViewId};
use crate::Error;
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;
use crate::quality::LayoutScore;
use crate::{
    geometry::Box,
    quality::{PositionedEdge, PositionedGraph, PositionedNode, evaluate_source_layout},
};

impl GraphArena {
    pub(super) fn score_source_result(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        limit: u64,
        observe: impl FnOnce(u64),
    ) -> Result<LayoutScore, Error> {
        self.validate_source_positioned_selection(view, &[], "Evaluate", cancellation)?;
        evaluate_source_layout(
            cancellation,
            limit,
            || self.source_quality_layout(view),
            || self.source_graph_area(view),
            observe,
        )
    }

    pub(crate) fn source_quality_layout(
        &self,
        view: ViewId,
    ) -> Result<(PositionedGraph, Vec<Vec<usize>>), Error> {
        let graph = self.view(view);
        let node_indices: HashMap<_, _> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, &slot)| (slot, index))
            .collect();
        let mut indices = ScoreIndices {
            arena: self,
            active: node_indices,
            detached: HashMap::new(),
            detached_ancestry: Vec::new(),
        };

        let nodes = graph
            .nodes
            .iter()
            .map(|&slot| indices.node(slot))
            .collect::<Result<Vec<_>, _>>()?;
        let edges = graph
            .edges
            .iter()
            .map(|&slot| indices.edge(slot))
            .collect::<Result<Vec<_>, _>>()?;
        let direct_children = graph
            .nodes
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
            .map(|parent| {
                self.containers(view)
                    .get(&parent)
                    .into_iter()
                    .flatten()
                    .map(|slot| indices.active.get(slot).copied().ok_or(Error::InvalidGraph))
                    .collect()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let positioned = PositionedGraph {
            nodes,
            edges,
            detached_ancestry: indices.detached_ancestry,
        };
        Ok((positioned, direct_children))
    }
}

struct ScoreIndices<'a> {
    arena: &'a GraphArena,
    active: HashMap<usize, usize>,
    detached: HashMap<usize, usize>,
    detached_ancestry: Vec<Option<usize>>,
}

impl ScoreIndices<'_> {
    fn node(&mut self, slot: usize) -> Result<PositionedNode, Error> {
        let body = &self.arena.ordered_graph.nodes[slot];
        let state = &self.arena.node_state[slot];
        let host = self.arena.source_label_host(slot)?;
        let label_position = self.arena.label_position(slot);
        let label = body
            .label
            .as_ref()
            .zip(label_position)
            .map(|(label, position)| host.caption_box(position, [label.width, label.height]));
        let kind = self.arena.source_shape_kind(slot);
        let icon = self
            .arena
            .icon_position(slot)
            .filter(|_| kind != D2ShapeKind::Image)
            .map(|position| host.icon_box(position));
        let vessel = state
            .cluster
            .and_then(|group| self.arena.cluster_records[group.0].vessel)
            .filter(|&vessel| self.arena.node_state[vessel].graph.is_some())
            .or_else(|| {
                state
                    .sequence
                    .and_then(|group| self.arena.sequence_records[group.0].vessel)
                    .filter(|&vessel| self.arena.node_state[vessel].graph.is_some())
            });
        let effective_container = vessel.map_or(body.parent, |vessel| {
            self.arena.ordered_graph.nodes[vessel].parent
        });
        Ok(PositionedNode {
            body: host.outer,
            container: self.active_parent(body.parent)?,
            effective_container: self.active_parent(effective_container)?,
            ancestry_parent: self.ancestry(self.arena.ancestry_parent(slot)),
            is_container: state.is_container,
            clustered: state.cluster.is_some(),
            label,
            outside_label: label_position.is_some_and(super::super::decorations::outside_position),
            icon,
            // The live arena computes area and fixed-origin rules directly.
            outside_icon_reserve: None,
            fixed_top_left: None,
            modifier_extension: None,
            loop_offsets: [0.0; 4],
        })
    }

    fn edge(&self, slot: usize) -> Result<PositionedEdge, Error> {
        let edge = &self.arena.ordered_graph.edges[slot];
        let label = if let Some(label) = &edge.label {
            let top_left = self
                .arena
                .source_route_label_top_left(slot)?
                .ok_or(Error::InvalidGraph)?;
            Some(Box {
                x: top_left.x,
                y: top_left.y,
                width: label.width,
                height: label.height,
            })
        } else {
            None
        };
        Ok(PositionedEdge {
            source: self.active[&edge.from],
            target: self.active[&edge.to],
            points: self.arena.edge_routes[&slot].to_vec(),
            label,
            label_is_positioned: self
                .arena
                .edge_labels
                .get(&slot)
                .is_some_and(|state| state.anchor.is_some()),
            source_arrowhead_label: self.arena.source_terminal_caption_box(slot, 0)?,
            target_arrowhead_label: self.arena.source_terminal_caption_box(slot, 1)?,
        })
    }

    fn active_parent(&self, parent: Option<usize>) -> Result<Option<usize>, Error> {
        parent
            .map(|node| self.active.get(&node).copied().ok_or(Error::InvalidGraph))
            .transpose()
    }

    fn ancestry(&mut self, parent: Option<usize>) -> Option<usize> {
        let slot = parent?;
        if let Some(&index) = self.active.get(&slot).or_else(|| self.detached.get(&slot)) {
            return Some(index);
        }
        let index = self.active.len() + self.detached_ancestry.len();
        self.detached.insert(slot, index);
        self.detached_ancestry.push(None);
        let ancestor = self.ancestry(self.arena.ancestry_parent(slot));
        self.detached_ancestry[index - self.active.len()] = ancestor;
        Some(index)
    }
}
