// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/swap_ports.go and lib/geo/point.go.

use std::collections::HashSet;

use super::{
    Endpoint, Error, GraphArena, PROXIMITY, Point, PortGroups, PortSide, SourceRouteGuard, ViewId,
    compatible, key,
};
use crate::layout_graph::{
    geometry::source_difference_of_products,
    route_port::{is_l_shaped, is_s_shaped, is_u_shaped, s_to_l_bend},
};

impl PortGroups {
    pub(super) fn adjacent_sides(
        &self,
        arena: &mut GraphArena,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let owner = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let mut changed = false;
        let sides = |side: PortSide| self.sides[side.index()].iter().copied();
        for a in sides(PortSide::Top).chain(sides(PortSide::Bottom)) {
            work.step()?;
            for b in sides(PortSide::Left).chain(sides(PortSide::Right)) {
                work.step()?;
                if arena.port_path(a.edge).len() <= 2 {
                    break;
                }
                if arena.port_path(b.edge).len() <= 2 {
                    continue;
                }
                let [a_port, a_bend, a_end] = arena.port_points(a);
                let [b_port, b_bend, b_end] = arena.port_points(b);
                if !compatible(&self.uses, arena, a, b, a_port, b_port) {
                    continue;
                }
                let Some(intersection) = rounded_intersection(a_bend, a_end, b_bend, b_end) else {
                    continue;
                };
                let a_before = copy_points(arena.port_path(a.edge), work)?;
                let b_before = copy_points(arena.port_path(b.edge), work)?;
                arena.set_port_pair(a, [b_port, b_bend]);
                arena.set_port_pair(b, [a_port, a_bend]);
                #[cfg(test)]
                {
                    work.notify_route_write(a.edge);
                    work.notify_route_write(b.edge);
                }
                arena.insert_port_intersection(a, intersection, work)?;
                arena.insert_port_intersection(b, intersection, work)?;
                let a_improved = arena.refine_swapped_port(owner, a.edge, work)?;
                let b_improved = arena.refine_swapped_port(owner, b.edge, work)?;
                if a_improved || b_improved {
                    changed = true;
                } else {
                    // Go restores copies, including their replacement slice capacity.
                    arena.edge_routes.insert(a.edge, a_before);
                    arena.edge_routes.insert(b.edge, b_before);
                }
            }
        }
        Ok(changed)
    }
}

impl GraphArena {
    fn insert_port_intersection(
        &mut self,
        end: Endpoint,
        intersection: Point,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let length = self.port_path(end.edge).len();
        let index = if end.reverse { length - 2 } else { 2 };
        self.insert_port_point(end.edge, index, intersection, work)?;
        let path = self
            .edge_routes
            .get_mut(&end.edge)
            .expect("active routed edge");
        let [bend, intersection] = [end.index(path.len(), 1), index];
        let half_spacing = PROXIMITY / 2.0;
        if path[intersection].x == path[bend].x {
            path[intersection].x += half_spacing;
            path[bend].x += half_spacing;
        } else {
            path[intersection].y -= half_spacing;
            path[bend].y -= half_spacing;
        }
        Ok(())
    }

    fn insert_port_point(
        &mut self,
        edge: usize,
        index: usize,
        point: Point,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let route = self.port_path(edge);
        let mut next = Vec::with_capacity(route.len() + 1);
        for (slot, &existing) in route.iter().enumerate() {
            work.step()?;
            if slot == index {
                next.push(point);
            }
            next.push(existing);
        }
        if index == route.len() {
            next.push(point);
        }
        self.edge_routes.insert(edge, next);
        Ok(())
    }

    fn remove_first_port_bends(
        &mut self,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let route = self.port_path(edge);
        let mut next = Vec::with_capacity(route.len() - 3);
        'point: for (slot, &point) in route.iter().enumerate() {
            work.step()?;
            for removed in [1, 2, 3] {
                work.step()?;
                if slot == removed {
                    continue 'point;
                }
            }
            next.push(point);
        }
        self.edge_routes.insert(edge, next);
        Ok(())
    }

    fn refine_swapped_port(
        &mut self,
        view: ViewId,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        work.step()?;
        let record = &self.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let route = self.port_path(edge);
        if from == to
            || route.len() <= 2
            || self.route_columns(edge).iter().all(Option::is_some)
            || [from, to].into_iter().any(|node| {
                self.node_state[node]
                    .graph
                    .and_then(|owner| self.node_to_tree(owner))
                    .is_some_and(|trees| trees.contains_key(&node))
            })
        {
            return Ok(false);
        }
        let mut occupied = self.occupied_ports(from, work)?;
        for port in self.occupied_ports(to, work)? {
            work.step()?;
            occupied.insert(port);
        }

        if is_s_shaped(route) || is_l_shaped(route) {
            return self.straighten_swapped_port(view, [from, to], edge, &occupied, work);
        }
        if is_u_shaped(route) || !is_s_shaped(&route[..4]) {
            return Ok(false);
        }
        let first = std::array::from_fn(|index| route[index]);
        let bend = s_to_l_bend(first);
        if !self.port_segments_clear(
            view,
            &[from, to],
            [[first[0], bend], [bend, first[3]]],
            work,
        )? {
            return Ok(false);
        }
        self.remove_first_port_bends(edge, work)?;
        self.insert_port_point(edge, 1, bend, work)?;
        Ok(true)
    }

    fn occupied_ports(
        &self,
        node: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<HashSet<[u64; 2]>, Error> {
        let incident = &self.ordered_graph.nodes[node].incident_edges;
        let mut ports = HashSet::with_capacity(incident.len());
        for &edge in incident {
            work.step()?;
            ports.insert(key(self
                .port_end(edge, node)
                .point(self.port_path(edge), 0)));
        }
        Ok(ports)
    }

    fn straighten_swapped_port(
        &mut self,
        view: ViewId,
        endpoints: [usize; 2],
        edge: usize,
        occupied: &HashSet<[u64; 2]>,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let Some(tunnel) = self.source_tunnel_ranges(view, endpoints, false, work)? else {
            return Ok(false);
        };
        let route = self.port_path(edge);
        let ports = [route[0], route[route.len() - 1]];
        for span in tunnel.spans {
            work.step()?;
            let mut offset = span.start + PROXIMITY;
            while offset <= span.end - PROXIMITY {
                work.step()?;
                let points = ports.map(|port| {
                    if tunnel.horizontal {
                        Point { y: offset, ..port }
                    } else {
                        Point { x: offset, ..port }
                    }
                });
                if points.iter().all(|&point| !occupied.contains(&key(point))) {
                    self.edge_routes.insert(edge, points.into());
                    return Ok(true);
                }
                offset += PROXIMITY;
            }
        }
        Ok(false)
    }
}

fn copy_points(route: &[Point], work: &mut SourceRouteGuard<'_>) -> Result<Vec<Point>, Error> {
    let mut copy = Vec::with_capacity(route.len());
    for &point in route {
        work.step()?;
        copy.push(point);
    }
    Ok(copy)
}

// Preserve Go's comparisons if finite inputs overflow during the calculation.
#[allow(clippy::manual_range_contains)]
fn rounded_intersection(u0: Point, u1: Point, v0: Point, v1: Point) -> Option<Point> {
    let [ux, uy] = [u1.x - u0.x, u1.y - u0.y];
    let [vx, vy] = [v1.x - v0.x, v1.y - v0.y];
    let [dx, dy] = [v0.x - u0.x, v0.y - u0.y];
    let denominator = source_difference_of_products(uy, vx, ux, vy);
    if denominator == 0.0 {
        return None;
    }
    let s = source_difference_of_products(vx, dy, vy, dx) / denominator;
    let t = source_difference_of_products(ux, dy, uy, dx) / denominator;
    if s < 0.0 || s > 1.0 || t < 0.0 || t > 1.0 {
        return None;
    }
    Some(Point {
        x: u0.x + (s * ux).round(),
        y: u0.y + (s * uy).round(),
    })
}
