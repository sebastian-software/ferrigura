// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/packing/{binpack,bounds,guard,score}.go.

use std::collections::HashMap;

use super::routed_inventory::spend;
use super::{COMPONENT_GAP, TEMPORARY_OFFSET, Tile, corners};
use crate::initialize::placement_adjacency;
use crate::layout_graph::geometry::go_min;
use crate::layout_graph::{LayoutGraph, Shape};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::routing::{LoopExtents, loops_by_host};
use crate::{EdgeGeometry, Error, Graph, Layout, NodeGeometry, Point};

mod bounds;
mod decorations;
mod frame_score;

#[cfg(test)]
mod tests;

use bounds::{BoundsError, BoundsNode, bounding_box, fixed_bounding_box};
use decorations::{Comparisons, DecorationFrame};
pub(crate) use frame_score::FrameScore;
use frame_score::Score;

const TABLE_HORIZONTAL_GAP: f64 = 120.0;

type Segment = [Point; 2];

/// Refines a flat placement by moving each disconnected component as one unit.
///
/// # Errors
/// Rejects invalid body geometry or a component count outside the bounded
/// placement search.
pub fn repack_flat_components(
    graph: &Graph,
    bodies: &mut [NodeGeometry],
    authored_order: &[usize],
) -> Result<(), Error> {
    if let Some(packed) = repack_positions(graph, bodies, authored_order, None)? {
        bodies.clone_from_slice(&packed.nodes);
    }
    Ok(())
}

/// Refines a flat placement after routing, translating each complete route
/// with its disconnected component.
///
/// # Errors
/// Rejects invalid geometry, missing or partially placed routes, or input
/// that exceeds the bounded packing search.
pub fn repack_flat_routes(
    graph: &Graph,
    layout: &mut Layout,
    authored_order: &[usize],
) -> Result<(), Error> {
    let mut by_id: HashMap<_, _> = layout
        .edges
        .iter()
        .enumerate()
        .map(|(i, edge)| (edge.id.as_str(), i))
        .collect();
    if graph.edges.len() != by_id.len() || graph.edges.len() != layout.edges.len() {
        return Err(Error::InvalidGraph);
    }
    let order = graph
        .edges
        .iter()
        .map(|edge| by_id.remove(edge.id.as_str()).ok_or(Error::InvalidGraph))
        .collect::<Result<Vec<_>, _>>()?;
    let routes = order
        .iter()
        .map(|&index| &layout.edges[index])
        .collect::<Vec<_>>();
    if routes.iter().any(|edge| {
        edge.points.len() < 2
            || edge
                .points
                .iter()
                .any(|point| !point.x.is_finite() || !point.y.is_finite())
    }) {
        return Err(Error::InvalidGraph);
    }
    let Some(packed) = repack_positions(graph, &layout.nodes, authored_order, Some(&routes))?
    else {
        return Ok(());
    };

    for (index, anchor) in order.into_iter().zip(packed.route_anchors) {
        let route = &mut layout.edges[index];
        let offset = difference(
            top_left(&packed.nodes[anchor]),
            top_left(&layout.nodes[anchor]),
        );
        for point in route.points.iter_mut().chain(route.label.iter_mut()) {
            point.x += offset.x;
            point.y += offset.y;
        }
    }
    layout.nodes = packed.nodes;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct PackFrame {
    pub index: usize,
    pub anchor: Point,
    pub size: Point,
    pub score: FrameScore,
}

pub(crate) struct PackScope<'a> {
    pub graph: &'a LayoutGraph,
    pub components: &'a [Vec<usize>],
    pub anchors: &'a [Vec<usize>],
    pub children: &'a [usize],
    pub ancestors: &'a [Vec<usize>],
    pub frame: Option<PackFrame>,
}

pub(crate) fn repack_compound_scope(
    graph: &Graph,
    bodies: &mut [NodeGeometry],
    scope: PackScope<'_>,
) -> Result<bool, Error> {
    let neighbors = placement_adjacency(graph)?;
    let by_id: HashMap<_, _> = bodies
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let edges: Vec<_> = graph
        .edges
        .iter()
        .map(|edge| [by_id[edge.source.as_str()], by_id[edge.target.as_str()]])
        .collect();
    let reserves = vec![LoopExtents::default(); bodies.len()];
    let packed = Pack {
        original: bodies,
        reserves: &reserves,
        components: scope.components,
        neighbors: &neighbors,
        edges: &edges,
        route_anchors: &[],
        routed: None,
        graph: Some(scope.graph),
        children: Some(scope.children),
        frame: scope.frame,
        anchors: scope.anchors,
        ancestors: Some(scope.ancestors),
        allow_above: true,
        allow_left: true,
    }
    .repack();
    if let Some(packed) = packed {
        bodies.clone_from_slice(&packed);
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(super) struct PackedRoutes<'a> {
    pub endpoints: &'a [[usize; 2]],
    pub paths: &'a [EdgeGeometry],
    pub anchors: &'a [usize],
    pub allow_above: bool,
    pub allow_left: bool,
}

pub(super) fn repack_routed_scope(
    nodes: &[NodeGeometry],
    scope: PackScope<'_>,
    routes: PackedRoutes<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<Option<Vec<NodeGeometry>>, Error> {
    let reserves = vec![LoopExtents::default(); nodes.len()];
    let paths: Vec<_> = routes.paths.iter().collect();
    Pack {
        original: nodes,
        reserves: &reserves,
        components: scope.components,
        neighbors: &[],
        edges: routes.endpoints,
        route_anchors: routes.anchors,
        routed: Some(&paths),
        graph: Some(scope.graph),
        children: Some(scope.children),
        frame: scope.frame,
        anchors: scope.anchors,
        ancestors: Some(scope.ancestors),
        allow_above: routes.allow_above,
        allow_left: routes.allow_left,
    }
    .repack_guarded(work)
}

struct Repacked {
    nodes: Vec<NodeGeometry>,
    route_anchors: Vec<usize>,
}

fn repack_positions(
    graph: &Graph,
    bodies: &[NodeGeometry],
    authored_order: &[usize],
    routed: Option<&[&EdgeGeometry]>,
) -> Result<Option<Repacked>, Error> {
    if graph.nodes.len() > crate::MAX_NODES || graph.edges.len() > crate::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if graph.nodes.iter().any(|node| {
        node.parent_id.is_some()
            || node.is_group
            || crate::layout_graph::Shape::parse(node).is_err()
    }) {
        return Err(Error::UnsupportedGraph);
    }
    if graph.nodes.len() != bodies.len()
        || graph.nodes.iter().zip(bodies).any(|(source, body)| {
            source.id != body.id
                || !body.x.is_finite()
                || !body.y.is_finite()
                || !crate::valid_dimension(body.width)
                || !crate::valid_dimension(body.height)
        })
    {
        return Err(Error::InvalidGraph);
    }
    crate::sizeless::order_ranks(bodies.len(), authored_order)?;
    let adjacency = placement_adjacency(graph)?;
    let mut components = Vec::new();
    let mut seen = vec![false; bodies.len()];
    for &node in authored_order {
        if seen[node] {
            continue;
        }
        let mut queue = vec![node];
        seen[node] = true;
        let mut next = 0;
        while let Some(&index) = queue.get(next) {
            for adjacent in &adjacency[index] {
                if !seen[adjacent.node] {
                    seen[adjacent.node] = true;
                    queue.push(adjacent.node);
                }
            }
            next += 1;
        }
        components.push(queue);
    }
    if components.len() < 2 {
        return Ok(None);
    }
    let loop_edges = loops_by_host(graph);
    let reserves = bodies
        .iter()
        .map(|body| {
            loop_edges
                .get(body.id.as_str())
                .map_or_else(LoopExtents::default, |group| group.extents(body))
        })
        .collect::<Vec<_>>();
    let indices: HashMap<_, _> = bodies
        .iter()
        .enumerate()
        .map(|(index, body)| (body.id.as_str(), index))
        .collect();
    let edges = graph
        .edges
        .iter()
        .map(|edge| [indices[edge.source.as_str()], indices[edge.target.as_str()]])
        .collect::<Vec<_>>();
    let mut ranks = vec![0; bodies.len()];
    for (rank, &node) in components.iter().flatten().enumerate() {
        ranks[node] = rank;
    }
    let route_anchors = edges
        .iter()
        .map(|&[a, b]| if ranks[a] <= ranks[b] { a } else { b })
        .collect::<Vec<_>>();
    let packed = Pack {
        original: bodies,
        reserves: &reserves,
        components: &components,
        neighbors: &adjacency,
        edges: &edges,
        route_anchors: &route_anchors,
        routed,
        graph: None,
        children: None,
        frame: None,
        anchors: &[],
        ancestors: None,
        allow_above: true,
        allow_left: true,
    }
    .repack();
    Ok(packed.map(|nodes| Repacked {
        nodes,
        route_anchors,
    }))
}

struct Pack<'a> {
    original: &'a [NodeGeometry],
    reserves: &'a [LoopExtents],
    components: &'a [Vec<usize>],
    neighbors: &'a [Vec<crate::initialize::Neighbor>],
    edges: &'a [[usize; 2]],
    route_anchors: &'a [usize],
    routed: Option<&'a [&'a EdgeGeometry]>,
    graph: Option<&'a LayoutGraph>,
    children: Option<&'a [usize]>,
    frame: Option<PackFrame>,
    anchors: &'a [Vec<usize>],
    ancestors: Option<&'a [Vec<usize>]>,
    allow_above: bool,
    allow_left: bool,
}

impl Pack<'_> {
    fn repack(&self) -> Option<Vec<NodeGeometry>> {
        let mut work = WorkGuard::new(Cancellation::None, "BinPack", i64::MAX).ok()?;
        self.repack_guarded(&mut work).ok().flatten()
    }

    fn repack_guarded(&self, work: &mut WorkGuard<'_>) -> Result<Option<Vec<NodeGeometry>>, Error> {
        let Some(first_group) = self.components.first() else {
            return Ok(None);
        };
        spend(work, self.original.len())?;
        let (first, _) = self.bounds(self.original, first_group);
        let start = self.frame.map_or(first, |frame| frame.anchor);
        let whole: Vec<_> = self.components.iter().flatten().copied().collect();
        let score_nodes = self.children.unwrap_or(&whole);
        let decoration_frame = if let Some(graph) = self.graph {
            DecorationFrame::new(
                graph,
                self.frame.map(|frame| frame.index),
                score_nodes,
                self.original,
                work,
            )?
        } else {
            None
        };
        let all_decorations = decoration_frame.as_ref().map(DecorationFrame::all);
        let baseline = self.score(self.original, score_nodes, all_decorations, work)?;
        let mut nodes = self.original.to_vec();
        shift(
            &mut nodes,
            &whole,
            Point {
                x: TEMPORARY_OFFSET,
                y: TEMPORARY_OFFSET,
            },
        );
        let mut groups = self.anchors.to_vec();
        let mut next = 0;
        if groups.is_empty() {
            let (trial_start, _) = self.bounds(&nodes, &self.components[0]);
            shift(
                &mut nodes,
                &self.components[0],
                difference(start, trial_start),
            );
            groups.push(self.components[0].clone());
            next = 1;
        }
        let mut packed = groups.iter().flatten().copied().collect::<Vec<_>>();
        let mut used = Vec::new();
        self.charge_segment_scan(work, packed.len())?;
        let mut segments = self.packed_segments(
            &nodes,
            &packed,
            self.smallest_extents(&nodes, &self.components[next..], work)?,
        );
        for index in next..self.components.len() {
            let moving = &self.components[index];
            let (trial_start, trial_end) = self.bounds(&nodes, moving);
            let extents = difference(trial_end, trial_start);
            let points = self.candidates(&nodes, &groups, moving, &used, [start, extents], work)?;
            let gaps = self.smallest_extents(&nodes, &groups, work)?;
            let mut together = packed.clone();
            together.extend_from_slice(moving);
            if self.children.is_some() {
                together.retain(|node| score_nodes.contains(node));
            }
            let decoration_groups = decoration_frame
                .as_ref()
                .map(|frame| frame.trial(&packed, moving, &nodes, work))
                .transpose()?;
            let candidate_decorations = decoration_groups
                .as_ref()
                .map(|[stationary, translated]| stationary.between(Some(translated)));
            let pending = moving
                .iter()
                .map(|&node| top_left(&nodes[node]))
                .collect::<Vec<_>>();
            let mut best = None;
            let mut score = Score::WORST;
            for point in points {
                self.charge_segment_scan(work, moving.len())?;
                spend(work, 1 + moving.len().saturating_mul(packed.len()))?;
                let translation = difference(point, trial_start);
                shift(&mut nodes, moving, translation);
                let expands_frame = self.frame.is_some_and(|frame| {
                    let (min, max) = self.bounds(&nodes, &together);
                    max.x - min.x > frame.size.x || max.y - min.y > frame.size.y
                });
                let collides = expands_frame
                    || self.overlaps(&nodes, moving, &packed)
                    || self.blocks_routes(&nodes, moving, &groups, &segments, gaps, work)?;
                if !collides {
                    let candidate_score =
                        self.score(&nodes, &together, candidate_decorations, work)?;
                    if candidate_score.usable() && candidate_score < score {
                        best = Some(point);
                        score = candidate_score;
                    }
                }
                for (&node, position) in moving.iter().zip(&pending) {
                    nodes[node].x = position.x;
                    nodes[node].y = position.y;
                }
            }
            let Some(best) = best else {
                return Ok(None);
            };
            shift(&mut nodes, moving, difference(best, trial_start));
            used.push(best);
            packed.extend_from_slice(moving);
            groups.push(moving.clone());
            let future = self.smallest_extents(&nodes, &self.components[index + 1..], work)?;
            self.charge_segment_scan(work, moving.len())?;
            segments.extend(self.packed_segments(&nodes, moving, future));
        }
        let packed_score = self.score(&nodes, score_nodes, all_decorations, work)?;
        Ok((packed_score <= baseline).then_some(nodes))
    }

    fn charge_segment_scan(&self, work: &mut WorkGuard<'_>, nodes: usize) -> Result<(), Error> {
        let points = self
            .routed
            .map_or(0, |paths| paths.iter().map(|path| path.points.len()).sum());
        spend(
            work,
            1 + self.edges.len().saturating_mul(1 + 2 * nodes) + points,
        )
    }

    fn candidates(
        &self,
        nodes: &[NodeGeometry],
        packed: &[Vec<usize>],
        moving: &[usize],
        used: &[Point],
        [start, size]: [Point; 2],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<Point>, Error> {
        let mut points = vec![start];
        let mut left = f64::INFINITY;
        let mut top = f64::INFINITY;
        for group in packed {
            spend(work, 1 + group.len())?;
            let (minimum, _) = self.bounds(nodes, group);
            left = left.min(minimum.x);
            top = top.min(minimum.y);
            for point in self.placement_candidates(nodes, group, work)? {
                spend(work, 1)?;
                if !used.contains(&point) && !points.contains(&point) {
                    points.push(point);
                }
            }
        }

        spend(work, moving.len())?;
        let original = moving
            .iter()
            .map(|&node| top_left(&self.original[node]))
            .filter(|point| !points.contains(point))
            .collect::<Vec<_>>();
        let above = top - size.y - COMPONENT_GAP;
        let before = left - size.x - COMPONENT_GAP;
        if self.allow_above {
            points.push(Point { x: left, y: above });
        }
        if self.allow_left {
            points.push(Point { x: before, y: top });
        }
        if self.allow_above && self.allow_left {
            points.push(Point {
                x: before,
                y: above,
            });
        }
        points.extend(original);
        Ok(points)
    }

    fn placement_candidates(
        &self,
        nodes: &[NodeGeometry],
        group: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<Point>, Error> {
        let mut in_scope = Vec::new();
        let mut points = Vec::new();
        for &index in group {
            spend(work, 1)?;
            if self
                .children
                .is_some_and(|children| !children.contains(&index))
            {
                continue;
            }
            in_scope.push(index);
            let body = &nodes[index];
            let gap = if self
                .graph
                .is_some_and(|graph| graph.nodes[index].shape == Shape::Table)
            {
                TABLE_HORIZONTAL_GAP
            } else {
                COMPONENT_GAP
            };
            let mut blocked = [false; 3];
            if self.routed.is_none() {
                for neighbor in &self.neighbors[index] {
                    spend(work, 1)?;
                    match side(body, &nodes[neighbor.node]) {
                        (1, 0) => blocked[0] = true,
                        (0, 1) => blocked[1] = true,
                        (1, 1) => blocked[2] = true,
                        _ => {}
                    }
                    if blocked == [true; 3] {
                        break;
                    }
                }
            }
            let right = body.x + body.width + gap;
            let bottom = body.y + body.height;
            for (is_blocked, point) in blocked.into_iter().zip([
                Point {
                    x: right,
                    y: body.y,
                },
                Point {
                    x: body.x,
                    y: bottom + COMPONENT_GAP,
                },
                Point {
                    x: right,
                    y: bottom,
                },
            ]) {
                if !is_blocked {
                    points.push(point);
                }
            }
        }
        if !in_scope.is_empty() {
            let (min, max) = self.candidate_bounds(nodes, &in_scope, work)?;
            points.extend(corners(min, max));
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(points)
    }

    fn candidate_bounds(
        &self,
        nodes: &[NodeGeometry],
        in_scope: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<(Point, Point), Error> {
        fixed_bounding_box(in_scope, |index| self.bounds_node(nodes, index), work)
            .map_err(BoundsError::into_layout_error)
    }

    fn packed_segments(
        &self,
        nodes: &[NodeGeometry],
        indices: &[usize],
        gaps: Point,
    ) -> Vec<Segment> {
        let Some(routes) = self.routed else {
            let scoped: Vec<_>;
            let indices = if let Some(frame) = self.frame {
                let ancestors = self.ancestors.expect("compound scope has ancestry");
                scoped = indices
                    .iter()
                    .copied()
                    .filter(|&index| ancestors[index].contains(&frame.index))
                    .collect();
                &scoped
            } else {
                indices
            };
            return self.estimate_routes(nodes, indices, gaps);
        };
        let mut segments = Vec::new();
        for (index, (&[source, target], route)) in self.edges.iter().zip(routes).enumerate() {
            let inside = |node: usize| {
                self.frame.is_none_or(|frame| {
                    self.ancestors
                        .is_some_and(|all| all[node].contains(&frame.index))
                }) && indices.contains(&node)
            };
            let [from_here, to_here] = [inside(source), inside(target)];
            let included = if self.frame.is_some() {
                from_here || to_here
            } else {
                from_here && to_here
            };
            if !included {
                continue;
            }
            // Go shifts an edge using the first incident node in the component
            // walk. Computing the subtraction there preserves its rounding.
            let anchor = self.route_anchors[index];
            let offset = difference(top_left(&nodes[anchor]), top_left(&self.original[anchor]));
            let shifted = |point: Point| Point {
                x: point.x + offset.x,
                y: point.y + offset.y,
            };
            for points in route.points.windows(2) {
                let start = shifted(points[0]);
                let end = shifted(points[1]);
                if start.x == end.x || start.y == end.y {
                    segments.push([start, end]);
                }
            }
        }
        segments
    }

    fn estimate_routes(
        &self,
        nodes: &[NodeGeometry],
        indices: &[usize],
        gaps: Point,
    ) -> Vec<Segment> {
        let mut routes = Vec::new();
        for &[source, target] in self.edges {
            let included = [source, target].map(|node| indices.contains(&node));
            if !included.into_iter().any(|present| present)
                || self.ancestors.is_none() && !included.into_iter().all(|present| present)
            {
                continue;
            }
            let first = &nodes[source];
            let second = &nodes[target];
            let from = center(first);
            let to = center(second);
            match side(first, second) {
                (0, 0) => {}
                (0, _) if (from.y - to.y).abs() > gaps.y => routes.push([from, to]),
                (_, 0) if (from.x - to.x).abs() > gaps.x => routes.push([from, to]),
                (x, y) if x != 0 && y != 0 => {
                    let a = Point { x: from.x, y: to.y };
                    let b = Point { x: to.x, y: from.y };
                    let mid_x = ((from.x + to.x) / 2.0).round();
                    let mid_y = ((from.y + to.y) / 2.0).round();
                    routes.extend([
                        [from, a],
                        [a, to],
                        [from, b],
                        [b, to],
                        [
                            Point {
                                x: mid_x,
                                y: from.y,
                            },
                            Point { x: mid_x, y: to.y },
                        ],
                        [
                            Point {
                                x: from.x,
                                y: mid_y,
                            },
                            Point { x: to.x, y: mid_y },
                        ],
                    ]);
                }
                _ => {}
            }
        }
        routes
    }

    fn overlaps(&self, nodes: &[NodeGeometry], first: &[usize], second: &[usize]) -> bool {
        first.iter().any(|&a| {
            let body = &nodes[a];
            let tile = as_tile(body);
            second.iter().any(|&b| {
                if self
                    .ancestors
                    .is_some_and(|ancestors| ancestors[a].contains(&b) || ancestors[b].contains(&a))
                {
                    return false;
                }
                let other = &nodes[b];
                let gap = COMPONENT_GAP
                    + self.reserves[a].clearance(self.reserves[b], body, tile.top_left, other);
                tile.overlaps(as_tile(other), gap)
            })
        })
    }

    fn bounds(&self, nodes: &[NodeGeometry], indices: &[usize]) -> (Point, Point) {
        let mut unbounded = WorkGuard::new(Cancellation::None, "BinPack bounds", i64::MAX)
            .expect("an uncancelled, positive budget");
        bounding_box(
            indices,
            |index| self.bounds_node(nodes, index),
            &mut unbounded,
        )
        .expect("packing has placed every admitted node")
    }

    fn fixed_bounds(&self, nodes: &[NodeGeometry], indices: &[usize]) -> (Point, Point) {
        if self.graph.is_none() {
            return self.bounds(nodes, indices);
        }
        let mut unbounded = WorkGuard::new(Cancellation::None, "BinPack bounds", i64::MAX)
            .expect("an uncancelled, positive budget");
        fixed_bounding_box(
            indices,
            |index| self.bounds_node(nodes, index),
            &mut unbounded,
        )
        .expect("packing has validated ownership and placed every admitted node")
    }

    fn bounds_node(&self, nodes: &[NodeGeometry], index: usize) -> Option<BoundsNode> {
        let body = nodes.get(index)?;
        let mut node = BoundsNode {
            top_left: Some(Point {
                x: body.x,
                y: body.y,
            }),
            width: body.width,
            height: body.height,
            shape: Shape::Square,
            owner: None,
            fixed_origin: None,
            loop_extents: self.reserves[index],
            label_size: None,
            decoration: Default::default(),
            only_child: false,
        };
        if let Some(graph) = self.graph {
            let source = graph.nodes.get(index)?;
            node.owner = source.parent;
            node.fixed_origin = source.fixed_origin(body);
            node.shape = source.shape;
            node.decoration = source.packing_decoration;
            node.label_size = source.label.as_ref().map(|label| Point {
                x: label.width,
                y: label.height,
            });
            if node.decoration.icon_position_fixed {
                node.only_child = source
                    .parent
                    .map_or(&graph.roots, |parent| &graph.nodes[parent].children)
                    .len()
                    == 1;
            }
        }
        Some(node)
    }

    fn score(
        &self,
        nodes: &[NodeGeometry],
        indices: &[usize],
        decorations: Option<Comparisons<'_>>,
        work: &mut WorkGuard<'_>,
    ) -> Result<Score, Error> {
        let (start, end) = self.fixed_bounds(nodes, indices);
        let frame = self.frame.map_or(FrameScore::Plain, |frame| frame.score);
        let mut score = frame.score(end.x - start.x, end.y - start.y);
        if let Some(decorations) = decorations {
            [score.decoration_body_overlaps, score.decoration_pairs] =
                decorations.counts(nodes, work)?;
            work.finish().map_err(WorkError::into_layout_error)?;
        }
        Ok(score)
    }

    fn smallest_extents(
        &self,
        nodes: &[NodeGeometry],
        groups: &[Vec<usize>],
        work: &mut WorkGuard<'_>,
    ) -> Result<Point, Error> {
        let mut smallest = Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        for group in groups {
            work.step().map_err(WorkError::into_layout_error)?;
            let (start, end) = bounding_box(group, |index| self.bounds_node(nodes, index), work)
                .map_err(BoundsError::into_layout_error)?;
            smallest.x = go_min(smallest.x, end.x - start.x);
            smallest.y = go_min(smallest.y, end.y - start.y);
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(smallest)
    }

    fn blocks_routes(
        &self,
        nodes: &[NodeGeometry],
        moving: &[usize],
        packed: &[Vec<usize>],
        packed_segments: &[Segment],
        gaps: Point,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let estimated = self.estimate_routes(nodes, moving, gaps);
        for group in packed {
            work.step().map_err(WorkError::into_layout_error)?;
            if blocks_segments(nodes, group, &estimated, work)? {
                work.finish().map_err(WorkError::into_layout_error)?;
                return Ok(true);
            }
        }
        let blocks_packed = blocks_segments(nodes, moving, packed_segments, work)?;
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(blocks_packed)
    }
}

fn shift(nodes: &mut [NodeGeometry], indices: &[usize], delta: Point) {
    for &index in indices {
        nodes[index].x += delta.x;
        nodes[index].y += delta.y;
    }
}

fn side(first: &NodeGeometry, second: &NodeGeometry) -> (i32, i32) {
    (
        i32::from(first.x + first.width < second.x) - i32::from(second.x + second.width < first.x),
        i32::from(first.y + first.height < second.y)
            - i32::from(second.y + second.height < first.y),
    )
}

fn difference(first: Point, second: Point) -> Point {
    Point {
        x: first.x - second.x,
        y: first.y - second.y,
    }
}

fn center(node: &NodeGeometry) -> Point {
    Point {
        x: node.x + node.width / 2.0,
        y: node.y + node.height / 2.0,
    }
}

fn top_left(node: &NodeGeometry) -> Point {
    Point {
        x: node.x,
        y: node.y,
    }
}

fn as_tile(node: &NodeGeometry) -> Tile {
    Tile {
        top_left: top_left(node),
        width: node.width,
        height: node.height,
    }
}

fn blocks_segments(
    nodes: &[NodeGeometry],
    indices: &[usize],
    routes: &[Segment],
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    for &index in indices {
        work.step().map_err(WorkError::into_layout_error)?;
        let body = &nodes[index];
        let l = body.x - COMPONENT_GAP;
        let r = body.x + body.width + COMPONENT_GAP;
        let t = body.y - COMPONENT_GAP;
        let b = body.y + body.height + COMPONENT_GAP;
        let tl = Point { x: l, y: t };
        let tr = Point { x: r, y: t };
        let bl = Point { x: l, y: b };
        let br = Point { x: r, y: b };
        let sides = [[tl, tr], [tr, br], [br, bl], [bl, tl]];
        let contains = |point: Point| l <= point.x && point.x <= r && t <= point.y && point.y <= b;
        for &route in routes {
            work.step().map_err(WorkError::into_layout_error)?;
            if route.into_iter().any(contains) || sides.iter().any(|&side| intersects(side, route))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn intersects([a, b]: Segment, [c, d]: Segment) -> bool {
    let orient =
        |a: Point, b: Point, c: Point| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let [c_side, d_side, a_side, b_side] = [
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    ];
    if [c_side, d_side, a_side, b_side] == [0.0; 4] {
        let overlap = |a: f64, b: f64, c: f64, d: f64| a.min(b) <= c.max(d) && c.min(d) <= a.max(b);
        return overlap(a.x, b.x, c.x, d.x) && overlap(a.y, b.y, c.y, d.y);
    }
    let straddles =
        |first: f64, second: f64| first == 0.0 || second == 0.0 || (first < 0.0) != (second < 0.0);
    straddles(c_side, d_side) && straddles(a_side, b_side)
}
