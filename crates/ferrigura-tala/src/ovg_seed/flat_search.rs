// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg_edge_router,geometry,route_label_boxes,tuning}.go and
// internal/layoutgraph/{geometry_policy,graph,node}.go.

use std::collections::HashSet;

use crate::layout_graph::geometry;
use crate::{Error, NodeGeometry, Point};

use super::search::{
    BASICALLY_INFINITY, SearchRoute, SearchScratch, Transition, TurnPolicy, ideal_turn_axes,
};
use super::slingshot::{Orientation, VisibilityAdjacency, step};
use super::{LinkedVisibility, PortOwner, PortShape, Vertex, point_key};

mod assignment;
mod detours;
mod fan_lanes;
pub use assignment::MaterializedRoute;
pub use detours::{
    DetourNode, DetourPolicy, refine_ordinary_detours, refine_ordinary_detours_with_policy,
};
pub(crate) use fan_lanes::Face as SourceFanFace;
pub use fan_lanes::refine_ordinary_fan_lanes;
#[cfg(any(test, feature = "oracle-probes"))]
mod cluster_branching;
mod cluster_search;
mod flavors;
mod flight;
mod frames;
use crate::layout_graph::RoutingCluster;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use cluster_branching::{BranchTopology, fix_cluster_edge_branching};
use cluster_search::{ClusterLookup, ClusterPolicy};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use flavors::FixedPath;
pub(crate) use flavors::segment_intersection;
pub use flavors::{FixedLoop, Flavor, FlavorRoutes, RouteChoice, RouteStrategy, order_routes};
use frames::{FrameRouting, RouteFrames};
#[cfg(any(test, feature = "oracle-probes"))]
mod hierarchy_corridors;
mod history;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use hierarchy_corridors::{
    HierarchyRouteNode, HierarchyRoutes, refine_hierarchy_corridors, refine_hierarchy_fan_ports,
};
mod labeled_lanes;
pub use labeled_lanes::{can_refine_labeled_lanes, refine_labeled_lanes};
mod line;
pub(crate) use line::cost_by_turns;
mod nudge_channels;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use nudge_channels::nudge_edge_channels_with_obstacles;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use nudge_channels::safety::RouteObstacles;
pub(crate) use nudge_channels::safety::{enters_box, enters_inset, same_direction};
pub(crate) use nudge_channels::source::{ChannelEdge, SourceChannelAxis};
pub use nudge_channels::{
    NudgeRoutes, PositionedText, TextOwner, count_text_occlusions, nudge_edge_channels,
    nudge_edge_channels_with_cancellation,
};
mod port_swap;
#[cfg(any(test, feature = "oracle-probes"))]
mod reorder_duplicates;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use reorder_duplicates::{
    reorder_duplicate_routes, reorder_duplicate_routes_with_cancellation,
};
mod selected_labels;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use selected_labels::selected_routes_are_safe_with_bodies;
mod shape_trace;
pub(crate) use shape_trace::trace_d2_shape_border;
pub use shape_trace::{
    PositionedOutline, ShapeOutline, trace_shape_border, trace_shape_borders,
    trace_shape_borders_with_cancellation,
};
mod shortcut;
pub(super) mod work;
pub use history::{OrdinaryEdge, RouteHistory};
use history::{Passage, UsedPorts};
pub use line::{ExistingLine, StraightRoute};
pub use port_swap::{swap_ports, swap_ports_on_same_side};
pub use selected_labels::{
    SelectedNodeText, SelectedRouteLabels, SelectedRouteText, refine_ordinary_label_routes,
    selected_routes_are_safe,
};
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use shortcut::shortcut_edge_routes_with_obstacles;
pub use shortcut::{
    ShortcutInventory, ShortcutRoutes, shortcut_edge_routes, shortcut_edge_routes_with_cancellation,
};
pub use work::RouteInventory;

const CONNECTED_NODE_GAP: f64 = 60.0;
const TURN_MULTIPLIER: f64 = 0.125;
const CENTER_PORT_MULTIPLIER: f64 = 0.04287499999999999;
const CROSSING_MULTIPLIER: f64 = 0.110_592;
const TURN_ENDPOINT_CLEARANCE: f64 = 20.0;
const NODE_PROXIMITY_PENALTY: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub turn: f64,
    pub crossing: f64,
    pub non_center_port: f64,
}

impl Weights {
    /// Calculates the weights for one positioned ordinary component.
    ///
    /// # Errors
    /// Returns an invalid graph error if an edge endpoint is out of range.
    pub fn from_graph(nodes: &[NodeGeometry], edges: &[[usize; 2]]) -> Result<Self, Error> {
        Self::for_rectangles(nodes, edges, &[])
    }

    /// Calculates the same weights while omitting container sizes from the port floor.
    /// # Errors
    /// Returns invalid graph if container metadata or edge endpoints are inconsistent.
    pub fn for_rectangles(
        nodes: &[NodeGeometry],
        edges: &[[usize; 2]],
        containers: &[bool],
    ) -> Result<Self, Error> {
        Self::for_active_rectangles(nodes, edges, containers, 0)
    }

    pub(crate) fn for_active_rectangles(
        nodes: &[NodeGeometry],
        edges: &[[usize; 2]],
        containers: &[bool],
        nearby: usize,
    ) -> Result<Self, Error> {
        if nearby > nodes.len() || !containers.is_empty() && containers.len() != nodes.len() {
            return Err(Error::InvalidGraph);
        }
        let mut max_length = if edges.is_empty() {
            0.0
        } else {
            CONNECTED_NODE_GAP
        };
        for &[source, target] in edges {
            let source = nodes.get(source).ok_or(Error::InvalidGraph)?;
            let target = nodes.get(target).ok_or(Error::InvalidGraph)?;
            max_length =
                max_length.max(Rectangle::from(source).distance_to(Rectangle::from(target)));
        }
        let count = edges.len() as f64;
        let min_size = nodes
            .iter()
            .enumerate()
            .skip(nearby)
            .filter(|(index, _)| containers.get(*index) != Some(&true))
            .map(|(_, node)| node.width.min(node.height))
            .reduce(f64::min);
        let mut non_center_port = CENTER_PORT_MULTIPLIER * count * max_length;
        if count != 0.0
            && let Some(size) = min_size
        {
            non_center_port = non_center_port.max(size / 3.0);
        }
        Ok(Self {
            turn: TURN_MULTIPLIER * count * max_length,
            crossing: CROSSING_MULTIPLIER * count * max_length,
            non_center_port,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<&NodeGeometry> for Rectangle {
    fn from(node: &NodeGeometry) -> Self {
        Self {
            x: node.x,
            y: node.y,
            width: node.width,
            height: node.height,
        }
    }
}

impl Rectangle {
    fn limits(self) -> [[f64; 2]; 2] {
        [
            [self.x, self.x + self.width],
            [self.y, self.y + self.height],
        ]
    }

    fn distance_to(self, other: Self) -> f64 {
        geometry::bounds_distance(self.limits(), other.limits())
    }

    fn distance_to_point(self, point: Point) -> f64 {
        self.distance_to(Self {
            x: point.x,
            y: point.y,
            width: 0.0,
            height: 0.0,
        })
    }

    pub(crate) fn intersects(self, start: Point, end: Point) -> bool {
        geometry::segment_intersects_box(Some(start), Some(end), Some(self.limits()))
    }
}

fn euclidean(a: Point, b: Point) -> f64 {
    if a.x == b.x {
        (a.y - b.y).abs()
    } else if a.y == b.y {
        (a.x - b.x).abs()
    } else {
        let x = a.x - b.x;
        let y = a.y - b.y;
        (x * x + y * y).sqrt()
    }
}

pub struct FlatSearch<'a> {
    graph: &'a LinkedVisibility,
    nodes: &'a [NodeGeometry],
    nearby: usize,
    labels: &'a [Option<Rectangle>],
    shapes: Option<&'a [PortShape]>,
    weights: Weights,
    adjacency: VisibilityAdjacency<'a>,
    is_center: Vec<bool>,
    frames: Option<FrameRouting<'a>>,
    clusters: ClusterLookup,
}

impl<'a> FlatSearch<'a> {
    /// Binds a linked graph, ordinary node geometry, and measured label boxes
    /// in the same node order.
    ///
    /// # Errors
    /// Returns an invalid graph error if node and label counts differ.
    pub fn new(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<Rectangle>],
        weights: Weights,
    ) -> Result<Self, Error> {
        Self::new_with_nearby(graph, nodes, 0, labels, weights)
    }

    /// Binds the linked OVG to its nearby-first node inventory and positioned
    /// label boxes. The caller derives `weights` from the active component.
    /// # Errors
    /// Returns invalid graph for invalid node order or inconsistent metadata.
    pub fn new_with_nearby(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        nearby: usize,
        labels: &'a [Option<Rectangle>],
        weights: Weights,
    ) -> Result<Self, Error> {
        Self::bind(graph, nodes, nearby, labels, weights, None, None)
    }

    /// Binds compound geometry and an innermost-first frame order to a linked graph.
    /// # Errors
    /// Returns an error when frame, port, or node inventories are inconsistent.
    pub fn new_with_containers(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<Rectangle>],
        weights: Weights,
        parents: &'a [Option<usize>],
        containers: &[bool],
        container_order: &[usize],
    ) -> Result<Self, Error> {
        Self::with_container_shapes(
            graph,
            nodes,
            labels,
            weights,
            (parents, containers, container_order),
            None,
        )
    }

    pub(crate) fn with_container_shapes(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<Rectangle>],
        weights: Weights,
        frames: (&'a [Option<usize>], &[bool], &[usize]),
        shapes: Option<&'a [PortShape]>,
    ) -> Result<Self, Error> {
        Self::with_nearby_container_shapes(graph, nodes, labels, weights, frames, shapes, 0)
    }

    pub(crate) fn with_nearby_container_shapes(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<Rectangle>],
        weights: Weights,
        (parents, containers, container_order): (&'a [Option<usize>], &[bool], &[usize]),
        shapes: Option<&'a [PortShape]>,
        nearby: usize,
    ) -> Result<Self, Error> {
        let frames = FrameRouting::new(graph, nodes, parents, containers, container_order)?;
        Self::bind(graph, nodes, nearby, labels, weights, Some(frames), shapes)
    }

    /// Binds a positioned OVG to the matching shape port policy and label boxes.
    /// # Errors
    /// Returns invalid graph if slot counts or other geometry metadata disagree.
    pub fn new_with_port_shapes(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        nearby: usize,
        labels: &'a [Option<Rectangle>],
        weights: Weights,
        shapes: &'a [PortShape],
    ) -> Result<Self, Error> {
        Self::bind(graph, nodes, nearby, labels, weights, None, Some(shapes))
    }

    fn bind(
        graph: &'a LinkedVisibility,
        nodes: &'a [NodeGeometry],
        nearby: usize,
        labels: &'a [Option<Rectangle>],
        weights: Weights,
        frames: Option<FrameRouting<'a>>,
        shapes: Option<&'a [PortShape]>,
    ) -> Result<Self, Error> {
        if nearby > nodes.len()
            || shapes.is_some_and(|shapes| shapes.len() != nodes.len())
            || nodes.len() != labels.len()
            || graph.centers_by_node.len() != nodes.len()
            || graph.ports_by_node.len() != nodes.len()
            || graph.near_port_owners.len() != graph.vertices.len()
            || graph
                .ports_by_node
                .iter()
                .enumerate()
                .any(|(owner, ports)| {
                    (ports.len() < shape_for(shapes, owner).port_count()
                        && !(frames.is_some() && ports.is_empty()))
                        || ports.iter().any(|&index| index >= graph.vertices.len())
                })
        {
            return Err(Error::InvalidGraph);
        }
        let mut is_center = vec![false; graph.vertices.len()];
        for (&index, ports) in graph.centers_by_node.iter().zip(&graph.ports_by_node) {
            if !(index == usize::MAX && ports.is_empty() && frames.is_some()) {
                *is_center.get_mut(index).ok_or(Error::InvalidGraph)? = true;
            }
        }
        Ok(Self {
            graph,
            nodes,
            nearby,
            labels,
            shapes,
            weights,
            adjacency: VisibilityAdjacency::new(graph)?,
            is_center,
            frames,
            clusters: ClusterLookup::default(),
        })
    }

    /// Installs the visual order and arrangement of restored leaf clusters.
    /// # Errors
    /// Rejects overlapping groups, missing members, and illegal owner slots.
    pub fn set_clusters(&mut self, clusters: Vec<RoutingCluster>) -> Result<(), Error> {
        self.clusters = ClusterLookup::new(self.nodes.len(), clusters)?;
        Ok(())
    }

    /// Calculates the first weighted search of a flat routing flavor, before
    /// previous routes contribute occupancy, crossing, or port-use penalties.
    ///
    /// # Errors
    /// Returns a work limit or invalid graph error from visibility search.
    pub fn find_first(
        &self,
        scratch: &mut SearchScratch,
        owners: [usize; 2],
        work: &mut impl work::RouteScan,
    ) -> Result<Option<SearchRoute>, Error> {
        self.find_costed(scratch, owners, None, work)
    }

    /// Searches with the ordinary routes already accepted by this flavor.
    ///
    /// # Errors
    /// Returns invalid graph for mismatched geometry or endpoints and a work
    /// limit if the remaining search work is insufficient.
    pub fn find(
        &self,
        scratch: &mut SearchScratch,
        history: &mut RouteHistory<'_>,
        edge: &OrdinaryEdge,
        work: &mut impl work::RouteScan,
    ) -> Result<Option<SearchRoute>, Error> {
        if !std::ptr::eq(history.graph(), self.graph) {
            return Err(Error::InvalidGraph);
        }
        self.find_costed(scratch, edge.owners, Some((history, edge)), work)
    }

    fn find_costed(
        &self,
        scratch: &mut SearchScratch,
        owners: [usize; 2],
        history: Option<(&mut RouteHistory<'_>, &OrdinaryEdge)>,
        work: &mut impl work::RouteScan,
    ) -> Result<Option<SearchRoute>, Error> {
        if owners.iter().any(|&owner| owner < self.nearby) {
            return Err(Error::InvalidGraph);
        }
        let [source, target] = owners.map(|index| self.nodes.get(index));
        let source = source.ok_or(Error::InvalidGraph)?;
        let target = target.ok_or(Error::InvalidGraph)?;
        let clusters = self.clusters.policy(owners, self.nodes);
        let axes = ideal_turn_axes(source, target);
        let turns = TurnPolicy {
            axes: &axes,
            cost: self.weights.turn,
            even_arranged_source_cluster: clusters.even_arranged_source,
        };
        for _ in &self.nodes[self.nearby..] {
            step(work)?;
        }
        let [source_ports, target_ports] = owners.map(|owner| &self.graph.ports_by_node[owner]);
        let overlap_checks = source_ports
            .len()
            .checked_mul(target_ports.len())
            .ok_or(Error::WorkLimit)?;
        work.add(overlap_checks)?;
        let centers = owners.map(|owner| self.graph.centers_by_node[owner]);
        if centers.contains(&usize::MAX) {
            return Err(Error::InvalidGraph);
        }
        let blocked = self.shared_base_port_coordinates(owners);
        let used = if let Some((history, _)) = &history {
            history.used_ports(
                owners,
                centers,
                &clusters,
                owners.map(|owner| self.port_shape(owner)),
                work,
            )?
        } else {
            UsedPorts::default()
        };
        let mut transition = RouteCost {
            routing: self,
            owners,
            centers,
            overlap: Orientation::between(source, target) == Orientation::Overlap,
            turns: &turns,
            blocked,
            history,
            used,
            frames: self
                .frames
                .as_ref()
                .map(|frames| frames.route(owners, work))
                .transpose()?,
            clusters,
        };
        scratch.find_with_scan(
            &self.adjacency,
            transition.centers,
            &turns,
            work,
            |candidate, work| transition.cost(candidate, work),
        )
    }

    fn port_shape(&self, owner: usize) -> PortShape {
        shape_for(self.shapes, owner)
    }

    fn shared_base_port_coordinates(&self, [source, target]: [usize; 2]) -> HashSet<(u64, u64)> {
        let coordinates = |owner: usize| {
            let ports = &self.graph.ports_by_node[owner];
            ports[..self.port_shape(owner).port_count()]
                .iter()
                .map(|&index| point_key(self.graph.vertices[index].point))
        };
        let source: HashSet<_> = coordinates(source).collect();
        coordinates(target)
            .filter(|point| source.contains(point))
            .collect()
    }
}

fn shape_for(shapes: Option<&[PortShape]>, owner: usize) -> PortShape {
    shapes.map_or(PortShape::Square, |shapes| shapes[owner])
}

struct RouteCost<'a, 'h, 'g> {
    routing: &'a FlatSearch<'a>,
    owners: [usize; 2],
    centers: [usize; 2],
    overlap: bool,
    turns: &'a TurnPolicy<'a>,
    blocked: HashSet<(u64, u64)>,
    history: Option<(&'h mut RouteHistory<'g>, &'h OrdinaryEdge)>,
    used: UsedPorts,
    frames: Option<RouteFrames<'a>>,
    clusters: ClusterPolicy<'a>,
}

impl RouteCost<'_, '_, '_> {
    fn cost(
        &mut self,
        candidate: Transition,
        work: &mut impl work::RouteScan,
    ) -> Result<Option<f64>, Error> {
        let graph = self.routing.graph;
        let [source, target] = self.owners;
        let [source_center, target_center] = self.centers;
        let first = &graph.vertices[candidate.from];
        let second = &graph.vertices[candidate.to];
        let leaving_source = candidate.from == source_center;
        let entering_target = candidate.to == target_center;

        if port(first, source)
            .is_some_and(|metadata| !port_faces(metadata, first.point, second.point, self.overlap))
            || port(second, target).is_some_and(|metadata| {
                !port_faces(metadata, second.point, first.point, self.overlap)
            })
        {
            return Ok(None);
        }
        if !leaving_source
            && !entering_target
            && first.point.x != second.point.x
            && first.point.y != second.point.y
        {
            return Ok(None);
        }
        if !leaving_source
            && !entering_target
            && port(second, source).is_none()
            && port(second, target).is_none()
            && let Some(frames) = &self.frames
            && !frames.can_enter(candidate.to, work)?
        {
            return Ok(None);
        }
        if (port(second, target).is_some() || port(second, source).is_some())
            && self.blocked.contains(&point_key(second.point))
        {
            return Ok(None);
        }

        let mut cost = if leaving_source {
            self.endpoint_penalty(candidate.to, 0)
        } else {
            euclidean(first.point, second.point)
        };
        if self
            .frames
            .as_ref()
            .is_some_and(|frames| frames.leaves_internal_scope(candidate.from, candidate.to))
        {
            cost += self.routing.weights.turn * 4.0;
        }
        if first
            .owners
            .iter()
            .any(|owner| port(second, owner.node).is_some())
        {
            cost += self.routing.weights.turn * 4.0;
        }
        if entering_target {
            cost = self.endpoint_penalty(candidate.from, 1);
        } else if self.routing.is_center[candidate.to] {
            cost = BASICALLY_INFINITY;
        } else if let Some((history, edge)) = &mut self.history {
            match history.passage(edge, candidate, source_center, &self.routing.clusters, work)? {
                Passage::Open => {}
                Passage::Shared => cost = BASICALLY_INFINITY,
                Passage::Crossing => cost += self.routing.weights.crossing,
            }
        } else if !leaving_source {
            // The reference charges one crossing lookup even before any
            // route has occupied the graph.
            step(work)?;
        }

        for (owner, label) in self.routing.labels.iter().enumerate() {
            if owner != source
                && owner != target
                && let Some(label) = label
            {
                step(work)?;
                let [a, b] = graph.links[candidate.link].map(|index| graph.vertices[index].point);
                if label.intersects(a, b) {
                    cost += self.routing.weights.turn;
                }
            }
        }

        if self.is_turn(candidate, first.point, second.point) {
            cost = self.turns.add_to(cost, second.point, work)?;
            for owner in [target, source] {
                if Rectangle::from(&self.routing.nodes[owner]).distance_to_point(first.point)
                    <= TURN_ENDPOINT_CLEARANCE
                {
                    cost += self.routing.weights.turn;
                }
            }
        }
        if !leaving_source
            && !entering_target
            && graph.near_port_owners[candidate.to]
                .iter()
                .any(|owner| self.owners.contains(owner))
        {
            cost += NODE_PROXIMITY_PENALTY;
        }
        Ok(Some(cost))
    }

    fn endpoint_penalty(&self, index: usize, side: usize) -> f64 {
        let vertex = &self.routing.graph.vertices[index];
        let key = point_key(vertex.point);
        let mut penalty =
            if self.clusters.facing_ports.is_none() && self.used.duplicate[side].contains(&key) {
                BASICALLY_INFINITY
            } else {
                1.0
            };
        let owner = self.owners[side];
        let metadata = port(vertex, owner);
        if let Some(facing) = self.clusters.facing_ports {
            let shared = &self.used.cluster_shared[side];
            if !shared.is_empty() && !shared.contains(&key) {
                penalty += 2.0 * self.routing.weights.turn;
            }
            let slots = &self.routing.graph.ports_by_node[owner]
                [..self.routing.port_shape(owner).port_count()];
            if !slots.contains(&index)
                || !metadata.is_some_and(|port| port.sides & facing[side] != 0)
            {
                penalty += 2.0 * self.routing.weights.turn;
            }
        }
        match metadata {
            Some(metadata) if metadata.center => {
                if !self.used.symmetrical.contains(&index) {
                    penalty += 1.0;
                }
            }
            Some(_) => penalty += self.routing.weights.non_center_port,
            None if side == 0 => penalty += self.routing.weights.non_center_port,
            None => {}
        }
        penalty
    }

    fn is_turn(&self, transition: Transition, from: Point, to: Point) -> bool {
        let [source, target] = self.centers;
        transition
            .previous
            .is_some_and(|previous| previous != source)
            && transition.from != source
            && transition.to != target
            && if transition.from_horizontal {
                to.y != from.y
            } else {
                to.x != from.x
            }
    }
}

fn port(vertex: &Vertex, owner: usize) -> Option<&PortOwner> {
    vertex.owners.iter().find(|metadata| metadata.node == owner)
}

fn port_faces(metadata: &PortOwner, port: Point, outside: Point, overlap: bool) -> bool {
    let sides = metadata.sides;
    if sides == 0 {
        return true;
    }
    let [top, left, bottom, right] = [1, 2, 4, 8];
    if overlap {
        return sides & (top | bottom) != 0 && outside.y != port.y
            || sides & (left | right) != 0 && outside.x != port.x;
    }
    sides & top != 0 && outside.y < port.y
        || sides & left != 0 && outside.x < port.x
        || sides & bottom != 0 && outside.y > port.y
        || sides & right != 0 && outside.x > port.x
}

#[cfg(test)]
mod tests;
