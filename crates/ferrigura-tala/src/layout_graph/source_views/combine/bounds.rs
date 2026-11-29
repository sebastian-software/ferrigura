// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,edge}.go and internal/packing/combine.go.

use super::{GraphArena, ViewId};
use crate::geometry::Box;
use crate::label_geometry::route::{endpoint_label_top_left, route_label_top_left};
use crate::layout_graph::bounds::{
    bounding_box_values, fixed_bounding_box_values, unrounded_fixed_bounding_box_values,
};
use crate::layout_graph::geometry::{go_max, go_min};
use crate::route_output::LAYOUT_STROKE_WIDTH;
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
            let [start, end] = self.source_route_bounds(edge)?;
            if !start.x.is_infinite() {
                union(&mut min, &mut max, start, end);
            }
        }
        Ok(if rounded {
            [rounded_point(min), rounded_point(max)]
        } else {
            [min, max]
        })
    }

    pub(in crate::layout_graph::source_views) fn source_graph_area(
        &self,
        view: ViewId,
    ) -> Result<f64, Error> {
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

    pub(crate) fn source_route_bounds(&self, edge: usize) -> Result<[Point; 2], Error> {
        let route = self
            .edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice());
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
        if route.is_empty() {
            return Ok([min, max]);
        }
        let record = &self.ordered_graph.edges[edge];
        if let Some((label, state)) = record.label.as_ref().zip(self.edge_labels.get(&edge))
            && let Some(anchor) = state.anchor
        {
            let size = [label.width, label.height];
            let top_left =
                route_label_top_left(route, anchor, state.percentage, LAYOUT_STROKE_WIDTH, size)?;
            add_label(&mut min, &mut max, top_left, size);
        }
        if let Some(decorations) = self.edge_endpoint_labels.get(&edge)
            && decorations.size.iter().any(Option::is_some)
        {
            let (route, arrowheads) = self.authored_edge_route(edge, route);
            let stroke = self.source_edge_stroke_width(edge).unwrap_or(2) as f64;
            for (endpoint, size) in decorations.size.into_iter().enumerate() {
                if let Some(size) = size {
                    let endpoint = if record.reversed_for_layout {
                        1 - endpoint
                    } else {
                        endpoint
                    };
                    let top_left =
                        endpoint_label_top_left(&route, endpoint, arrowheads, stroke, size)?;
                    add_label(&mut min, &mut max, top_left, size);
                }
            }
        }
        Ok([rounded_point(min), rounded_point(max)])
    }

    pub(crate) fn source_terminal_caption_box(
        &self,
        edge: usize,
        endpoint: usize,
    ) -> Result<Option<Box>, Error> {
        let Some(decorations) = self.edge_endpoint_labels.get(&edge) else {
            return Ok(None);
        };
        if decorations.size[endpoint].is_none() {
            return Ok(None);
        }
        let points = self.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
        self.source_terminal_caption_box_on(edge, endpoint, points)
    }

    pub(in crate::layout_graph::source_views) fn source_terminal_caption_box_on(
        &self,
        edge: usize,
        endpoint: usize,
        points: &[Point],
    ) -> Result<Option<Box>, Error> {
        let Some(decorations) = self.edge_endpoint_labels.get(&edge) else {
            return Ok(None);
        };
        let Some([width, height]) = decorations.size[endpoint] else {
            return Ok(None);
        };
        let (route, arrowheads) = self.authored_edge_route(edge, points);
        let endpoint = if self.ordered_graph.edges[edge].reversed_for_layout {
            1 - endpoint
        } else {
            endpoint
        };
        let stroke = f64::from(decorations.stroke_width.unwrap_or(2));
        let top_left =
            endpoint_label_top_left(&route, endpoint, arrowheads, stroke, [width, height])?;
        Ok(Some(Box {
            x: top_left.x,
            y: top_left.y,
            width,
            height,
        }))
    }

    fn authored_edge_route<'a>(
        &'a self,
        edge: usize,
        route: &'a [Point],
    ) -> (std::borrow::Cow<'a, [Point]>, [&'a str; 2]) {
        use std::borrow::Cow;
        let record = &self.ordered_graph.edges[edge];
        let name = |present| if present { "triangle" } else { "none" };
        let mut heads = self.edge_arrowheads.get(&edge).map_or_else(
            || [name(record.source_arrow), name(record.target_arrow)],
            |heads| [heads[0].as_str(), heads[1].as_str()],
        );
        if record.reversed_for_layout {
            heads.swap(0, 1);
            (Cow::Owned(route.iter().rev().copied().collect()), heads)
        } else {
            (Cow::Borrowed(route), heads)
        }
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

fn add_label(min: &mut Point, max: &mut Point, top_left: Point, [width, height]: [f64; 2]) {
    union(
        min,
        max,
        top_left,
        Point {
            x: top_left.x + width,
            y: top_left.y + height,
        },
    );
}
