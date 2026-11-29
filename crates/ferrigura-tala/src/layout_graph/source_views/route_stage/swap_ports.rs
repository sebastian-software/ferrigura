// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{swap_ports,fan_ports}.go.

use std::collections::HashMap;

use super::{GraphArena, SourceRouteGuard, ViewId, sorting::stable_sort};
use crate::layout_graph::{
    geometry::RouteEndpoint, geometry::segment_intersects_box, route_port::PortSide,
};
use crate::limits::Cancellation;
use crate::{Error, Point};

mod adjacent;
mod fan;

#[cfg(test)]
mod tests;

pub(super) const STAGE: &str = "SwapEdgePorts";
const PROXIMITY: f64 = 5.0;
const OBSTACLE_PADDING: f64 = 2.0 * PROXIMITY;

impl GraphArena {
    pub(crate) fn swap_source_edge_ports(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.run_source_route_stage(view, &[], STAGE, cancellation, |arena, work| {
            arena.swap_live_edge_ports(view, work)
        })
    }

    pub(crate) fn swap_source_edge_ports_at(
        &mut self,
        node: usize,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let view = self
            .node_state
            .get(node)
            .and_then(|state| state.graph)
            .ok_or(Error::InvalidGraph)?;
        let extra = self.ordered_graph.nodes[node].incident_edges.clone();
        self.run_source_route_stage(view, &extra, STAGE, cancellation, |arena, work| {
            arena.swap_ports_at(node, work)
        })
    }

    pub(super) fn swap_live_edge_ports(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        for index in 0..self.view(view).nodes.len() {
            work.step()?;
            let node = self.view(view).nodes[index];
            self.swap_ports_at(node, work)?;
        }
        Ok(())
    }

    pub(super) fn swap_ports_at(
        &mut self,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut groups = PortGroups::collect(self, node, work)?;
        let swapped_same_side = groups.same_side(self, node, work)?;
        let swapped_adjacent_sides = groups.adjacent_sides(self, node, work)?;
        Ok(swapped_same_side || swapped_adjacent_sides)
    }

    pub(super) fn proof_order_source_fan_ports(
        &mut self,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut ports = self.ordered_graph.nodes[node]
            .incident_edges
            .iter()
            .map(|&edge| self.port_end(edge, node))
            .collect::<Vec<_>>();
        self.order_source_fan_ports(node, PortSide::Right, &mut ports, work)
    }

    pub(super) fn port_path(&self, edge: usize) -> &[Point] {
        self.edge_routes
            .get(&edge)
            .map_or(&[][..], |points| points.as_slice())
    }

    fn port_end(&self, edge: usize, node: usize) -> RouteEndpoint {
        RouteEndpoint {
            edge,
            reverse: self.ordered_graph.edges[edge].from != node,
        }
    }

    fn port_points(&self, endpoint: RouteEndpoint) -> [Point; 3] {
        let points = self.port_path(endpoint.edge);
        [0, 1, 2].map(|index| endpoint.point(points, index))
    }

    pub(super) fn port_arrowhead(&self, endpoint: RouteEndpoint) -> &str {
        let direction = usize::from(endpoint.reverse);
        if let Some(heads) = self.edge_arrowheads.get(&endpoint.edge) {
            return &heads[direction];
        }
        let record = &self.ordered_graph.edges[endpoint.edge];
        if [record.source_arrow, record.target_arrow][direction] {
            "arrow"
        } else {
            ""
        }
    }

    pub(super) fn route_columns(&self, edge: usize) -> [Option<usize>; 2] {
        self.edge_columns.get(&edge).copied().unwrap_or_default()
    }

    fn set_port_pair(&mut self, endpoint: RouteEndpoint, [first, second]: [Point; 2]) {
        let route = self
            .edge_routes
            .get_mut(&endpoint.edge)
            .expect("active routed edge");
        let a = endpoint.index(route.len(), 0);
        let b = endpoint.index(route.len(), 1);
        route[a] = first;
        route[b] = second;
    }

    fn port_segments_clear(
        &self,
        view: ViewId,
        endpoints: &[usize],
        segments: [[Point; 2]; 2],
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        'body: for &slot in &self.view(view).nodes {
            work.step()?;
            for &endpoint in endpoints {
                work.step()?;
                if self.is_descendant_of(endpoint, slot) {
                    continue 'body;
                }
            }
            let body = self.node_box(slot)?.ok_or(Error::InvalidGraph)?;
            let bounds = Some([
                [
                    body.x - OBSTACLE_PADDING,
                    (body.x - OBSTACLE_PADDING) + (body.width + 2.0 * OBSTACLE_PADDING),
                ],
                [
                    body.y - OBSTACLE_PADDING,
                    (body.y - OBSTACLE_PADDING) + (body.height + 2.0 * OBSTACLE_PADDING),
                ],
            ]);
            if segments
                .into_iter()
                .any(|[a, b]| segment_intersects_box(Some(a), Some(b), bounds))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[derive(Default)]
struct PortGroups {
    sides: [Vec<RouteEndpoint>; 4],
    uses: HashMap<[u64; 2], usize>,
}

impl PortGroups {
    fn collect(
        arena: &GraphArena,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<Self, Error> {
        let mut groups = Self::default();
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            work.step()?;
            let body = &arena.ordered_graph.edges[edge];
            if body.from == body.to
                || arena.port_path(edge).len() < 3
                || arena
                    .route_columns(edge)
                    .into_iter()
                    .any(|column| column.is_some())
                || arena
                    .edge_endpoint_labels
                    .get(&edge)
                    .is_some_and(|labels| labels.has_large_caption())
            {
                continue;
            }
            let endpoint = arena.port_end(edge, node);
            let [port, bend, _] = arena.port_points(endpoint);
            groups.sides[PortSide::from_segment(port, bend).index()].push(endpoint);
            *groups.uses.entry(key(port)).or_default() += 1;
        }
        Ok(groups)
    }

    fn same_side(
        &mut self,
        arena: &mut GraphArena,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut changed = false;
        let owner = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        for side in PortSide::ALL {
            let ends = &mut self.sides[side.index()];
            if ends.is_empty() {
                continue;
            }
            work.step()?;
            stable_sort(
                ends,
                |first, second| {
                    let [first_port, _, first_end] =
                        arena.port_points(first).map(|point| side.parallel(point));
                    let [second_port, _, second_end] =
                        arena.port_points(second).map(|point| side.parallel(point));
                    if first_port == second_port {
                        first_end < second_end
                    } else {
                        first_port < second_port
                    }
                },
                work,
            )?;
            if arena.order_source_fan_ports(node, side, ends, work)? {
                changed = true;
                continue;
            }

            for index in 0..ends.len().saturating_sub(1) {
                work.step()?;
                let [first, second] = [ends[index], ends[index + 1]];
                let p = arena.port_points(first);
                let q = arena.port_points(second);
                if !side.intersects(p, q)
                    || !compatible(&self.uses, arena, first, second, p[0], q[0])
                {
                    continue;
                }
                let pair = |a: [Point; 3], b: [Point; 3]| {
                    [
                        side.with_parallel(a[0], side.parallel(b[0])),
                        side.with_parallel(a[1], side.parallel(b[1])),
                    ]
                };
                let [p_next, q_next] = [pair(p, q), pair(q, p)];
                arena.set_port_pair(first, p_next);
                arena.set_port_pair(second, q_next);
                #[cfg(test)]
                {
                    work.notify_route_write(first.edge);
                    work.notify_route_write(second.edge);
                }
                if arena.port_segments_clear(owner, &[node], [p_next, q_next], work)? {
                    ends.swap(index, index + 1);
                    changed = true;
                } else {
                    arena.set_port_pair(first, [p[0], p[1]]);
                    arena.set_port_pair(second, [q[0], q[1]]);
                }
            }
        }
        Ok(changed)
    }
}

fn compatible(
    used: &HashMap<[u64; 2], usize>,
    arena: &GraphArena,
    first: RouteEndpoint,
    second: RouteEndpoint,
    a: Point,
    b: Point,
) -> bool {
    used.get(&key(a)) == Some(&1) && used.get(&key(b)) == Some(&1)
        || arena.port_arrowhead(first) == arena.port_arrowhead(second)
}

fn key(point: Point) -> [u64; 2] {
    [point.x, point.y].map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}
