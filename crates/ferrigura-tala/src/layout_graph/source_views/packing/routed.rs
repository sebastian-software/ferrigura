// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/binpack.go.

use std::collections::{HashMap, HashSet};

use super::controller::{Positions, offset};
use super::{Error, GraphArena, ViewId, WorkGuard, finish, step};
use crate::Point;
use crate::layout_graph::geometry::segment_intersects_box;

#[derive(Clone, Copy)]
pub(super) struct MovableSides {
    pub(super) left: bool,
    pub(super) top: bool,
    pub(super) right: bool,
    pub(super) bottom: bool,
}

impl Default for MovableSides {
    fn default() -> Self {
        Self {
            left: true,
            top: true,
            right: true,
            bottom: true,
        }
    }
}

#[derive(Default)]
pub(super) struct OriginalRoutes {
    routes: HashMap<usize, Vec<Point>>,
    order: Vec<usize>,
}

impl OriginalRoutes {
    pub(super) fn record(
        &mut self,
        arena: &GraphArena,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            step(work)?;
            if let std::collections::hash_map::Entry::Vacant(record) = self.routes.entry(edge) {
                let route = arena.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
                let mut saved = Vec::with_capacity(route.len());
                for &point in route {
                    step(work)?;
                    saved.push(point);
                }
                record.insert(saved);
                self.order.push(edge);
            }
        }
        Ok(())
    }

    pub(super) fn restore(
        &self,
        arena: &mut GraphArena,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        for &edge in &self.order {
            step(work)?;
            let points = arena
                .edge_routes
                .get_mut(&edge)
                .ok_or(Error::InvalidGraph)?;
            for (point, saved) in points.iter_mut().zip(&self.routes[&edge]) {
                step(work)?;
                *point = *saved;
            }
        }
        Ok(())
    }

    pub(super) fn packed_leaves_block_fixed_routes(
        &self,
        arena: &GraphArena,
        view: ViewId,
        original_positions: &Positions,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &node in &original_positions.order {
            step(work)?;
            let state = &arena.node_state[node];
            if state.is_container
                || state.invisible
                || state.top_left == Some(original_positions.points[&node])
            {
                continue;
            }
            let bounds = arena.packing_body(node)?;
            let geometry = [[bounds.x, bounds.right()], [bounds.y, bounds.bottom()]];
            for &edge in &arena.view(view).edges {
                step(work)?;
                if self.routes.contains_key(&edge) {
                    continue;
                }
                let route = arena.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
                for pair in route.windows(2) {
                    step(work)?;
                    if segment_intersects_box(Some(pair[0]), Some(pair[1]), Some(geometry)) {
                        return Ok(true);
                    }
                }
            }
        }
        finish(work)?;
        Ok(false)
    }
}

impl GraphArena {
    pub(super) fn append_rigid_route_motion(
        &mut self,
        nodes: &[usize],
        original: &Positions,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut moved = HashSet::new();
        for &node in nodes {
            step(work)?;
            let delta = offset(
                self.node_state[node].top_left.ok_or(Error::InvalidGraph)?,
                original.points[&node],
            );
            for &edge in &self.ordered_graph.nodes[node].incident_edges {
                step(work)?;
                if !moved.insert(edge) {
                    continue;
                }
                for point in self.edge_routes.get_mut(&edge).ok_or(Error::InvalidGraph)? {
                    step(work)?;
                    point.x += delta.x;
                    point.y += delta.y;
                }
            }
        }
        Ok(())
    }

    pub(super) fn packing_routed_segments(
        &self,
        edges: &[usize],
        horizontal: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<[Point; 2]>, Error> {
        let mut segments = Vec::new();
        for &edge in edges {
            step(work)?;
            self.ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            let route = self
                .edge_routes
                .get(&edge)
                .map_or(&[][..], |points| points.as_slice());
            for pair in route.windows(2) {
                step(work)?;
                let [first, second] = [pair[0], pair[1]];
                let (a, b, aligned) = if horizontal {
                    (first.x, second.x, first.y == second.y)
                } else {
                    (first.y, second.y, first.x == second.x)
                };
                if aligned {
                    segments.push(if a < b {
                        [first, second]
                    } else {
                        [second, first]
                    });
                }
            }
        }
        finish(work)?;
        Ok(segments)
    }

    pub(super) fn packing_movable_route_sides(
        &self,
        root: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<MovableSides, Error> {
        let mut sides = MovableSides::default();
        let Some(root) = root else { return Ok(sides) };
        for &edge in &self.ordered_graph.nodes[root].incident_edges {
            step(work)?;
            let route = self.edge_routes.get(&edge).ok_or(Error::InvalidGraph)?;
            if route.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            let [start, end] = if self.ordered_graph.edges[edge].from == root {
                [route[0], route[1]]
            } else {
                [route[route.len() - 1], route[route.len() - 2]]
            };
            if start.y == end.y {
                sides.right &= start.x >= end.x;
                sides.left &= start.x <= end.x;
            } else if start.x == end.x {
                sides.bottom &= start.y >= end.y;
                sides.top &= start.y <= end.y;
            } else {
                return Ok(MovableSides {
                    left: false,
                    top: false,
                    right: false,
                    bottom: false,
                });
            }
        }
        Ok(sides)
    }
}
