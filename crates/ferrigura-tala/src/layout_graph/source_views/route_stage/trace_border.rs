// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{trace,standalone_route_guard}.go.

use super::{GraphArena, SourceRouteGuard, ViewId};
use crate::limits::Cancellation;
use crate::ovg_seed::flat_search::{Rectangle, segment_intersection, trace_d2_shape_border};
use crate::{Error, Point};
use crate::{
    node_shape::{D2ShapeKind, source_table_row_ports},
    ovg_seed::MIN_PORT_CLEARANCE,
};

pub(super) const STAGE: &str = "TraceEdgesToShapeBorder";
#[cfg(test)]
mod tests;

impl GraphArena {
    pub(crate) fn trace_source_edges_to_shape_border(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, guard| {
            arena.trace_live_edge_borders(view, guard)
        })
    }

    pub(super) fn trace_live_edge_borders(
        &mut self,
        view: ViewId,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for index in 0..self.view(view).edges.len() {
            let edge = self.view(view).edges[index];
            self.trace_source_edge_border(edge, guard)?;
        }
        Ok(())
    }

    pub(super) fn trace_source_edge_border(
        &mut self,
        edge: usize,
        guard: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        self.trace_source_edge_border_with(edge, guard, &mut trace_d2_shape_border)
    }

    pub(super) fn trace_source_edge_border_with(
        &mut self,
        edge: usize,
        guard: &mut SourceRouteGuard<'_>,
        perimeter: &mut impl FnMut(D2ShapeKind, Rectangle, Point, Point) -> Point,
    ) -> Result<(), Error> {
        guard.step()?;
        if self
            .edge_routes
            .get(&edge)
            .is_none_or(|path| path.len() < 2)
        {
            return Ok(());
        }
        let record = &self.ordered_graph.edges[edge];
        let owners = [record.from, record.to];
        let ends = [
            self.trace_endpoint(owners[0])?,
            self.trace_endpoint(owners[1])?,
        ];
        let points = self.edge_routes.get_mut(&edge).expect("route is present");
        trace_path(points, ends, owners[0] == owners[1], perimeter);
        if points.len() == 2
            && points[0] == points[1]
            && self.can_route_touching_pins(owners, &ends, record.is_curve)
            && let Some(mut replacement) = touching_pins(ends)
        {
            trace_path(&mut replacement, ends, false, perimeter);
            self.edge_routes.insert(edge, replacement);
        }
        guard.step()
    }

    fn trace_endpoint(&self, slot: usize) -> Result<Endpoint, Error> {
        let body = &self.ordered_graph.nodes[slot];
        let state = &self.node_state[slot];
        let position = state.top_left.ok_or(Error::InvalidGraph)?;
        let kind = self.source_shape_kind(slot);
        let [dx, dy] = kind.source_modifier_extent(
            body.packing_decoration.is_3d,
            body.packing_decoration.is_multiple,
        );
        Ok(Endpoint {
            kind,
            area: Rectangle {
                x: position.x,
                y: position.y,
                width: body.width,
                height: body.height,
            },
            columns: state.table_columns,
            dx,
            dy,
        })
    }

    fn can_route_touching_pins(
        &self,
        [from, to]: [usize; 2],
        ends: &[Endpoint; 2],
        curve: bool,
    ) -> bool {
        from != to
            && !curve
            && self.node_state[from].graph.is_some_and(|owner| {
                let graph = self.view(owner);
                graph.nodes.len() == 2 && graph.edges.len() == 1
            })
            && ends.iter().any(|end| end.dx != 0.0 || end.dy != 0.0)
            && [from, to].into_iter().zip(ends).all(|(node, end)| {
                let record = &self.ordered_graph.nodes[node];
                record.fixed_top_left.is_some()
                    && record.parent.is_none()
                    && self.icon_position(node).is_none()
                    && !(record.packing_decoration.label_position_fixed
                        && self.label_position(node).is_some_and(|position| {
                            (1..=12).contains(&position) || (22..=33).contains(&position)
                        }))
                    && !self.node_state[node].source_shape_is_unset
                    && matches!(end.kind, D2ShapeKind::Square | D2ShapeKind::Hexagon)
            })
    }
}

#[derive(Clone, Copy)]
struct Endpoint {
    kind: D2ShapeKind,
    area: Rectangle,
    columns: usize,
    dx: f64,
    dy: f64,
}

impl Endpoint {
    fn shift_modifier(&mut self, port: &mut Point, adjacent: Point) {
        let [dx, dy] = [self.dx, self.dy];
        let area = self.area;
        if (dx == 0.0 && dy == 0.0) || !(port.x > area.x + dx && port.y < area.y + area.height - dy)
        {
            return;
        }
        let ([top, _, _, right], _) = self.kind.source_snap_ports(area.width, area.height, 0);
        let matches_port = |[x, y]: [f64; 2]| {
            port.x == area.x + (area.width * x).round()
                && port.y == area.y + (area.height * y).round()
        };
        let is_top = top.values().any(matches_port);
        // Top takes precedence on coincident ports. Left and bottom cannot
        // change a modifier's top-left, so they need no coordinate scan.
        let is_right = !is_top
            && if self.kind == D2ShapeKind::Table && self.columns != 0 {
                port.x == area.x + area.width.round()
                    && source_table_row_ports(1.0, self.columns).any(matches_port)
            } else {
                right.values().any(matches_port)
            };
        let (first, last) = if is_right || port.x == area.x + area.width {
            self.area.x += dx;
            let right = self.area.x + area.width;
            (
                Point {
                    x: right,
                    y: area.y,
                },
                Point {
                    x: right,
                    y: area.y + area.height,
                },
            )
        } else if is_top || port.y == area.y {
            self.area.y -= dy;
            (
                Point {
                    x: area.x,
                    y: self.area.y,
                },
                Point {
                    x: area.x + area.width,
                    y: self.area.y,
                },
            )
        } else {
            return;
        };
        if let Some(intersection) = segment_intersection(*port, adjacent, first, last) {
            *port = intersection;
        }
    }
}

fn trace_path(
    points: &mut [Point],
    mut ends: [Endpoint; 2],
    loop_edge: bool,
    perimeter: &mut impl FnMut(D2ShapeKind, Rectangle, Point, Point) -> Point,
) {
    let last = points.len() - 1;
    let next = points[1];
    ends[0].shift_modifier(&mut points[0], next);
    if loop_edge {
        ends[1].area = ends[0].area;
    }
    let previous = points[last - 1];
    ends[1].shift_modifier(&mut points[last], previous);
    if loop_edge {
        ends[0].area = ends[1].area;
    }
    points[0] = perimeter(ends[0].kind, ends[0].area, points[0], points[1]);
    points[last] = perimeter(ends[1].kind, ends[1].area, points[last], points[last - 1]);
}

fn touching_pins(ends: [Endpoint; 2]) -> Option<Vec<Point>> {
    let [from, to] = ends.map(|end| end.area);
    let [mut start, mut end] = [from, to].map(|area| Point {
        x: (area.x + area.width / 2.0).round(),
        y: (area.y + area.height / 2.0).round(),
    });
    let [mut first, mut last] = [start, end];
    if from.y + from.height <= to.y || to.y + to.height <= from.y {
        [start.x, end.x] = [from.x, to.x];
        first.x = start.x.min(end.x) - MIN_PORT_CLEARANCE;
        last.x = first.x;
    } else if from.x + from.width <= to.x || to.x + to.width <= from.x {
        [start.y, end.y] = [from.y + from.height, to.y + to.height];
        first.y = start.y.max(end.y) + MIN_PORT_CLEARANCE;
        last.y = first.y;
    } else {
        return None;
    }
    Some(vec![start, first, last, end])
}
