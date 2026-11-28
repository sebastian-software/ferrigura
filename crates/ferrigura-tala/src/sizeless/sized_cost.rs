// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placementcost/{edge_length,geometry,flow_continuity}.go
// and internal/layoutgraph/{graph,node}.go.

use std::collections::HashMap;

use super::{FrameAbduction, HerdFence, Work, order_ranks, preferred_direction};
use crate::layout_graph::HerdSide;
use crate::{Error, Graph, NodeGeometry, Point};

pub(crate) mod clusters;
mod frames;
mod symmetry;

use frames::FrameCosts;
pub use frames::FrameDescendant;

#[cfg(test)]
mod tests;

const CONNECTED_NODE_GAP: f64 = 60.0;
const TURN_PENALTY_MULTIPLIER: f64 = 0.125;
const DIRECTION_DELTA_FACTOR: f64 = 0.25;
const SIDE_EDGE_SPACING: f64 = 40.0;

#[derive(Clone, Copy)]
pub(super) struct IncidentEdge {
    index: usize,
    neighbor: usize,
    directed: bool,
    outgoing: bool,
    labeled: bool,
}

pub(super) struct EdgeCost {
    adjacency: Vec<Vec<IncidentEdge>>,
    direction: Option<i32>,
    directions: Vec<Option<i32>>,
    cell_size: f64,
    turn_cost: f64,
    max_edge_length: f64,
    obstacle_order: Vec<usize>,
    nears: Vec<Vec<usize>>,
    common_uncles: Vec<Vec<usize>>,
    herds: Vec<Option<HerdSide>>,
    herd_fences: [f64; 4],
    fixed_herds: Vec<Option<HerdFence>>,
    frames: Option<FrameCosts>,
    clusters: Vec<Option<clusters::ClusterLink>>,
}

impl EdgeCost {
    pub(super) fn new(
        graph: &Graph,
        nodes: &[NodeGeometry],
        cell_size: f64,
        obstacle_order: &[usize],
    ) -> Result<Self, Error> {
        order_ranks(nodes.len(), obstacle_order)?;
        let indices: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let mut adjacency = vec![Vec::new(); nodes.len()];
        let mut maximum_length = CONNECTED_NODE_GAP;
        for (index, edge) in graph.edges.iter().enumerate() {
            let from = *indices
                .get(edge.source.as_str())
                .ok_or(Error::InvalidGraph)?;
            let to = *indices
                .get(edge.target.as_str())
                .ok_or(Error::InvalidGraph)?;
            let directed = edge.source_arrow != edge.target_arrow;
            let reversed = directed && edge.source_arrow;
            let labeled = !edge.label.is_empty();
            adjacency[from].push(IncidentEdge {
                index,
                neighbor: to,
                directed,
                outgoing: !reversed,
                labeled,
            });
            if from != to {
                adjacency[to].push(IncidentEdge {
                    index,
                    neighbor: from,
                    directed,
                    outgoing: reversed,
                    labeled,
                });
            }
            maximum_length = maximum_length
                .max(Bounds::from(&nodes[from]).distance_to(Bounds::from(&nodes[to])));
        }
        let count = u32::try_from(graph.edges.len()).map_err(|_| Error::WorkLimit)?;
        // The sized phase caches this using the boxes immediately after transition and halves it.
        let turn_cost = TURN_PENALTY_MULTIPLIER * f64::from(count) * maximum_length / 2.0;
        Ok(Self {
            adjacency,
            direction: preferred_direction(graph)?,
            directions: Vec::new(),
            cell_size,
            turn_cost,
            max_edge_length: maximum_length,
            obstacle_order: obstacle_order.to_vec(),
            nears: Vec::new(),
            common_uncles: Vec::new(),
            herds: Vec::new(),
            herd_fences: [0.0; 4],
            fixed_herds: Vec::new(),
            frames: None,
            clusters: Vec::new(),
        })
    }

    pub(super) fn set_positioned_compound(
        &mut self,
        ids: &[i64],
        parents: &[Option<usize>],
        authored: &[usize],
        directions: Vec<Option<i32>>,
    ) -> Result<(), Error> {
        self.frames = Some(FrameCosts::positioned(
            &self.adjacency,
            authored,
            ids,
            parents,
        )?);
        self.directions = directions;
        Ok(())
    }

    pub(super) fn set_common_uncles(&mut self, groups: Vec<Vec<usize>>) {
        self.common_uncles = groups;
    }

    pub(super) fn set_global_proximity(
        &mut self,
        nears: Vec<Vec<usize>>,
        fences: Vec<Option<HerdFence>>,
    ) {
        self.nears = nears;
        self.fixed_herds = fences;
    }

    pub(super) fn herd_fence(&self, node: usize) -> Option<HerdFence> {
        if let Some(herd) = self.fixed_herds.get(node) {
            return *herd;
        }
        let side = self.herds.get(node).copied().flatten()?;
        let coordinate = self.herd_fences[match side {
            HerdSide::Top => 0,
            HerdSide::Right => 1,
            HerdSide::Bottom => 2,
            HerdSide::Left => 3,
        }];
        Some(HerdFence { side, coordinate })
    }

    pub(super) fn set_frames(
        &mut self,
        frame_ids: &[i64],
        descendants: &[FrameDescendant],
        abductions: &[FrameAbduction],
    ) -> Result<(), Error> {
        self.frames = Some(FrameCosts::new(
            &self.adjacency,
            &self.obstacle_order,
            frame_ids,
            descendants,
            abductions,
        )?);
        Ok(())
    }

    pub(super) fn set_proximity(
        &mut self,
        nears: Vec<Vec<usize>>,
        herds: Vec<Option<HerdSide>>,
        nodes: &[NodeGeometry],
    ) {
        self.nears = nears;
        self.herds = herds;
        if self.herds.iter().all(Option::is_none) {
            self.herds.clear();
        }
        self.sync_herd_fences(nodes);
    }

    pub(super) fn sync_herd_fences(&mut self, nodes: &[NodeGeometry]) {
        if self.herds.is_empty() {
            return;
        }
        let [mut top, mut right, mut bottom, mut left] = [
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
        ];
        for node in nodes {
            top = top.min(node.y);
            right = right.max((node.x + node.width).round());
            bottom = bottom.max((node.y + node.height).round());
            left = left.min(node.x);
        }
        self.herd_fences = [top, right, bottom, left];
    }

    pub(super) fn nears(&self, node: usize) -> &[usize] {
        self.nears.get(node).map_or(&[], Vec::as_slice)
    }

    pub(super) fn has_herd(&self, node: usize) -> bool {
        self.herds.get(node).is_some_and(Option::is_some)
    }

    pub(super) fn set_clusters(&mut self, clusters: &[Option<clusters::ClusterLink>]) {
        self.clusters = clusters.to_vec();
    }

    pub(super) fn order_incidence(&mut self, order: &[Vec<usize>]) -> Result<(), Error> {
        if order.len() != self.adjacency.len() {
            return Err(Error::InvalidGraph);
        }
        let mut by_edge = HashMap::new();
        for (incident, order) in self.adjacency.iter_mut().zip(order) {
            if order.len() != incident.len() {
                return Err(Error::InvalidGraph);
            }
            by_edge.extend(incident.drain(..).map(|edge| (edge.index, edge)));
            for edge in order {
                incident.push(by_edge.remove(edge).ok_or(Error::InvalidGraph)?);
            }
        }
        Ok(())
    }

    pub(super) fn neighbors(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        self.adjacency[node].iter().map(|edge| edge.neighbor)
    }

    pub(super) fn optimization_neighbors(
        &self,
        nodes: &[NodeGeometry],
        node: usize,
    ) -> Option<(Vec<NodeGeometry>, Vec<NodeGeometry>)> {
        let incident = &self.adjacency[node];
        if !incident
            .iter()
            .any(|edge| self.clusters.get(edge.index).is_some_and(Option::is_some))
        {
            return None;
        }
        let mut neighbors = Vec::with_capacity(incident.len());
        let mut protruding = Vec::new();
        for edge in incident {
            match self.clusters.get(edge.index).copied().flatten() {
                Some(link) if link.vessel == node => {
                    protruding.push(link.member_geometry(&nodes[node]));
                    neighbors.push(nodes[edge.neighbor].clone());
                }
                Some(link) => neighbors.push(link.member_geometry(&nodes[edge.neighbor])),
                None => neighbors.push(nodes[edge.neighbor].clone()),
            }
        }
        Some((neighbors, protruding))
    }

    pub(super) fn suppress_spokes(&mut self, node: usize, spokes: &[usize]) -> Vec<IncidentEdge> {
        let originals = std::mem::take(&mut self.adjacency[node]);
        self.adjacency[node].extend(
            originals
                .iter()
                .copied()
                .filter(|edge| !spokes.contains(&edge.neighbor)),
        );
        originals
    }

    pub(super) fn restore_incident_edges(&mut self, node: usize, edges: Vec<IncidentEdge>) {
        self.adjacency[node] = edges;
    }

    pub(super) fn restore_full_turn_cost(&mut self) {
        self.turn_cost *= 2.0;
    }

    pub(super) fn turn_cost(&self) -> f64 {
        self.turn_cost
    }

    pub(super) fn max_edge_length(&self) -> f64 {
        self.max_edge_length
    }

    pub(super) fn score(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.score_with_direction(node, nodes, work, true)
    }

    pub(super) fn score_with_direction(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
        penalize_direction: bool,
    ) -> Result<f64, Error> {
        let incident = &self.adjacency[node];
        work.add(incident.len().saturating_mul(nodes.len() + incident.len()))?;
        let node_bounds = Bounds::from(&nodes[node]);
        let mut labeled_counts: HashMap<_, (u32, u32)> = HashMap::new();
        let mut repeated_label_neighbor = None;
        for (slot, edge) in incident.iter().enumerate() {
            if !edge.labeled
                || edge.neighbor == node
                || self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| frames.connection(node, slot).rebound())
            {
                continue;
            }
            let (count, outgoing_count) = labeled_counts.entry(edge.neighbor).or_default();
            *count += 1;
            *outgoing_count += u32::from(edge.outgoing);
            if *count > 2 {
                repeated_label_neighbor = Some(edge.neighbor);
            }
        }
        let direction = self.directions.get(node).copied().unwrap_or(self.direction);
        let (desired, direction_factor) = match (direction, repeated_label_neighbor) {
            (Some(direction), _) => (direction, 6.0),
            (None, Some(neighbor)) => {
                let (count, outgoing) = labeled_counts[&neighbor];
                (if outgoing > count / 2 { -2 } else { 2 }, 10.0)
            }
            (None, None) => (3, 0.3),
        };
        let mut total = 0.0;
        for (slot, &edge) in incident.iter().enumerate() {
            let peer_bounds = Bounds::from(&nodes[edge.neighbor]);
            let connected = self
                .frames
                .as_ref()
                .map(|frames| frames.connection(node, slot));
            let (bounds, adjacent) =
                connected.map_or((node_bounds, peer_bounds), |edge| edge.bounds(nodes));
            let cluster = self.clusters.get(edge.index).copied().flatten();
            let scored = cluster.map(|link| link.endpoints(node, bounds, adjacent));
            let Some(relative) = scored.map_or_else(
                || bounds.direction_relative_to(adjacent),
                |[first, second]| first.direction_relative_to(second),
            ) else {
                continue;
            };
            let obstacles = || {
                let ordinary = connected.is_none();
                self.obstacle_order
                    .iter()
                    .copied()
                    .filter(move |&index| ordinary && index != node && index != edge.neighbor)
                    .map(|index| Bounds::from(&nodes[index]))
                    .chain(connected.into_iter().flat_map(|edge| edge.obstacles(nodes)))
            };
            let mut distance;
            if let Some(cluster) = cluster {
                // Measure from the whole vessel so the optimizer won't bounce
                // between members, including the source center-alignment term.
                distance = bounds.placement_distance(adjacent);
                distance +=
                    cluster.penalty(node, [bounds, adjacent], relative, nodes, self.turn_cost);
                let [first, second] = scored.expect("cluster endpoints are available");
                let [start, end] = clusters::route_segment(first, second, relative);
                if obstacles().any(|obstacle| obstacle.blocks(start, end)) {
                    distance += 2.0 * self.turn_cost;
                }
            } else if relative.abs() % 2 == 1 {
                let a = bounds.center();
                let b = adjacent.center();
                let corner_a = Point { x: a.x, y: b.y };
                let corner_b = Point { x: b.x, y: a.y };
                distance = bounds.distance_to(Bounds::point(corner_a))
                    + adjacent.distance_to(Bounds::point(corner_a))
                    + self.turn_cost;
                let mut blocked_a = false;
                let mut blocked_b = false;
                for obstacle in obstacles() {
                    blocked_a |= obstacle.blocks(a, corner_a) || obstacle.blocks(b, corner_a);
                    blocked_b |= obstacle.blocks(a, corner_b) || obstacle.blocks(b, corner_b);
                    if blocked_a && blocked_b {
                        distance += self.turn_cost;
                        break;
                    }
                }
            } else {
                let horizontal = relative.abs() == 2;
                let a = if horizontal {
                    bounds.transposed()
                } else {
                    bounds
                };
                let b = if horizontal {
                    adjacent.transposed()
                } else {
                    adjacent
                };
                let (upper, lower) = if a.top < b.top { (a, b) } else { (b, a) };
                let blocked_turns = orthogonal_detour_turns(
                    upper,
                    lower,
                    obstacles().map(|obstacle| {
                        if horizontal {
                            obstacle.transposed()
                        } else {
                            obstacle
                        }
                    }),
                );
                distance = bounds.placement_distance(adjacent);
                distance += self.turn_cost * f64::from(blocked_turns);
            }
            if self
                .frames
                .as_ref()
                .is_some_and(|frames| frames.sibling_frames(node, edge.neighbor))
            {
                let unaligned = |start_a: f64, end_a: f64, start_b: f64, end_b: f64| {
                    let a = end_a - start_a;
                    let b = end_b - start_b;
                    a.min(b) > a.max(b) * 0.75 && start_a != start_b && end_a != end_b
                };
                if unaligned(
                    node_bounds.left,
                    node_bounds.right,
                    peer_bounds.left,
                    peer_bounds.right,
                ) || unaligned(
                    node_bounds.top,
                    node_bounds.bottom,
                    peer_bounds.top,
                    peer_bounds.bottom,
                ) {
                    distance += self.turn_cost;
                }
            }
            if penalize_direction && (edge.directed || direction.is_some()) {
                let relative = if cluster.is_some() {
                    clusters::coalesce_direction(relative, edge.outgoing, desired)
                } else {
                    relative
                };
                let compass = if edge.outgoing {
                    opposite(relative)
                } else {
                    relative
                };
                let mut delta = f64::from(((compass - desired + 12).rem_euclid(8) - 4).abs());
                if !edge.directed {
                    let axis = (compass + 4).rem_euclid(4) - (desired + 4).rem_euclid(4);
                    delta = 0.1 * delta + 0.9 * f64::from(if axis == 3 { 1 } else { axis.abs() });
                }
                distance += direction_factor * delta * self.cell_size * DIRECTION_DELTA_FACTOR;
            }
            if edge.labeled
                && (!penalize_direction || desired.rem_euclid(4) != 0)
                && relative.abs() != 2
            {
                let count = labeled_counts
                    .get(&edge.neighbor)
                    .map_or(0, |(count, _)| *count);
                if count > 2 {
                    distance += f64::from(count) * self.turn_cost;
                }
            }
            total += distance;
        }
        let nears = self.nears(node);
        work.add(nears.len())?;
        if let Some(near_distance) = nears
            .iter()
            .map(|&near| node_bounds.distance_to(Bounds::from(&nodes[near])))
            .reduce(f64::min)
        {
            total += near_distance;
        }
        if let Some(HerdFence { side, coordinate }) = self.herd_fence(node) {
            let distance = match side {
                HerdSide::Top => node_bounds.top - coordinate,
                HerdSide::Right => coordinate - node_bounds.right,
                HerdSide::Bottom => coordinate - node_bounds.bottom,
                HerdSide::Left => node_bounds.left - coordinate,
            };
            if distance >= 0.0 {
                total += distance;
            } else {
                total -= distance - self.cell_size;
            }
        }
        if let Some(siblings) = self.common_uncles.get(node) {
            total += uncle_penalty(
                siblings,
                self.cell_size,
                |index| {
                    let body = &nodes[index];
                    (Bounds::from(body), [body.width, body.height])
                },
                work,
            )?;
        }
        if self.herd_fence(node).is_none()
            && !self
                .frames
                .as_ref()
                .is_some_and(|frames| frames.contains_frame(node))
        {
            total += self.flow_continuity(node, nodes);
        }
        Ok(total)
    }

    fn flow_continuity(&self, node: usize, nodes: &[NodeGeometry]) -> f64 {
        const INCOMING: u8 = 1;
        const OUTGOING: u8 = 2;
        let incident = &self.adjacency[node];
        if !(2..=8).contains(&incident.len()) {
            return 0.0;
        }
        struct Ray {
            neighbor: (usize, Option<i64>),
            directions: u8,
            x: f64,
            y: f64,
        }
        let center = Bounds::from(&nodes[node]).center();
        let mut rays: Vec<Ray> = Vec::with_capacity(incident.len());
        for (slot, edge) in incident.iter().enumerate() {
            if !edge.directed
                || self
                    .frames
                    .as_ref()
                    .is_some_and(|frames| !frames.flow_edge(node, slot, edge.neighbor))
            {
                continue;
            }
            let cluster = self.clusters.get(edge.index).copied().flatten();
            if cluster.is_some_and(|link| link.vessel == node) {
                continue;
            }
            let neighbor = (edge.neighbor, cluster.map(|link| link.member));
            let direction = if edge.outgoing { OUTGOING } else { INCOMING };
            if let Some(ray) = rays.iter_mut().find(|ray| ray.neighbor == neighbor) {
                ray.directions |= direction;
                continue;
            }
            let adjacent = Bounds::from(&nodes[edge.neighbor]);
            let adjacent = cluster
                .map_or(adjacent, |link| link.member_bounds(adjacent))
                .center();
            let x = adjacent.x - center.x;
            let y = adjacent.y - center.y;
            let largest = x.abs().max(y.abs());
            if largest == 0.0 {
                continue;
            }
            let factor = x.abs().min(y.abs()) / largest;
            let length = largest * (1.0 + factor * factor).sqrt();
            rays.push(Ray {
                neighbor,
                directions: direction,
                x: x / length,
                y: y / length,
            });
        }
        let mut spine = f64::INFINITY;
        let mut branch_sum = 0.0;
        let mut branches = 0;
        for (i, a) in rays.iter().enumerate() {
            for b in &rays[i + 1..] {
                let dot = (a.x * b.x + a.y * b.y).clamp(-1.0, 1.0);
                if a.directions & INCOMING != 0 && b.directions & OUTGOING != 0
                    || a.directions & OUTGOING != 0 && b.directions & INCOMING != 0
                {
                    spine = spine.min(1.0 + dot);
                }
                if a.directions & b.directions != 0 {
                    branch_sum += (2.0 * dot - 1.0).max(0.0);
                    branches += 1;
                }
            }
        }
        let mut cost = if spine.is_finite() { spine } else { 0.0 };
        if branches > 0 {
            cost += branch_sum / f64::from(branches);
        }
        self.turn_cost * cost
    }
}

pub(super) fn opposite(direction: i32) -> i32 {
    (direction + 7).rem_euclid(8) - 3
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

// D2 internal/placementcost/axis.go uses the real body sizes even during
// sizeless search. A pair scores zero only when its boxes are diagonal.
pub(super) fn axis_score(
    adjacent: &[usize],
    geometry: impl Fn(usize) -> (Bounds, [f64; 2]),
) -> f64 {
    match adjacent {
        [] | [_] => return 1.0,
        [first, second] => {
            return f64::from(
                !geometry(*first)
                    .0
                    .direction_relative_to(geometry(*second).0)
                    .is_some_and(|angle| angle.abs() % 2 == 1),
            );
        }
        _ => {}
    }
    for across in [1, 0] {
        let largest = adjacent
            .iter()
            .copied()
            .reduce(|old, index| {
                if geometry(index).1[across] > geometry(old).1[across] {
                    index
                } else {
                    old
                }
            })
            .expect("at least three siblings");
        let (anchor, sizes) = geometry(largest);
        let others = || adjacent.iter().copied().filter(|&index| index != largest);
        let aligned = |index| {
            let direction = geometry(index).0.direction_relative_to(anchor);
            if across == 1 {
                matches!(direction, Some(-2 | 2))
            } else {
                matches!(direction, Some(0 | 4))
            }
        };
        if !others().all(aligned) {
            continue;
        }
        let extent = |bounds: Bounds| match across {
            0 => [bounds.left, bounds.right],
            _ => [bounds.top, bounds.bottom],
        };
        let [start, _] = extent(anchor);
        let span = sizes[across];
        let mut score = 0.0;
        for index in others() {
            let (neighbor, sizes) = geometry(index);
            let [minimum, maximum] = extent(neighbor);
            let mut contribution = 0.0;
            for fraction in [0.25, 0.5, 0.75] {
                let coordinate = start + fraction * span;
                if minimum <= coordinate && coordinate <= maximum {
                    contribution += 0.33;
                }
            }
            if sizes[across] < 0.25 * span {
                contribution *= 3.0;
            } else if sizes[across] < 0.75 * span {
                contribution *= 2.0;
            }
            score += if contribution == 0.99 {
                1.0
            } else {
                contribution
            };
        }
        let count = u32::try_from(adjacent.len() - 1).expect("validated sibling count");
        return (score / f64::from(count)).max(0.33);
    }
    0.0
}

pub(super) fn uncle_penalty(
    siblings: &[usize],
    scale: f64,
    geometry: impl Fn(usize) -> (Bounds, [f64; 2]),
    work: &mut Work,
) -> Result<f64, Error> {
    if siblings.len() < 2 {
        return Ok(0.0);
    }
    work.add(siblings.len())?;
    let count = u32::try_from(siblings.len() - 1).map_err(|_| Error::WorkLimit)?;
    Ok(scale * (1.0 - axis_score(siblings, geometry)) * f64::from(count))
}

impl From<&NodeGeometry> for Bounds {
    fn from(body: &NodeGeometry) -> Self {
        Self::rectangle(
            Point {
                x: body.x,
                y: body.y,
            },
            body.width,
            body.height,
        )
    }
}

impl Bounds {
    pub(super) fn rectangle(origin: Point, width: f64, height: f64) -> Self {
        Self {
            left: origin.x,
            top: origin.y,
            right: origin.x + width,
            bottom: origin.y + height,
        }
    }

    fn point(point: Point) -> Self {
        Self {
            left: point.x,
            top: point.y,
            right: point.x,
            bottom: point.y,
        }
    }

    fn width(self) -> f64 {
        self.right - self.left
    }

    fn height(self) -> f64 {
        self.bottom - self.top
    }

    pub(super) fn center(self) -> Point {
        Point {
            x: self.left + self.width() / 2.0,
            y: self.top + self.height() / 2.0,
        }
    }

    fn transposed(self) -> Self {
        Self {
            left: self.top,
            top: self.left,
            right: self.bottom,
            bottom: self.right,
        }
    }

    pub(super) fn distance_to(self, other: Self) -> f64 {
        let x = (other.left - self.right)
            .max(self.left - other.right)
            .max(0.0);
        let y = (other.top - self.bottom)
            .max(self.top - other.bottom)
            .max(0.0);
        if x == 0.0 {
            return y;
        }
        if y == 0.0 {
            return x;
        }
        (x * x + y * y).sqrt()
    }

    fn placement_distance(self, other: Self) -> f64 {
        let first = self.center();
        let second = other.center();
        let x = (first.x - second.x).abs() / (self.width() + other.width());
        let y = (first.y - second.y).abs() / (self.height() + other.height());
        self.distance_to(other) + x.min(y) / 20.0
    }

    pub(super) fn direction_relative_to(self, other: Self) -> Option<i32> {
        let x = i32::from(self.left > other.right) - i32::from(self.right < other.left);
        let y = i32::from(self.top > other.bottom) - i32::from(self.bottom < other.top);
        match (x, y) {
            (0, 0) => None,
            (-1, -1) => Some(-1),
            (0, -1) => Some(0),
            (1, -1) => Some(1),
            (1, 0) => Some(2),
            (1, 1) => Some(3),
            (0, 1) => Some(4),
            (-1, 1) => Some(-3),
            (-1, 0) => Some(-2),
            _ => unreachable!(),
        }
    }

    pub(super) fn blocks(self, a: Point, b: Point) -> bool {
        fn overlaps(floor: f64, ceiling: f64, a: f64, b: f64) -> bool {
            floor <= a && a <= ceiling
                || floor <= b && b <= ceiling
                || a.min(b) < floor && ceiling < a.max(b)
        }
        if a.x == b.x {
            return self.left <= a.x
                && a.x <= self.right
                && overlaps(self.top, self.bottom, a.y, b.y);
        }
        if a.y == b.y {
            return self.top <= a.y
                && a.y <= self.bottom
                && overlaps(self.left, self.right, a.x, b.x);
        }
        let contains = |p: Point| {
            self.left <= p.x && p.x <= self.right && self.top <= p.y && p.y <= self.bottom
        };
        if contains(a) || contains(b) {
            return true;
        }
        let cross_x = [
            (self.left - a.x) / (b.x - a.x),
            (self.right - a.x) / (b.x - a.x),
        ];
        let cross_y = [
            (self.top - a.y) / (b.y - a.y),
            (self.bottom - a.y) / (b.y - a.y),
        ];
        let enter = cross_x[0]
            .min(cross_x[1])
            .max(cross_y[0].min(cross_y[1]))
            .max(0.0);
        let exit = cross_x[0]
            .max(cross_x[1])
            .min(cross_y[0].max(cross_y[1]))
            .min(1.0);
        enter < exit
    }
}

fn orthogonal_detour_turns(
    upper: Bounds,
    lower: Bounds,
    obstacles: impl Iterator<Item = Bounds>,
) -> u32 {
    let floor = upper.left.max(lower.left);
    let ceiling = upper.right.min(lower.right);
    let middle = (floor + ceiling) / 2.0;
    let in_line = (upper.left - lower.left).abs() <= SIDE_EDGE_SPACING;
    let out_line = (upper.right - lower.right).abs() <= SIDE_EDGE_SPACING;
    let semi_diagonal = !in_line || !out_line;
    let mut lower_route_blocked = in_line;
    let mut upper_route_blocked = !in_line && out_line;
    let mut straight_blocked = false;
    for obstacle in obstacles {
        straight_blocked |= obstacle.blocks(
            Point {
                x: middle,
                y: upper.bottom,
            },
            Point {
                x: middle,
                y: lower.top,
            },
        );
        if !straight_blocked {
            continue;
        }
        if !semi_diagonal {
            return 2;
        }
        if !lower_route_blocked {
            let min = upper.left.min(lower.left);
            let cross = min + (floor - min).abs() / 2.0;
            let far = if upper.left < lower.left {
                lower
            } else {
                upper
            };
            lower_route_blocked = alternate_blocked(obstacle, upper, lower, far, cross);
        }
        if !upper_route_blocked {
            let max = upper.right.max(lower.right);
            let cross = max - (ceiling - max).abs() / 2.0;
            let near = if upper.right > lower.right {
                lower
            } else {
                upper
            };
            upper_route_blocked = alternate_blocked(obstacle, upper, lower, near, cross);
        }
        if lower_route_blocked && upper_route_blocked {
            return 2;
        }
    }
    u32::from(straight_blocked)
}

fn alternate_blocked(
    obstacle: Bounds,
    upper: Bounds,
    lower: Bounds,
    endpoint: Bounds,
    cross: f64,
) -> bool {
    let from = Point {
        x: cross,
        y: upper.center().y,
    };
    let to = Point {
        x: cross,
        y: lower.center().y,
    };
    let center = endpoint.center();
    obstacle.blocks(from, to)
        || obstacle.blocks(
            center,
            Point {
                x: cross,
                y: center.y,
            },
        )
}
