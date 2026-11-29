// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{shortcut_routes,labeled_lanes}.go.

use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::{ovg_seed::D2ShapeKind, quality::Box};

impl GraphArena {
    pub(in crate::layout_graph::source_views::route_stage) fn source_route_label_paint_padding(
        &self,
        edge: usize,
    ) -> [f64; 2] {
        if self
            .edge_route_metadata
            .get(&edge)
            .is_some_and(|metadata| metadata.label_has_fill)
        {
            [4.0, 3.0]
        } else {
            [2.0, 0.0]
        }
    }

    pub(super) fn shortcut_label_boxes(
        &self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Box>, Error> {
        self.shortcut_label_boxes_with_paint(view, false, work)
    }

    pub(in crate::layout_graph::source_views::route_stage) fn shortcut_label_boxes_with_paint(
        &self,
        view: ViewId,
        include_paint: bool,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Box>, Error> {
        let graph = self.view(view);
        let mut boxes = Vec::new();
        for &node in &graph.nodes {
            work.add((1 + 4 * graph.nodes.len()) as u64)?;
            if self.node_state[node].invisible {
                continue;
            }
            let host = self.source_label_host(node)?;
            if let Some(label) = &self.ordered_graph.nodes[node].label
                && let Some(position) = self.label_position(node).filter(|&value| value != 0)
            {
                boxes.push(host.caption_box(position, [label.width, label.height]));
            }
            if let Some(position) = self.icon_position(node)
                && self.source_shape_kind(node) != D2ShapeKind::Image
            {
                boxes.push(host.icon_box(position));
            }
        }
        for &edge in &graph.edges {
            let route = self.shortcut_points(edge);
            work.add((1 + 3 * route.len()) as u64)?;
            if self.shortcut_edge_invisible(edge) || route.len() < 2 {
                continue;
            }
            if let Some(label) = &self.ordered_graph.edges[edge].label
                && self
                    .edge_labels
                    .get(&edge)
                    .is_some_and(|state| state.anchor.is_some())
            {
                let point = self
                    .source_route_label_top_left(edge)?
                    .ok_or(Error::InvalidGraph)?;
                let [x, y] = if include_paint {
                    self.source_route_label_paint_padding(edge)
                } else {
                    [0.0, 0.0]
                };
                boxes.push(Box {
                    x: point.x - x,
                    y: point.y - y,
                    width: label.width + 2.0 * x,
                    height: label.height + 2.0 * y,
                });
            }
            for endpoint in 0..2 {
                if let Some(area) = self.source_terminal_caption_box(edge, endpoint)? {
                    boxes.push(area);
                }
            }
        }
        Ok(boxes)
    }
}
