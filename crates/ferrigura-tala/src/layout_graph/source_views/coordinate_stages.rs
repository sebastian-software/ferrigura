// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline.go and internal/placement/stages.go.

use super::{GraphArena, ViewId};
use crate::layout_graph::geometry::go_min;
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedLabel};
use crate::{Error, Point};

pub(crate) mod proof;
mod route_label;
pub(crate) use route_label::source_label_route_length;

const PLACEMENT_PADDING: f64 = 1_000.0;

impl GraphArena {
    pub(crate) fn source_rescale(&mut self, view: ViewId) {
        self.compute_cell_size(view);
        for index in 0..self.view(view).nodes.len() {
            let slot = self.view(view).nodes[index];
            let top_left = self.node_state[slot]
                .top_left
                .as_mut()
                .expect("Rescale follows completed node placement");
            top_left.x += PLACEMENT_PADDING;
            top_left.y += PLACEMENT_PADDING;
        }
    }

    pub(crate) fn source_normalize(&mut self, view: ViewId) -> Result<(), Error> {
        let origin = self.source_normalization_origin(view)?;
        for index in 0..self.view(view).nodes.len() {
            let slot = self.view(view).nodes[index];
            let top_left = self.node_state[slot]
                .top_left
                .as_mut()
                .expect("Normalize follows completed node placement");
            top_left.x -= origin.x;
            top_left.y -= origin.y;
        }
        for index in 0..self.view(view).edges.len() {
            let slot = self.view(view).edges[index];
            if let Some(points) = self.edge_routes.get_mut(&slot) {
                for point in points {
                    point.x -= origin.x;
                    point.y -= origin.y;
                }
            }
        }
        Ok(())
    }

    fn source_normalization_origin(&self, view: ViewId) -> Result<Point, Error> {
        let graph = self.view(view);
        if graph
            .nodes
            .iter()
            .any(|&slot| self.ordered_graph.nodes[slot].fixed_top_left.is_some())
        {
            return Ok(Point {
                x: PLACEMENT_PADDING,
                y: PLACEMENT_PADDING,
            });
        }

        let mut origin = Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        for &slot in &graph.nodes {
            let point = self.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
            origin.x = go_min(origin.x, point.x);
            origin.y = go_min(origin.y, point.y);
        }
        for &slot in &graph.edges {
            if let Some(points) = self.edge_routes.get(&slot) {
                for point in points {
                    origin.x = go_min(origin.x, point.x.floor());
                    origin.y = go_min(origin.y, point.y.floor());
                }
            }
            if let Some(label) = self.source_route_label_top_left(slot)? {
                origin.x = go_min(origin.x, label.x.floor());
                origin.y = go_min(origin.y, label.y.floor());
            }
        }
        Ok(origin)
    }

    pub(crate) fn source_route_label_top_left(&self, edge: usize) -> Result<Option<Point>, Error> {
        let Some(measured) = &self.ordered_graph.edges[edge].label else {
            return Ok(None);
        };
        let position = self.edge_labels.get(&edge).ok_or(Error::InvalidGraph)?;
        let label = RoutedLabel {
            anchor: position.anchor.ok_or(Error::InvalidGraph)?,
            percentage: position.percentage,
            width: measured.width,
            height: measured.height,
        };
        let route = self.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
        label
            .source_top_left(route, LAYOUT_STROKE_WIDTH)
            .map(Some)
            .ok_or(Error::InvalidGraph)
    }
}

#[cfg(test)]
mod tests;
