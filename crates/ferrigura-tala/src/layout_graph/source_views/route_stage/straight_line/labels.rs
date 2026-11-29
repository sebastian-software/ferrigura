// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use std::borrow::Cow;

use super::{Box, Error, GraphArena, LineSelector, Point, SourceRouteWork, ViewId};
use crate::layout_graph::{
    geometry::{boxes_overlap, source_box_overlaps_line},
    source_views::combine::labels::endpoint_label_top_left,
};

const LABEL_PADDING: f64 = 5.0;

pub(super) struct LineLabel {
    edge: usize,
    end: usize,
    area: Box,
    text: String,
}

impl GraphArena {
    pub(super) fn line_has_endpoint_labels(&self, edge: usize) -> bool {
        self.edge_endpoint_labels
            .get(&edge)
            .is_some_and(|metadata| {
                metadata.size.iter().any(Option::is_some) || metadata.text_bytes != [0, 0]
            })
            || self
                .edge_route_metadata
                .get(&edge)
                .is_some_and(|metadata| metadata.endpoint_text.iter().any(Option::is_some))
    }

    pub(in crate::layout_graph::source_views::route_stage) fn line_label_nodes(
        &self,
        view: ViewId,
        owners: [usize; 2],
        work: &mut impl SourceRouteWork,
    ) -> Result<Vec<usize>, Error> {
        let mut nodes = Vec::new();
        for &node in &self.view(view).nodes {
            work.step()?;
            if !owners.contains(&node)
                && owners
                    .into_iter()
                    .any(|end| self.is_descendant_of(end, node))
            {
                continue;
            }
            nodes.push(node);
        }
        Ok(nodes)
    }

    pub(super) fn line_peer_labels(
        &self,
        edge: usize,
        peers: &[usize],
        label_paths: Option<&[&[Point]]>,
        work: &mut impl SourceRouteWork,
    ) -> Result<Vec<LineLabel>, Error> {
        let mut labels = Vec::new();
        for (index, &other) in peers.iter().enumerate() {
            work.step()?;
            if other == edge {
                continue;
            }
            let path = label_paths.map_or_else(
                || Ok(self.port_path(other)),
                |paths| paths.get(index).copied().ok_or(Error::InvalidGraph),
            )?;
            if path.is_empty() {
                continue;
            }
            work.add(path.len() as u64)?;
            for end in 0..2 {
                if let Some(label) = self.line_position_label(other, end, path)? {
                    labels.push(label);
                }
            }
        }
        Ok(labels)
    }

    pub(super) fn line_position_label(
        &self,
        edge: usize,
        end: usize,
        path: &[Point],
    ) -> Result<Option<LineLabel>, Error> {
        let decoration = self.edge_endpoint_labels.get(&edge);
        let text = self
            .edge_route_metadata
            .get(&edge)
            .and_then(|metadata| metadata.endpoint_text[end].as_deref());
        let size = decoration.and_then(|labels| labels.size[end]);
        if size.is_none() && text.is_none() {
            return Ok(None);
        }
        let size = size.unwrap_or_default();
        let mut heads = self.source_line_arrowheads(edge);
        let mut authored_end = end;
        let path = if self.ordered_graph.edges[edge].reversed_for_layout {
            heads.swap(0, 1);
            authored_end = 1 - end;
            Cow::Owned(path.iter().rev().copied().collect())
        } else {
            Cow::Borrowed(path)
        };
        let stroke = self.source_edge_stroke_width(edge).unwrap_or(2) as f64;
        let top = endpoint_label_top_left(&path, authored_end, heads, stroke, size)?;
        Ok(Some(LineLabel {
            edge,
            end,
            area: Box {
                x: top.x,
                y: top.y,
                width: size[0],
                height: size[1],
            },
            text: text.unwrap_or_default().into(),
        }))
    }
}

impl LineSelector<'_> {
    pub(super) fn positioned_label_cost(
        &mut self,
        label: &LineLabel,
        other_edges: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<f64, Error> {
        for other in &self.positioned_labels {
            work.step()?;
            if label.edge == other.edge && label.end == other.end {
                continue;
            }
            if boxes_overlap(label.area, other.area, 0.0) && label.text != other.text {
                return Ok(f64::INFINITY);
            }
        }

        let mut neighbors = 0_usize;
        for &node in &self.label_nodes {
            work.step()?;
            let body = self.arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
            if boxes_overlap(label.area, body, LABEL_PADDING) {
                neighbors += 1;
            }
        }
        let owner = self.arena.node_state[self.owners[0]]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let mut cost = 4.0 * self.arena.source_turn_cost(owner) * neighbors as f64;
        let mut route_overlaps = 0_usize;
        for &other in other_edges {
            work.step()?;
            if other == label.edge {
                continue;
            }
            for segment in self.arena.port_path(other).windows(2) {
                work.step()?;
                if source_box_overlaps_line(label.area, segment[0], segment[1], 0.0) {
                    route_overlaps += 1;
                    break;
                }
            }
        }
        cost = super::super::cost::source_add_product(
            cost,
            self.arena.source_turn_cost(owner),
            route_overlaps as f64,
        );
        Ok(cost)
    }
}
