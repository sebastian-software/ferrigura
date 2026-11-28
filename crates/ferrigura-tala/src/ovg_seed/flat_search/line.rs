// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{coordinator,standalone_route_guard,cluster_route_guard,
// geometry,cost,tuning}.go and internal/nodeshape/shape.go.

use std::collections::HashMap;
use std::f64::consts::PI;

use crate::balance::non_shared_crossing;
use crate::limits::Cancellation;
use crate::{Error, NodeGeometry, Point};

use super::super::grid::{Direction, Segment};
use super::super::point_key;
use super::super::slingshot::Orientation;
use super::history::can_share;
use super::work::{GuardedScan, RouteScan};
use super::{CROSSING_MULTIPLIER, FlatSearch, OrdinaryEdge, Rectangle, euclidean};

const NON_ORTHOGONAL_FACTOR: f64 = 4.0;
const AXIS_ALIGNMENT_TOLERANCE: f64 = 1.0;
const MIN_STRAIGHT_EDGE_ANGLE: f64 = 30.0;
const LOWER_JITTER_THRESHOLD: f64 = 5.0;
const TURN_PENALTY: f64 = 1.4;

pub struct ExistingLine<'a> {
    pub edge: &'a OrdinaryEdge,
    pub points: &'a [Point],
}

#[derive(Default)]
pub(crate) struct StraightPolicies<'a> {
    pub ranked: &'a [Option<usize>],
    pub clustered: &'a [Option<usize>],
    pub fixed: &'a [bool],
}

#[derive(Debug, PartialEq)]
pub struct StraightRoute {
    pub ports: [Point; 2],
    pub cost: f64,
}

impl FlatSearch<'_> {
    /// Replaces ordinary materialized routes with less costly straight lines.
    /// Each candidate sees the preceding replacements in reference edge order.
    ///
    /// # Errors
    /// Returns invalid graph for mismatched route input and a work limit if
    /// evaluation cannot finish. Routes are published together on success.
    pub fn straight_edges_fallback(
        &self,
        edges: &[OrdinaryEdge],
        routes: &mut [Vec<Point>],
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        self.straight_edges_fallback_except(edges, routes, &[], &[], &[], work)
    }

    /// Tries straight replacements with cancellation before publication.
    ///
    /// # Errors
    /// Returns invalid geometry, budget exhaustion, or cancellation. Failure
    /// leaves all of the original route allocations and points intact.
    pub fn straight_edges_fallback_with_cancellation(
        &self,
        edges: &[OrdinaryEdge],
        routes: &mut [Vec<Point>],
        work: &mut usize,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut work = GuardedScan::new(work, cancellation).with_poll_every_step();
        self.straight_edges_fallback_except(edges, routes, &[], &[], &[], &mut work)
    }

    pub(crate) fn straight_edges_fallback_except(
        &self,
        edges: &[OrdinaryEdge],
        routes: &mut [Vec<Point>],
        ranked: &[Option<usize>],
        clustered: &[Option<usize>],
        fixed: &[bool],
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        self.straight_edges_fallback_for(
            edges,
            routes,
            0..edges.len(),
            StraightPolicies {
                ranked,
                clustered,
                fixed,
            },
            work,
        )
    }

    pub(crate) fn straight_edges_fallback_for(
        &self,
        edges: &[OrdinaryEdge],
        routes: &mut [Vec<Point>],
        requested: impl IntoIterator<Item = usize>,
        policies: StraightPolicies<'_>,
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        work.check()?;
        if edges.len() != routes.len() || routes.iter().any(|points| points.len() < 2) {
            return Err(Error::InvalidGraph);
        }
        self.scan_clusters(None, work)?;
        let mut staged = None;
        for index in requested {
            let edge = edges.get(index).ok_or(Error::InvalidGraph)?;
            work.step()?;
            if policies.fixed.get(index) == Some(&true)
                || policies
                    .ranked
                    .get(edge.owners[0])
                    .is_some_and(Option::is_some)
                || edge.owners.iter().any(|&node| {
                    self.clusters.is_member(node)
                        || policies.clustered.get(node).is_some_and(Option::is_some)
                })
            {
                continue;
            }
            let staged = staged.get_or_insert_with(|| routes.to_vec());
            work.step()?;
            let original = &staged[index];
            let previous = edges
                .iter()
                .zip(&*staged)
                .map(|(edge, points)| ExistingLine { edge, points })
                .collect::<Vec<_>>();
            let original_cost =
                estimated_route_cost(original, scan_routes(&previous, Some(index)), work)?;
            let Some(replacement) =
                self.straight_line_guarded(edge, &previous, Some(index), work)?
            else {
                continue;
            };
            let mut cost = replacement.cost;
            if original.len() == 4 && euclidean(original[1], original[2]) <= LOWER_JITTER_THRESHOLD
            {
                cost /= NON_ORTHOGONAL_FACTOR;
            }
            work.step()?;
            if cost < original_cost {
                staged[index] = replacement.ports.to_vec();
            }
        }
        if let Some(staged) = staged {
            work.check()?;
            for (route, points) in routes.iter_mut().zip(staged) {
                if *route != points {
                    *route = points;
                }
            }
        }
        Ok(())
    }

    /// Selects the pinned reference's lowest-cost pair of facing ports for
    /// an ordinary straight connector. Existing routes do not include the
    /// candidate edge and use their already materialized points.
    ///
    /// # Errors
    /// Returns invalid graph for nonexistent endpoint indices, or a work
    /// limit if the remaining budget cannot evaluate all port pairs.
    pub fn straight_line(
        &self,
        edge: &OrdinaryEdge,
        existing: &[ExistingLine<'_>],
        work: &mut impl RouteScan,
    ) -> Result<Option<StraightRoute>, Error> {
        self.straight_line_guarded(edge, existing, None, work)
    }

    fn straight_line_guarded(
        &self,
        edge: &OrdinaryEdge,
        existing: &[ExistingLine<'_>],
        current: Option<usize>,
        work: &mut impl RouteScan,
    ) -> Result<Option<StraightRoute>, Error> {
        work.step()?;
        let [source, target] = edge.owners;
        if source < self.nearby || target < self.nearby {
            return Err(Error::InvalidGraph);
        }
        let from = self.nodes.get(source).ok_or(Error::InvalidGraph)?;
        let to = self.nodes.get(target).ok_or(Error::InvalidGraph)?;
        let orientations = [
            Orientation::between(from, to),
            Orientation::between(to, from),
        ];
        if orientations.contains(&Orientation::Overlap) {
            return Ok(None);
        }
        let [launching, landing] = [0, 1].map(|side| {
            let owner = edge.owners[side];
            facing_ports(
                &self.graph.ports_by_node[owner],
                self.port_shape(owner),
                orientations[side],
            )
        });
        let mut ports = [
            port_edges(existing, source, work)?,
            port_edges(existing, target, work)?,
        ];
        for edges in ports.iter_mut().flat_map(HashMap::values_mut) {
            for _ in edges.iter() {
                work.step()?;
            }
            edges.retain(|&index| current != Some(index));
        }
        self.scan_clusters(Some(edge.owners), work)?;
        for (index, route) in existing.iter().enumerate() {
            work.step()?;
            if current != Some(index) && !route.points.is_empty() {
                work.add(route.points.len())?;
            }
        }
        let selector = LineSelector {
            routing: self,
            edge,
            existing,
            current,
            ports,
            orientations,
        };
        let mut best = None;
        let mut lowest = f64::INFINITY;
        for start in launching {
            work.step()?;
            let from = self.graph.vertices[start].point;
            let Some(from_cost) = selector.port_cost(from, 0, work)? else {
                continue;
            };
            for &end in &landing {
                work.step()?;
                let to = self.graph.vertices[end].point;
                let Some(to_cost) = selector.port_cost(to, 1, work)? else {
                    continue;
                };
                let Some(candidate_cost) = selector.route_cost([from, to], work)? else {
                    continue;
                };
                let mut cost = from_cost + to_cost + candidate_cost;
                if from.x != to.x
                    && from.y != to.y
                    && (from.x - to.x).abs() >= AXIS_ALIGNMENT_TOLERANCE
                    && (from.y - to.y).abs() >= AXIS_ALIGNMENT_TOLERANCE
                {
                    cost *= NON_ORTHOGONAL_FACTOR;
                }
                if orientations
                    .iter()
                    .any(|&orientation| sharp_angle(from, to, orientation))
                {
                    continue;
                }
                let endpoints = [(source, from), (target, to)];
                for (owner, point) in endpoints {
                    if !self
                        .port_shape(owner)
                        .center_slots()
                        .into_iter()
                        .flatten()
                        .any(|slot| {
                            let center =
                                self.graph.vertices[self.graph.ports_by_node[owner][slot]].point;
                            point == center
                        })
                    {
                        cost += self.weights.non_center_port;
                    }
                }
                if cost < lowest {
                    lowest = cost;
                    best = Some(StraightRoute {
                        ports: [from, to],
                        cost,
                    });
                }
            }
        }
        Ok(best)
    }

    fn scan_clusters(
        &self,
        endpoints: Option<[usize; 2]>,
        work: &mut impl RouteScan,
    ) -> Result<(), Error> {
        for group in self.clusters.groups() {
            work.step()?;
            let mut members = [false; 2];
            for &member in &group.members {
                work.step()?;
                if let Some(endpoints) = endpoints {
                    for (found, endpoint) in members.iter_mut().zip(endpoints) {
                        *found |= endpoint == member;
                    }
                }
            }
            for is_member in members {
                if is_member {
                    for _ in &group.members {
                        work.step()?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn facing_ports(ports: &[usize], shape: super::PortShape, orientation: Orientation) -> Vec<usize> {
    let opposite = match orientation {
        Orientation::TopLeft => Orientation::BottomRight,
        Orientation::Top => Orientation::Bottom,
        Orientation::TopRight => Orientation::BottomLeft,
        Orientation::Left => Orientation::Right,
        Orientation::Overlap => Orientation::Overlap,
        Orientation::Right => Orientation::Left,
        Orientation::BottomLeft => Orientation::TopRight,
        Orientation::Bottom => Orientation::Top,
        Orientation::BottomRight => Orientation::TopLeft,
    };
    shape
        .port_indices(opposite)
        .map(|index| ports[index])
        .collect()
}

type PortEdges = HashMap<(u64, u64), Vec<usize>>;

fn port_edges(
    existing: &[ExistingLine<'_>],
    owner: usize,
    work: &mut impl RouteScan,
) -> Result<PortEdges, Error> {
    let mut ports = PortEdges::new();
    for (index, route) in existing.iter().enumerate() {
        work.step()?;
        let [from, to] = route.edge.owners;
        let port = if from == owner {
            route.points.first()
        } else if to == owner {
            route.points.last()
        } else {
            None
        };
        if let Some(&port) = port {
            ports.entry(point_key(port)).or_default().push(index);
        }
    }
    Ok(ports)
}

struct LineSelector<'a, 'e> {
    routing: &'a FlatSearch<'a>,
    edge: &'e OrdinaryEdge,
    existing: &'e [ExistingLine<'e>],
    current: Option<usize>,
    ports: [PortEdges; 2],
    orientations: [Orientation; 2],
}

impl LineSelector<'_, '_> {
    fn port_cost(
        &self,
        port: Point,
        end: usize,
        work: &mut impl RouteScan,
    ) -> Result<Option<f64>, Error> {
        let Some(occupants) = self.ports[end]
            .get(&point_key(port))
            .filter(|edges| !edges.is_empty())
        else {
            return Ok(Some(0.0));
        };
        let owners = self.edge.owners;
        for &index in occupants {
            work.step()?;
            let [from, to] = self.existing[index].edge.owners;
            if owners == [from, to] || owners == [to, from] {
                return Ok(None);
            }
        }
        for &index in occupants {
            work.step()?;
            let other = self.existing[index].edge;
            let other_end = if end == 0 {
                usize::from(other.owners[0] != owners[end])
            } else {
                usize::from(other.owners[1] == owners[end])
            };
            if other.arrowheads[other_end] != self.edge.arrowheads[end] {
                return Ok(None);
            }
        }
        let arrow = &self.edge.arrowheads[end];
        if end == 0 && (arrow.is_empty() || arrow == "none") {
            return Ok(Some(0.0));
        }
        let node = &self.routing.nodes[owners[end]];
        Ok(Some(side_length(node, self.orientations[end]) / 2.0))
    }

    fn route_cost(
        &self,
        pair: [Point; 2],
        work: &mut impl RouteScan,
    ) -> Result<Option<f64>, Error> {
        let [from, to] = pair;
        for (index, node) in self
            .routing
            .nodes
            .iter()
            .enumerate()
            .skip(self.routing.nearby)
        {
            work.step()?;
            if self
                .routing
                .is_route_obstacle(index, self.edge.owners, work)?
            {
                work.step()?;
                if Rectangle::from(node).intersects(from, to) {
                    return Ok(None);
                }
            }
        }
        // The source visits every edge when forming the set of other routes
        // for this pair, including the candidate when it is already routed.
        for _ in self.existing {
            work.step()?;
        }
        let others = || scan_routes(self.existing, self.current).flatten();
        let mut overlapping = Vec::new();
        for route in others() {
            work.step()?;
            for points in route.points.windows(2) {
                work.step()?;
                if axis_overlap(pair, [points[0], points[1]]) {
                    overlapping.push(route.edge);
                    break;
                }
            }
        }
        if !can_share(
            self.edge,
            overlapping.into_iter(),
            &self.routing.clusters,
            work,
        )? {
            return Ok(None);
        }
        Ok(Some(estimated_route_cost(&pair, others().map(Some), work)?))
    }
}

fn scan_routes<'a>(
    routes: &'a [ExistingLine<'a>],
    current: Option<usize>,
) -> impl Iterator<Item = Option<&'a ExistingLine<'a>>> {
    routes
        .iter()
        .enumerate()
        .map(move |(index, route)| (Some(index) != current).then_some(route))
}

fn estimated_route_cost<'a>(
    points: &[Point],
    others: impl Iterator<Item = Option<&'a ExistingLine<'a>>>,
    work: &mut impl RouteScan,
) -> Result<f64, Error> {
    let mut length = 0.0;
    for segment in points.windows(2) {
        work.step()?;
        length += euclidean(segment[0], segment[1]);
    }
    let mut crossings = 0_i64;
    for route in others {
        work.step()?;
        let Some(route) = route else { continue };
        for current in points.windows(2) {
            for other in route.points.windows(2) {
                work.step()?;
                crossings += i64::from(non_shared_crossing(current, other));
            }
        }
    }
    Ok(length * cost_by_turns(points.len().saturating_sub(2))
        + CROSSING_MULTIPLIER * crossings as f64)
}

fn cost_by_turns(mut turns: usize) -> f64 {
    let mut multiplier = 1.0;
    let mut power = TURN_PENALTY;
    // Go's integer exponent uses repeated squaring. Its power-of-two
    // normalization preserves the same products while 1.4^n is finite.
    while turns > 0 {
        if turns & 1 != 0 {
            multiplier *= power;
        }
        power *= power;
        turns >>= 1;
    }
    multiplier
}

fn axis_overlap([from, to]: [Point; 2], [other_from, other_to]: [Point; 2]) -> bool {
    let segment = Segment { from, to };
    let parallel = Segment {
        from: other_from,
        to: other_to,
    };
    for direction in [Direction::Horizontal, Direction::Vertical] {
        let aligned = match direction {
            Direction::Horizontal => {
                from.y == to.y && to.y == other_from.y && other_from.y == other_to.y
            }
            Direction::Vertical => {
                from.x == to.x && to.x == other_from.x && other_from.x == other_to.x
            }
        };
        if aligned {
            let (_, first, last) = segment.ordered(direction);
            let (_, other_first, other_last) = parallel.ordered(direction);
            if first <= other_last && other_first <= last {
                return true;
            }
        }
    }
    false
}

fn sharp_angle(from: Point, to: Point, orientation: Orientation) -> bool {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let raw = match orientation {
        Orientation::Top | Orientation::Bottom => dy.atan2(dx),
        Orientation::Left | Orientation::Right => dx.atan2(dy),
        _ => return false,
    };
    let mut angle = (180.0 * raw / PI).abs();
    if angle > 90.0 {
        angle = 180.0 - angle;
    }
    angle < MIN_STRAIGHT_EDGE_ANGLE
}

fn side_length(node: &NodeGeometry, orientation: Orientation) -> f64 {
    match orientation {
        Orientation::Top | Orientation::Bottom => node.width,
        Orientation::Left | Orientation::Right => node.height,
        _ => node.width.max(node.height),
    }
}

#[cfg(test)]
mod tests;
