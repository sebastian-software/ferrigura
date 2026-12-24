// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_edge_router,route_directions,route_search_index}.go.

use std::sync::Arc;

use super::ovg::ports::SourceOvg;
use super::route_caption_cost::{SourceCaptionCost, SourceCaptionHistory, SourceRouteCaption};
use super::route_search_work::SourceRouteSearchWork;
use super::route_slingshot::{SlingshotExisting, SlingshotHistory, SourceSlingshot};
use super::selected_routes::segment_endpoints;
use super::weighted::{HistoryRoute, WeightedHistory, WeightedRouter};
use super::{Error, GraphArena};
use crate::Point;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::geometry::{segment_intersects_box, source_segments_intersect};
use crate::ovg_seed::{
    RouteScan,
    grid::{Direction, Grid, Segment},
    point_key,
};

mod index;
mod segments;
pub(super) use index::PointClasses;
use index::RouteSearchIndex;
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
        let [_, second, ..] = points.as_slice() else {
            return Err(Error::InvalidGraph);
        };
        let ports = [*second, points[points.len() - 2]];
        Self::from_history(edge, points, vertices, ports)
    }

    /// An imported route can be a point-only reservation with explicit ports.
    pub(super) fn from_history(
        edge: usize,
        points: Vec<Point>,
        vertices: Vec<Option<usize>>,
        ports: [Point; 2],
    ) -> Result<Self, Error> {
        if points.len() != vertices.len() {
            return Err(Error::InvalidGraph);
        }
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

pub(super) struct RoutingHistory<'a> {
    pub(super) routes: Vec<RoutedPath>,
    pub(super) ovg: &'a SourceOvg,
    grid: &'a Grid,
    index: RouteSearchIndex<'a>,
    segments: RouteSegments,
    captions: Vec<SourceRouteCaption>,
}

impl<'a> RoutingHistory<'a> {
    #[cfg(test)]
    pub(super) fn new(ovg: &'a SourceOvg, grid: &'a Grid) -> Self {
        Self::with_classes(ovg, grid, Arc::new(PointClasses::new(ovg)))
    }

    pub(super) fn with_classes(
        ovg: &'a SourceOvg,
        grid: &'a Grid,
        classes: Arc<PointClasses>,
    ) -> Self {
        Self {
            routes: Vec::new(),
            ovg,
            grid,
            index: RouteSearchIndex::new(ovg, classes),
            segments: RouteSegments::default(),
            captions: Vec::new(),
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
        let vertices = route
            .vertices
            .get(usize::from(is_loop)..)
            .ok_or(Error::InvalidGraph)?;
        let mut seen = FastHashSet::default();
        for &vertex in vertices {
            work.step()?;
            if vertex.is_some_and(|slot| !seen.insert(slot)) {
                return Err(Error::InvalidGraph);
            }
        }
        for side in 0..2 {
            if arena
                .edge_endpoint_labels
                .get(&route.edge)
                .is_some_and(|metadata| metadata.size[side].is_some())
                || arena
                    .edge_route_metadata
                    .get(&route.edge)
                    .is_some_and(|metadata| metadata.endpoint_text[side].is_some())
            {
                work.add(route.points.len())?;
                if route.points.len() < 2 {
                    return Err(Error::InvalidGraph);
                }
                let points = segment_endpoints(&route.points);
                if let Some(caption) =
                    arena.source_position_route_caption(route.edge, side, &points)?
                {
                    self.captions.push(caption);
                }
            }
        }
        let index = self.routes.len();
        self.routes.push(route);
        let route = &self.routes[index];
        let points = &route.points;
        let vertices = &route.vertices;
        let interior_segments = 1..points.len().saturating_sub(2);
        for (position, &point) in points.iter().enumerate() {
            work.step()?;
            self.index.add_route_at_point(point, index);
            if interior_segments.contains(&position) {
                let segment = Segment {
                    from: point,
                    to: points[position + 1],
                };
                let identities = [position, position + 1].map(|i| {
                    vertices[i].map_or(VertexIdentity::Detached(index, i), VertexIdentity::Ovg)
                });
                if self.segments.add(identities, segment, work)? {
                    self.grid.visit_crossed(segment, work, |link| {
                        self.index.mark_crossed(&self.ovg.edges[link], link);
                    })?;
                }
            }
        }
        if !arena
            .sequence_edge_facts
            .get(&route.edge)
            .is_some_and(|facts| facts.invisible)
        {
            for position in interior_segments {
                work.step()?;
                let segment = Segment {
                    from: points[position],
                    to: points[position + 1],
                };
                self.grid.visit_nearby(segment, work, |link, on_line| {
                    let edge = &self.ovg.edges[link];
                    self.index.mark_nearby(edge, link);
                    if on_line {
                        self.index.add_overlapping_route(edge, link, index);
                    }
                })?;
            }
        }
        work.check()
    }

    pub(super) fn routes_at(&self, slot: usize) -> &[usize] {
        self.index
            .routes_at_node(&self.ovg.vertices[slot], self.ovg.states[slot].index)
    }

    fn routes_for_point(&self, point: Point) -> &[usize] {
        self.index.routes_at_point(point)
    }

    pub(super) fn overlapping_routes(&self, link: usize) -> &[usize] {
        self.index.overlapping_routes(&self.ovg.edges[link], link)
    }

    pub(super) fn nearby_link(&self, link: usize) -> bool {
        self.index.is_nearby(&self.ovg.edges[link], link)
    }

    pub(super) fn crossed_link(&self, link: usize) -> bool {
        self.index.is_crossed(&self.ovg.edges[link], link)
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
        for &route in self.index.overlapping_routes(&self.ovg.edges[link], link) {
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
        let mut seen = FastHashSet::default();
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

type DirectedLines = FastHashMap<(Direction, u64), Vec<(f64, f64)>>;

fn opposing_route_segment(
    route: &mut RoutedPath,
    [from, to]: [Point; 2],
    work: &mut impl RouteScan,
) -> Result<bool, Error> {
    if route.directions.is_none() {
        let mut lines = DirectedLines::default();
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

impl WeightedHistory for RoutingHistory<'_> {
    fn routes_at(&self, slot: usize) -> &[usize] {
        self.routes_at(slot)
    }

    fn route(&self, index: usize) -> HistoryRoute<'_> {
        let row = &self.routes[index];
        HistoryRoute {
            edge: row.edge,
            vertices: &row.vertices,
            ports: row.ports,
        }
    }

    fn overlapping_routes(&self, link: usize) -> &[usize] {
        self.overlapping_routes(link)
    }
    fn nearby_link(&self, link: usize) -> bool {
        self.nearby_link(link)
    }
    fn crossed_link(&self, link: usize) -> bool {
        self.crossed_link(link)
    }

    fn blocks_traversal(
        &mut self,
        router: &WeightedRouter<'_>,
        directed: bool,
        link: usize,
        ends: [usize; 2],
        work: &mut SourceRouteSearchWork<'_, '_, '_, '_>,
    ) -> Result<bool, Error> {
        self.blocks_traversal(router.arena, directed, link, ends, work)
    }

    fn positioned_labels_penalty(
        &self,
        _router: &WeightedRouter<'_>,
        link: usize,
        work: &mut SourceRouteSearchWork<'_, '_, '_, '_>,
    ) -> Result<f64, Error> {
        if self.captions.is_empty() {
            return Ok(0.0);
        }
        let [from, to] = self.ovg.edges[link]
            .ends
            .map(|slot| self.ovg.vertices[slot].point);
        for caption in &self.captions {
            work.step()?;
            let area = caption.area;
            let bounds = [[area.x, area.right()], [area.y, area.bottom()]];
            if segment_intersects_box(Some(from), Some(to), Some(bounds)) {
                return Ok(crate::ovg_seed::search::BASICALLY_INFINITY);
            }
        }
        Ok(0.0)
    }

    fn arrowhead_penalty(
        &self,
        router: &WeightedRouter<'_>,
        edge: usize,
        side: usize,
        points: [Point; 2],
        non_ancestors: &[usize],
        work: &mut SourceRouteSearchWork<'_, '_, '_, '_>,
    ) -> Result<f64, Error> {
        let Some(caption) = router
            .arena
            .source_position_route_caption(edge, side, &points)?
        else {
            return Ok(0.0);
        };
        SourceCaptionCost {
            arena: router.arena,
            nodes: non_ancestors,
            labels: &self.captions,
            turn_cost: router.costs.turn,
        }
        .score(
            &caption,
            self.routes
                .iter()
                .map(|route| (route.edge, route.points.as_slice())),
            work,
        )
    }
}

impl<'w, 'a, 's, 'c> SlingshotHistory<SourceRouteSearchWork<'w, 'a, 's, 'c>>
    for RoutingHistory<'_>
{
    fn len(&self) -> usize {
        self.routes.len()
    }

    fn route(&self, index: usize) -> SlingshotExisting<'_> {
        let route = &self.routes[index];
        SlingshotExisting {
            points: &route.points,
            ports: route.ports,
        }
    }

    fn occupied(
        &mut self,
        search: &SourceSlingshot<'_>,
        edge: usize,
        vertices: [usize; 2],
        work: &mut SourceRouteSearchWork<'w, 'a, 's, 'c>,
    ) -> Result<bool, Error> {
        let points = vertices.map(|slot| self.ovg.vertices[slot].point);
        let mut overlapping = Vec::new();
        for route in self.find_overlapping_routes(points, work)? {
            work.step()?;
            let row = &mut self.routes[route];
            overlapping.push(row.edge);
            if edge_directed(search.arena, edge)
                && edge_directed(search.arena, row.edge)
                && opposing_route_segment(row, points, work)?
            {
                return Ok(true);
            }
        }
        if overlapping.is_empty() && work.has_signal() {
            work.check()?;
            return Ok(false);
        }
        let empty = [FastHashSet::default(), FastHashSet::default()];
        let shareable = search
            .arena
            .source_edges_can_overlap(edge, &overlapping, &empty, work)?;
        Ok(!overlapping.is_empty() && !shareable)
    }

    fn crossed(
        &mut self,
        _: &SourceSlingshot<'_>,
        vertices: [usize; 2],
        work: &mut SourceRouteSearchWork<'w, 'a, 's, 'c>,
    ) -> Result<bool, Error> {
        self.crosses_existing(vertices.map(|slot| self.ovg.vertices[slot].point), work)
    }

    fn arrowhead_penalty(
        &mut self,
        search: &SourceSlingshot<'_>,
        edge: usize,
        path: &[usize],
        work: &mut SourceRouteSearchWork<'w, 'a, 's, 'c>,
    ) -> Result<f64, Error> {
        SourceCaptionHistory {
            arena: search.arena,
            view: search.view,
            labels: &self.captions,
            turn_cost: search.turn_cost,
        }
        .slingshot(
            edge,
            path[1..path.len() - 1]
                .iter()
                .map(|&slot| self.ovg.vertices[slot].point),
            self.routes
                .iter()
                .map(|route| (route.edge, route.points.as_slice())),
            work,
        )
    }
}
