// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,edge}.go and internal/packing/combine.go.

use super::{GraphArena, ViewId};
use crate::layout_graph::geometry::{go_max, go_min};
use crate::placement::{
    bounding_box_values, fixed_bounding_box_values, unrounded_fixed_bounding_box_values,
};
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedLabel};
use crate::{Error, Point};

impl GraphArena {
    pub(crate) fn source_graph_bounds(
        &self,
        view: ViewId,
        rounded: bool,
    ) -> Result<[Point; 2], Error> {
        let graph = self.view(view);
        let measure = if rounded {
            fixed_bounding_box_values
        } else {
            unrounded_fixed_bounding_box_values
        };
        let (mut min, mut max) = measure(&graph.nodes, |node| self.bounds_node(node))
            .map_err(|error| error.into_layout_error())?;
        for &edge in &graph.edges {
            if let Some([start, end]) = self.source_route_bounds(edge) {
                union(&mut min, &mut max, start, end);
            }
        }
        Ok(if rounded {
            [rounded_point(min), rounded_point(max)]
        } else {
            [min, max]
        })
    }

    pub(super) fn source_graph_area(&self, view: ViewId) -> Result<f64, Error> {
        if self.view(view).nodes.is_empty() {
            return Ok(0.0);
        }
        let [min, max] = self.source_graph_bounds(view, false)?;
        Ok((min.x - max.x).abs() * (min.y - max.y).abs())
    }

    pub(super) fn combine_graph_bounds(
        &self,
        view: ViewId,
        compact_corners: bool,
    ) -> Result<[Point; 2], Error> {
        let [mut min, mut max] = self.source_graph_bounds(view, true)?;
        if compact_corners && let [node] = self.view(view).nodes.as_slice() {
            let body = &self.ordered_graph.nodes[*node];
            if body.fixed_top_left.is_none()
                && body.packing_decoration.label_position_fixed
                && let Some(position) = self
                    .label_position(*node)
                    .filter(|&code| (1..=12).contains(&code))
                && self.caption_tile(*node)
            {
                let (start, end) = bounding_box_values(&[*node], |node| {
                    let mut bounds = self.bounds_node(node)?;
                    bounds.decoration.label_position = None;
                    Some(bounds)
                })
                .map_err(|error| error.into_layout_error())?;
                if position <= 3 || position >= 10 {
                    min.x = start.x.round();
                    max.x = end.x.round();
                } else {
                    min.y = start.y.round();
                    max.y = end.y.round();
                }
            }
        }
        Ok([min, max])
    }

    fn caption_tile(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        let body = &self.ordered_graph.nodes[node];
        !state.is_container
            && body.incident_edges.is_empty()
            && state.hierarchy.is_none()
            && state.cluster.is_none()
            && state.sequence.is_none()
            && !state.invisible
            && !body.packing_decoration.is_3d
            && !body.packing_decoration.is_multiple
            && self.source_shape_kind(node).is_rectangular()
    }

    fn source_route_bounds(&self, edge: usize) -> Option<[Point; 2]> {
        let route = self.edge_routes.get(&edge)?.as_slice();
        let mut min = Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        let mut max = Point {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        };
        for &point in route {
            union(&mut min, &mut max, point, point);
        }
        if !route.is_empty()
            && let Some((label, state)) = self.ordered_graph.edges[edge]
                .label
                .as_ref()
                .zip(self.edge_labels.get(&edge))
            && let Some(anchor) = state.anchor
            && let Some(top_left) = (RoutedLabel {
                anchor,
                percentage: state.percentage,
                width: label.width,
                height: label.height,
            })
            .top_left(route, LAYOUT_STROKE_WIDTH)
        {
            union(
                &mut min,
                &mut max,
                top_left,
                Point {
                    x: top_left.x + label.width,
                    y: top_left.y + label.height,
                },
            );
        }
        (!min.x.is_infinite()).then(|| [rounded_point(min), rounded_point(max)])
    }
}

fn rounded_point(point: Point) -> Point {
    Point {
        x: point.x.round(),
        y: point.y.round(),
    }
}

fn union(min: &mut Point, max: &mut Point, start: Point, end: Point) {
    min.x = go_min(min.x, start.x);
    min.y = go_min(min.y, start.y);
    max.x = go_max(max.x, end.x);
    max.y = go_max(max.y, end.y);
}
