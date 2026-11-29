// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/hierarchy_fan_clearance.go.

use super::*;
use crate::{
    layout_graph::Appearance,
    layout_graph::source_views::{
        cluster_optimization::source_mul_add, route_stage::stable_source_route_sort,
    },
    ovg_seed::flat_search::SourceFanFace as Face,
};

const STAGE: &str = "RefineHierarchyFanPorts";

impl GraphArena {
    pub(in crate::layout_graph::source_views::route_stage::refine_selected) fn refine_source_hierarchy_fan(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        check_cancel(cancellation)?;
        let graph = self.view(view);
        if graph.nodes.len() > 256
            || graph.edges.len() > 256
            || graph
                .edges
                .iter()
                .map(|&edge| self.selected_route(edge).len())
                .sum::<usize>()
                > 1024
        {
            return Ok(());
        }
        self.run_optional_selected_route_stage(
            view,
            STAGE,
            cancellation,
            false,
            &[],
            Self::refine_live_fan,
        )
    }

    fn refine_live_fan(
        &mut self,
        view: ViewId,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        if !self.view(view).nodes.iter().any(|&node| {
            self.node_state[node].hierarchy.is_some()
                && self.ordered_graph.nodes[node].incident_edges.len() >= 2
        }) {
            return Ok(());
        }
        let Some(env) = FanObstacles::new(self, view, work)? else {
            return Ok(());
        };
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            if !self.automatic_hierarchy_face(node)
                || self.ordered_graph.nodes[node].incident_edges.len() < 2
            {
                continue;
            }
            for face in [Face::Top, Face::Right, Face::Bottom, Face::Left] {
                env.refine_face(self, node, face, work)?;
            }
        }
        for index in 0..self.view(view).edges.len() {
            let edge = self.view(view).edges[index];
            env.slide_straight_lane(self, edge, work)?;
        }
        Ok(())
    }

    pub(super) fn has_lane_arrow(&self, edge: usize, endpoint: usize) -> bool {
        !matches!(self.source_arrowhead_for_lane(edge, endpoint), "" | "none")
    }

    fn fan_appearance(&self, edge: usize) -> Appearance {
        let mut appearance = self
            .edge_route_metadata
            .get(&edge)
            .map_or_else(Appearance::default, |metadata| metadata.appearance.clone());
        if appearance.stroke_width.is_none() {
            appearance.stroke_width = self
                .source_edge_stroke_width(edge)
                .map(|width| width.to_string());
        }
        appearance
    }
}

#[derive(Clone, Copy)]
struct Lane {
    edge: usize,
    endpoint: usize,
    tip: Point,
    elbow: Point,
    end: Point,
    positive: bool,
    distance: f64,
}

impl FanObstacles {
    fn refine_face(
        &self,
        arena: &mut GraphArena,
        node: usize,
        face: Face,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let x_axis = transverse(face);
        let geometry = arena.selected_node_geometry(node)?;
        let mut lanes: Vec<Lane> = Vec::new();
        let mut slots = Vec::new();
        let mut marked = false;
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            work.step()?;
            let record = &arena.ordered_graph.edges[edge];
            let endpoint = usize::from(record.from != node);
            let points = arena.selected_route(edge);
            let [tip, elbow] = endpoints(points)[endpoint];
            if Face::identify(&geometry, tip, elbow) != Some(face) {
                continue;
            }
            if !arena.free_hierarchy_edge(edge) || points.len() != 3 {
                return Ok(());
            }
            let end = points[2 * (1 - endpoint)];
            let t = coordinate(tip, x_axis);
            let u = coordinate(end, x_axis);
            if u == t || coordinate(end, !x_axis) != coordinate(elbow, !x_axis) {
                return Ok(());
            }
            if let Some(first) = lanes.first()
                && (arena.source_arrowhead_for_lane(edge, endpoint)
                    != arena.source_arrowhead_for_lane(first.edge, first.endpoint)
                    || arena.fan_appearance(edge) != arena.fan_appearance(first.edge))
            {
                return Ok(());
            }
            lanes.push(Lane {
                edge,
                endpoint,
                tip,
                elbow,
                end,
                positive: u > t,
                distance: (elbow.x - tip.x).abs() + (elbow.y - tip.y).abs(),
            });
            slots.push(t);
            marked = arena.has_lane_arrow(edge, endpoint);
        }
        if lanes.len() < 2 {
            return Ok(());
        }
        sort_slots(&mut slots);
        let repeated = slots.windows(2).any(|pair| pair[0] == pair[1]);
        stable_source_route_sort(
            &mut lanes,
            |a, b| {
                if a.positive != b.positive {
                    !a.positive
                } else if a.positive {
                    a.distance > b.distance
                } else {
                    a.distance < b.distance
                }
            },
            work,
        )?;
        if lanes.windows(2).any(|pair| {
            pair[0].positive == pair[1].positive && pair[0].distance == pair[1].distance
        }) {
            return Ok(());
        }
        let original: Vec<_> = lanes
            .iter()
            .map(|lane| coordinate(lane.tip, x_axis))
            .collect();
        if !repeated && slots == original {
            return Ok(());
        }
        let body = arena.node_box(node)?.ok_or(Error::InvalidGraph)?;
        let [lo, hi] = side_span(body, x_axis);
        let pitch = if marked {
            MARKER_PITCH
        } else {
            MARKER_PITCH / 2.0
        };
        let width = (lanes.len() - 1) as f64 * pitch;
        let mut candidates = vec![slots];
        if repeated && width + MARKER_PITCH <= hi - lo {
            let start = if lanes[0].positive {
                hi - MARKER_PITCH / 2.0 - width
            } else if !lanes[lanes.len() - 1].positive {
                lo + MARKER_PITCH / 2.0
            } else {
                lo + (hi - lo - width) / 2.0
            };
            candidates.push(
                (0..lanes.len())
                    .map(|i| source_mul_add(i as f64, pitch, start))
                    .collect(),
            );
        }
        for proposed in candidates.into_iter().rev() {
            if proposed == original
                || !self.fan_strip_clear(arena, node, x_axis, &lanes, &proposed, marked, work)?
            {
                continue;
            }
            for (lane, slot) in lanes.iter().zip(proposed) {
                let mut points = arena.selected_route(lane.edge).to_vec();
                points[lane.endpoint * 2] = at_coordinate(lane.tip, x_axis, slot);
                points[1] = at_coordinate(lane.elbow, x_axis, slot);
                arena.edge_routes.insert(lane.edge, points);
            }
            break;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn fan_strip_clear(
        &self,
        arena: &GraphArena,
        node: usize,
        x_axis: bool,
        lanes: &[Lane],
        slots: &[f64],
        marked: bool,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<bool, Error> {
        let mut tangent = [f64::INFINITY, f64::NEG_INFINITY];
        let mut normal = [f64::INFINITY, f64::NEG_INFINITY];
        let mut delta = 0.0;
        let (mut before_shared, mut after_shared) = (0.0, 0.0);
        work.add((lanes.len() * lanes.len()) as u64)?;
        for (i, lane) in lanes.iter().enumerate() {
            let (t, u, v) = (
                coordinate(lane.tip, x_axis),
                coordinate(lane.end, x_axis),
                slots[i],
            );
            if lane.distance < CORNER_RADIUS
                || (u - v).abs().min((u - t).abs()) < 2.0 * CORNER_RADIUS
                || marked && lane.distance < MARKER_PITCH
            {
                return Ok(false);
            }
            for (j, other) in lanes[..i].iter().enumerate() {
                if coordinate(other.tip, x_axis) == t {
                    before_shared += other.distance.min(lane.distance);
                }
                if slots[j] == v {
                    after_shared += other.distance.min(lane.distance);
                }
            }
            if (u - v) * (u - t) <= 0.0 {
                return Ok(false);
            }
            if arena.has_lane_arrow(lane.edge, 1 - lane.endpoint)
                && (u - v).abs() < MARKER_PITCH.min((u - t).abs())
            {
                return Ok(false);
            }
            delta += (u - v).abs() - (u - t).abs();
            tangent = [tangent[0].min(t).min(v), tangent[1].max(t).max(v)];
            let (a, b) = (
                coordinate(lane.tip, !x_axis),
                coordinate(lane.elbow, !x_axis),
            );
            normal = [normal[0].min(a).min(b), normal[1].max(a).max(b)];
        }
        if delta > EPSILON || after_shared > before_shared + EPSILON {
            return Ok(false);
        }
        let padding = CORNER_RADIUS + 1.0;
        tangent[0] -= padding;
        tangent[1] += padding;
        let strip = if x_axis {
            box_from_spans(tangent, normal)
        } else {
            box_from_spans(normal, tangent)
        };
        for lane in lanes {
            if arena
                .hierarchy_marker_box(lane.edge, 1 - lane.endpoint, [lane.end, lane.elbow])
                .ok()
                .flatten()
                .is_some_and(|marker| boxes_overlap(marker, strip, 0.0))
            {
                return Ok(false);
            }
        }
        let ignore: Vec<_> = lanes.iter().map(|lane| lane.edge).collect();
        self.clear(arena, strip, node, None, &ignore, work)
    }

    fn slide_straight_lane(
        &self,
        arena: &mut GraphArena,
        edge: usize,
        work: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let record = &arena.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let [p, q] = arena.selected_route(edge) else {
            return Ok(());
        };
        if !arena.free_hierarchy_edge(edge)
            || !arena.automatic_hierarchy_face(from)
            || !arena.automatic_hierarchy_face(to)
            || !arena.has_lane_arrow(edge, 1)
            || arena.ordered_graph.nodes[to].incident_edges.len() < 2
        {
            return Ok(());
        }
        let source = arena.selected_node_geometry(from)?;
        let target = arena.selected_node_geometry(to)?;
        let Some(face) = Face::identify(&source, *p, *q) else {
            return Ok(());
        };
        if Face::identify(&target, *q, *p) != Some(face.opposite()) {
            return Ok(());
        }
        let x_axis = transverse(face);
        let [a, b] = side_span(arena.node_box(from)?.ok_or(Error::InvalidGraph)?, x_axis);
        let [c, d] = side_span(arena.node_box(to)?.ok_or(Error::InvalidGraph)?, x_axis);
        let (lo, hi) = (a.max(c), b.min(d));
        if hi - lo < MARKER_PITCH {
            return Ok(());
        }
        let mut slots = vec![lo, hi];
        let mut shared = false;
        for (node, geometry, side) in [(from, &source, face), (to, &target, face.opposite())] {
            for &other in &arena.ordered_graph.nodes[node].incident_edges {
                work.step()?;
                if other == edge {
                    continue;
                }
                let other_endpoint = usize::from(arena.ordered_graph.edges[other].from != node);
                let [a, b] = endpoints(arena.selected_route(other))[other_endpoint];
                if Face::identify(geometry, a, b) != Some(side) {
                    continue;
                }
                let coordinate = coordinate(a, x_axis);
                if coordinate > lo && coordinate < hi {
                    slots.push(coordinate);
                }
                shared |= node == to && a == *q && arena.has_lane_arrow(other, other_endpoint);
            }
        }
        if !shared {
            return Ok(());
        }
        sort_slots(&mut slots);
        for pair in slots.windows(2) {
            if pair[1] - pair[0] < 2.0 * MARKER_PITCH {
                continue;
            }
            let t = (pair[1] + pair[0]) / 2.0;
            let (a, b) = (at_coordinate(*p, x_axis, t), at_coordinate(*q, x_axis, t));
            let mut strip =
                box_from_spans([a.x.min(b.x), a.x.max(b.x)], [a.y.min(b.y), a.y.max(b.y)]);
            if x_axis {
                strip.x -= MARKER_PITCH / 2.0;
                strip.width = MARKER_PITCH;
            } else {
                strip.y -= MARKER_PITCH / 2.0;
                strip.height = MARKER_PITCH;
            }
            if self.clear(arena, strip, from, Some(to), &[edge], work)? {
                arena.edge_routes.insert(edge, vec![a, b]);
                return Ok(());
            }
        }
        Ok(())
    }
}

fn transverse(face: Face) -> bool {
    matches!(face, Face::Top | Face::Bottom)
}

fn box_from_spans(x: [f64; 2], y: [f64; 2]) -> Box {
    Box {
        x: x[0],
        y: y[0],
        width: x[1] - x[0],
        height: y[1] - y[0],
    }
}

fn sort_slots(slots: &mut [f64]) {
    slots.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
}
