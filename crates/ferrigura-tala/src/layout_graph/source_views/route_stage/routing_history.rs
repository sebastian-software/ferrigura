// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_edge_router,route_directions,route_search_index}.go.

use std::collections::{HashMap, HashSet};

use super::ovg::ports::SourceOvg;
use super::route_search_work::SourceRouteSearchWork;
use super::{Error, GraphArena};
use crate::Point;
use crate::layout_graph::geometry::source_segments_intersect;
use crate::ovg_seed::{
    RouteScan,
    grid::{Direction, Grid, Segment},
    point_key,
};

mod segments;
use segments::RouteSegments;

type PointKey = (u64, u64);

pub(super) struct RoutedPath {
    pub(super) edge: usize,
    pub(super) points: Vec<Point>,
    pub(super) vertices: Vec<Option<usize>>,
    pub(super) ports: [Point; 2],
    directions: Option<DirectedLines>,
}

impl RoutedPath {
    pub(super) fn new(
        edge: usize,
        points: Vec<Point>,
        vertices: Vec<Option<usize>>,
    ) -> Result<Self, Error> {
        if points.len() < 2 || points.len() != vertices.len() {
            return Err(Error::InvalidGraph);
        }
        let ports = [points[1], points[points.len() - 2]];
        Ok(Self {
            edge,
            points,
            vertices,
            ports,
            directions: None,
        })
    }

    pub(super) fn from_ovg(
        ovg: &SourceOvg,
        edge: usize,
        indices: Vec<usize>,
    ) -> Result<Self, Error> {
        let points = indices
            .iter()
            .map(|&slot| ovg.vertices[slot].point)
            .collect();
        Self::new(edge, points, indices.into_iter().map(Some).collect())
    }
}

#[derive(Default)]
struct LinkState {
    nearby: bool,
    crossed: bool,
    overlaps: Vec<usize>,
}

pub(super) struct RoutingHistory<'a> {
    pub(super) routes: Vec<RoutedPath>,
    pub(super) ovg: &'a SourceOvg,
    grid: &'a Grid,
    by_point: HashMap<PointKey, Vec<usize>>,
    links: Vec<LinkState>,
    segments: RouteSegments,
}

impl<'a> RoutingHistory<'a> {
    pub(super) fn new(ovg: &'a SourceOvg, grid: &'a Grid) -> Self {
        Self {
            routes: Vec::new(),
            ovg,
            grid,
            by_point: HashMap::new(),
            links: std::iter::repeat_with(LinkState::default)
                .take(ovg.edges.len())
                .collect(),
            segments: RouteSegments::default(),
        }
    }

    pub(super) fn add(
        &mut self,
        arena: &GraphArena,
        route: RoutedPath,
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        let edge = &arena.ordered_graph.edges[route.edge];
        let is_loop = edge.from == edge.to;
        let vertices = &route.vertices;
        let mut seen = HashSet::new();
        for &vertex in &vertices[usize::from(is_loop)..] {
            work.step()?;
            if vertex.is_some_and(|slot| !seen.insert(slot)) {
                return Err(Error::InvalidGraph);
            }
        }
        // Endpoint captions are positioned before this index is updated. A
        // failed flavor drops the whole private set of accepted routes.
        let index = self.routes.len();
        self.routes.push(route);
        let route = &self.routes[index];
        let points = &route.points;
        let vertices = &route.vertices;
        for (position, &point) in points.iter().enumerate() {
            work.step()?;
            self.by_point
                .entry(point_key(point))
                .or_default()
                .push(index);
            if position > 0 && position < points.len() - 2 {
                let segment = Segment {
                    from: point,
                    to: points[position + 1],
                };
                let identities = [position, position + 1].map(|i| {
                    vertices[i].map_or(VertexIdentity::Detached(index, i), VertexIdentity::Ovg)
                });
                if self.segments.add(identities, segment, work)? {
                    self.grid
                        .visit_crossed(segment, work, |link| self.links[link].crossed = true)?;
                }
            }
        }
        if !arena
            .sequence_edge_facts
            .get(&route.edge)
            .is_some_and(|facts| facts.invisible)
        {
            for pair in points[1..points.len() - 1].windows(2) {
                work.step()?;
                let segment = Segment {
                    from: pair[0],
                    to: pair[1],
                };
                self.grid.visit_nearby(segment, work, |link, on_line| {
                    let state = &mut self.links[link];
                    state.nearby = true;
                    if on_line {
                        state.overlaps.push(index);
                    }
                })?;
            }
        }
        work.check()
    }

    pub(super) fn routes_at(&self, slot: usize) -> &[usize] {
        self.routes_for_point(self.ovg.vertices[slot].point)
    }

    fn routes_for_point(&self, point: Point) -> &[usize] {
        self.by_point
            .get(&point_key(point))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn overlapping_routes(&self, link: usize) -> &[usize] {
        &self.links[link].overlaps
    }

    pub(super) fn nearby_link(&self, link: usize) -> bool {
        self.links[link].nearby
    }

    pub(super) fn crossed_link(&self, link: usize) -> bool {
        self.links[link].crossed
    }

    pub(super) fn blocks_traversal(
        &mut self,
        arena: &GraphArena,
        directed: bool,
        link: usize,
        ends: [usize; 2],
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        let tunnel = self.ovg.states[ends[1]].tunnel;
        if !directed && !tunnel {
            return Ok(false);
        }
        let points = ends.map(|id| self.ovg.vertices[id].point);
        for &route in &self.links[link].overlaps {
            work.step()?;
            let route = &mut self.routes[route];
            if directed
                && edge_directed(arena, route.edge)
                && opposing_route_segment(route, points, work)?
            {
                return Ok(true);
            }
            if tunnel {
                work.add(route.points.len())?;
                if entire_colinear(&route.points, points) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn find_overlapping_routes(
        &self,
        points: [Point; 2],
        work: &mut impl RouteScan,
    ) -> Result<Vec<usize>, Error> {
        let segment = Segment {
            from: points[0],
            to: points[1],
        };
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for overlap in self.segments.overlapping(segment, work)? {
            work.step()?;
            for &first in self.routes_for_point(overlap.from) {
                work.step()?;
                for &second in self.routes_for_point(overlap.to) {
                    work.step()?;
                    if first == second && seen.insert(second) {
                        found.push(second);
                    }
                }
            }
        }
        Ok(found)
    }

    pub(super) fn crosses_existing(
        &self,
        [from, to]: [Point; 2],
        work: &mut SourceRouteSearchWork<'_, '_, '_, '_>,
    ) -> Result<bool, Error> {
        self.segments.intersects(Segment { from, to }, work)
    }
}

fn edge_directed(arena: &GraphArena, edge: usize) -> bool {
    let [a, b] = arena
        .source_line_arrowheads(edge)
        .map(|arrow| !matches!(arrow, "" | "none"));
    a != b
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum VertexIdentity {
    Ovg(usize),
    Detached(usize, usize),
}

type DirectedLines = HashMap<(Direction, u64), Vec<(f64, f64)>>;

fn opposing_route_segment(
    route: &mut RoutedPath,
    [from, to]: [Point; 2],
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    if route.directions.is_none() {
        let mut lines = DirectedLines::new();
        for pair in route.points[..route.points.len() - 1].windows(2) {
            work.step()?;
            let [first, second] = [pair[0], pair[1]];
            if first != second
                && let Some((key, a, b)) = directed_axis(first, second)
            {
                lines.entry(key).or_default().push((a, b));
            }
        }
        route.directions = Some(lines);
    }
    let Some((key, a, b)) = directed_axis(from, to) else {
        return Ok(false);
    };
    let Some(line) = route
        .directions
        .as_ref()
        .expect("cached route directions")
        .get(&key)
    else {
        return Ok(false);
    };
    for &(start, end) in line {
        work.step()?;
        let [low, high] = [start.min(end), start.max(end)];
        if a.max(b) < low || high < a.min(b) {
            continue;
        }
        if ((a == low || a == high) && (b < low || b > high))
            || ((b == low || b == high) && (a < low || a > high))
        {
            return Ok(false);
        }
        if (end > start && b < a) || (end < start && b > a) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn directed_axis(from: Point, to: Point) -> Option<((Direction, u64), f64, f64)> {
    let (direction, axis, a, b) = if from.y == to.y {
        (Direction::Horizontal, from.y, from.x, to.x)
    } else if from.x == to.x {
        (Direction::Vertical, from.x, from.y, to.y)
    } else {
        return None;
    };
    Some(((direction, point_key(Point { x: axis, y: 0.0 }).0), a, b))
}

fn entire_colinear(route: &[Point], [from, to]: [Point; 2]) -> bool {
    let Some(((direction, _), a, b)) = directed_axis(from, to) else {
        return false;
    };
    let low = a.min(b);
    let high = a.max(b);
    let axis = match direction {
        Direction::Horizontal => from.y,
        Direction::Vertical => from.x,
    };
    route[1..route.len() - 1].iter().all(|&point| {
        let (point_axis, value) = match direction {
            Direction::Horizontal => (point.y, point.x),
            Direction::Vertical => (point.x, point.y),
        };
        point_axis == axis && low <= value && value <= high
    })
}
