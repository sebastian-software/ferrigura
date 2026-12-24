// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go (routeAdditionalEdgesWithResourceLimits).

use super::super::{routing_history::RoutedPath, tree_lane::TreeVisibility};
use super::{SourceOvgBuild, SourceRouteGuard, ports::SourceOvg, source_mul_add};
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::{Error, Point};

impl GraphArena {
    /// Registers unselected paths in a newly built OVG, preserving each
    /// existing route and using the source's graph-edge and point order.
    pub(in crate::layout_graph::source_views::route_stage) fn add_source_authoritative_routes(
        &self,
        view: ViewId,
        selected: &FastHashSet<usize>,
        ovg: &mut SourceOvg,
        routes: &mut Vec<RoutedPath>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for &edge in &self.view(view).edges {
            work.step(stage)?;
            if selected.contains(&edge) {
                continue;
            }
            let points = self.port_path(edge);
            let [Some(&source_port), Some(&target_port)] = [points.first(), points.last()] else {
                return Err(Error::InvalidGraph);
            };
            let record = &self.ordered_graph.edges[edge];
            let center = |node| {
                let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
                Ok(Point {
                    x: source_mul_add(body.width, 0.5, body.x),
                    y: source_mul_add(body.height, 0.5, body.y),
                })
            };
            let mut previous = None;
            let mut vertices = Vec::new();
            let points = std::iter::once(center(record.from)?)
                .chain(points.iter().copied())
                .chain(std::iter::once(center(record.to)?));
            for point in points {
                work.step(stage)?;
                if previous == Some(point) {
                    continue;
                }
                previous = Some(point);
                let vertex = if let Some(vertex) = ovg.vertex_at(point) {
                    vertex
                } else {
                    let index = ovg.active.len();
                    let vertex = ovg.add_point(point, work, stage)?;
                    ovg.states[vertex].index = index;
                    vertex
                };
                if let Some(&previous_vertex) = vertices.last() {
                    ovg.connect_metered(previous_vertex, vertex, work, stage)?;
                }
                vertices.push(vertex);
            }
            if vertices.len() > 1 {
                let mut route = RoutedPath::from_ovg(ovg, edge, vertices)?;
                route.ports = [source_port, target_port];
                routes.push(route);
            }
        }
        work.flush(stage)
    }
}

#[cfg(test)]
mod tests;
