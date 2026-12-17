// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_fastpath,ovg_resource}.go.

use std::collections::{HashMap, HashSet};

use super::{
    SourceOvgBuild, SourceRouteGuard,
    fast_geometry::NearScan,
    hierarchy::RoutingHierarchy,
    intersections::{PortIndex, node_bounds},
    ports::SourceOvg,
};
use crate::layout_graph::geometry::{Bounds, go_max, go_min};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::ovg_seed::slingshot::Orientation;
use crate::{Error, Point, geometry::Box};

const OVERSHOOT: f64 = 100.0;

impl SourceOvg {
    pub(crate) fn add_edge_nodes(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        ranks: &HashMap<usize, RoutingHierarchy>,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let active = &arena.view(view).nodes;
        let overlaps = self.fixed_overlaps(arena, view, work, stage)?;
        let index = PortIndex::new(self, arena, Some(active), &overlaps, work, stage)?;
        self.add_edge_fill_points(arena, view, ranks, &index, work, stage)
    }

    pub(super) fn add_edge_fill_points(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        ranks: &HashMap<usize, RoutingHierarchy>,
        index: &PortIndex,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let near_nodes = NearScan::new(arena, &arena.view(view).nodes);
        for &edge in &arena.view(view).edges {
            work.step(stage)?;
            let edge = &arena.ordered_graph.edges[edge];
            let [from, to] = [edge.from, edge.to];
            if from == to
                || ranks
                    .get(&from)
                    .is_some_and(|group| Some(group) == ranks.get(&to))
            {
                continue;
            }
            let points = self
                .perimeter(arena, [from, to], work, stage)?
                .into_iter()
                .chain(self.halfway(arena, [from, to], work, stage)?);
            for point in points {
                let (near, units) = near_nodes.counted(point)?;
                if near {
                    work.step_many(stage, units + 2)?;
                    continue;
                }
                let (clear, additional) = index.one_direct_line(arena, point);
                work.step_many(stage, units + additional + 2)?;
                if clear {
                    self.add_point(point, work, stage)?;
                }
            }
        }
        work.check()
    }

    fn perimeter(
        &self,
        arena: &GraphArena,
        nodes: [usize; 2],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Point>, Error> {
        let [[left, right], [top, bottom]] = node_bounds(arena, nodes[0])?;
        let [[other_left, other_right], [other_top, other_bottom]] = node_bounds(arena, nodes[1])?;
        let left = go_min(left, other_left) - OVERSHOOT;
        let right = go_max(right, other_right) + OVERSHOOT;
        let top = go_min(top, other_top) - OVERSHOOT;
        let bottom = go_max(bottom, other_bottom) + OVERSHOOT;
        let mut points = Vec::new();
        for node in nodes {
            work.step(stage)?;
            for (side, coordinate, use_x) in [
                (1, top, true),
                (4, bottom, true),
                (2, left, false),
                (8, right, false),
            ] {
                for port in self.ports_by_side(node, side, work, stage)? {
                    work.step(stage)?;
                    points.push(project(self.vertices[port].point, coordinate, use_x));
                }
            }
        }
        points.extend([
            Point { x: left, y: top },
            Point { x: right, y: top },
            Point { x: left, y: bottom },
            Point {
                x: right,
                y: bottom,
            },
        ]);
        work.check()?;
        Ok(points)
    }

    pub(super) fn ports_by_side(
        &self,
        node: usize,
        side: u8,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut result = Vec::new();
        let ports = self.ports.get(&node).map_or(&[][..], Vec::as_slice);
        if ports.len() <= 16 {
            for &port in ports {
                work.step(stage)?;
                if !result.contains(&port)
                    && self.vertices[port]
                        .owners
                        .iter()
                        .any(|owner| owner.node == node && owner.sides & side != 0)
                {
                    result.push(port);
                }
            }
        } else {
            let mut seen = crate::fast_hash::FastHashSet::default();
            for &port in ports {
                work.step(stage)?;
                if seen.insert(port)
                    && self.vertices[port]
                        .owners
                        .iter()
                        .any(|owner| owner.node == node && owner.sides & side != 0)
                {
                    result.push(port);
                }
            }
        }
        work.check()?;
        Ok(result)
    }

    fn halfway(
        &self,
        arena: &GraphArena,
        [from, to]: [usize; 2],
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<Point>, Error> {
        let (top, bottom, left, right) =
            match Orientation::between_boxes(body(arena, from)?, body(arena, to)?) {
                Orientation::Top => (false, true, false, false),
                Orientation::TopLeft => (false, true, false, true),
                Orientation::TopRight => (false, true, true, false),
                Orientation::Bottom => (true, false, false, false),
                Orientation::BottomLeft => (true, false, false, true),
                Orientation::BottomRight => (true, false, true, false),
                Orientation::Left => (false, false, false, true),
                Orientation::Right => (false, false, true, false),
                Orientation::Overlap => {
                    work.check()?;
                    return Ok(Vec::new());
                }
            };
        let mut from_bounds = Self::halfway_bounds(arena, from, work, stage)?;
        let mut to_bounds = Self::halfway_bounds(arena, to, work, stage)?;
        let mut ports = self.halfway_ports(arena, from, &mut from_bounds, work, stage)?;
        ports.extend(self.halfway_ports(arena, to, &mut to_bounds, work, stage)?);
        let [left_x, right_x, top_y, bottom_y] = [
            (from_bounds[0][0] + to_bounds[0][1]) / 2.0,
            (to_bounds[0][0] + from_bounds[0][1]) / 2.0,
            (from_bounds[1][0] + to_bounds[1][1]) / 2.0,
            (to_bounds[1][0] + from_bounds[1][1]) / 2.0,
        ];
        let mut points = Vec::new();
        for (active, coordinate, use_x) in [
            (top, top_y, true),
            (bottom, bottom_y, true),
            (left, left_x, false),
            (right, right_x, false),
        ] {
            if active {
                for &port in &ports {
                    work.step(stage)?;
                    points.push(project(self.vertices[port].point, coordinate, use_x));
                }
            }
        }
        for (active, x, y) in [
            (right && bottom, right_x, bottom_y),
            (right && top, right_x, top_y),
            (left && top, left_x, top_y),
            (left && bottom, left_x, bottom_y),
        ] {
            if active {
                points.push(Point { x, y });
            }
        }
        work.check()?;
        Ok(points)
    }

    fn halfway_bounds(
        arena: &GraphArena,
        node: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Bounds, Error> {
        if let Some(id) = arena.node_state[node].cluster {
            return tight_bounds(arena, &arena.cluster_records[id.0].nodes, work, stage);
        }
        Ok(node_bounds(arena, node)?.map(|[first, second]| [first, second.round()]))
    }

    fn halfway_ports(
        &self,
        arena: &GraphArena,
        node: usize,
        bounds: &mut Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut ports = self.ports.get(&node).cloned().unwrap_or_default();
        if let Some(id) = arena.node_state[node].sequence {
            let steps = &arena.sequence_records[id.0].nodes;
            *bounds = tight_bounds(arena, steps, work, stage)?;
            for &other in steps {
                work.step(stage)?;
                if other != node {
                    ports.extend(self.ports.get(&other).into_iter().flatten());
                }
            }
        }
        Ok(ports)
    }
}

fn body(arena: &GraphArena, slot: usize) -> Result<Box, Error> {
    let point = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
    let body = &arena.ordered_graph.nodes[slot];
    Ok(Box {
        x: point.x,
        y: point.y,
        width: body.width,
        height: body.height,
    })
}

fn project(point: Point, coordinate: f64, use_x: bool) -> Point {
    if use_x {
        Point {
            x: point.x,
            y: coordinate,
        }
    } else {
        Point {
            x: coordinate,
            y: point.y,
        }
    }
}

pub(super) fn tight_bounds(
    arena: &GraphArena,
    nodes: &[usize],
    work: &mut SourceOvgBuild<'_>,
    stage: &mut SourceRouteGuard<'_>,
) -> Result<Bounds, Error> {
    let Some(&first) = nodes.first() else {
        work.check()?;
        return Ok([[f64::NEG_INFINITY, f64::INFINITY]; 2]);
    };
    let mut bounds = node_bounds(arena, first)?;
    for &node in nodes {
        work.step(stage)?;
        for (bounds, next) in bounds.iter_mut().zip(node_bounds(arena, node)?) {
            bounds[0] = go_min(bounds[0], next[0]);
            bounds[1] = go_max(bounds[1], next[1]);
        }
    }
    work.check()?;
    Ok(bounds)
}
