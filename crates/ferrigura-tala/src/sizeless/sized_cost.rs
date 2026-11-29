// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placementcost/{edge_length,geometry,flow_continuity}.go
// and internal/layoutgraph/{graph,node}.go.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{FrameAbduction, HerdFence, Work, geometry_order_ranks, preferred_direction};
use crate::layout_graph::{HerdSide, source_views::source_mul_add};
use crate::{Error, Graph, NodeGeometry, Point};

pub(crate) mod clusters;
mod flow;
mod frames;
mod label_counts;
mod node_scorer;
pub(super) mod obstruction;
mod symmetry;
mod table_columns;

pub use frames::FrameDescendant;
use frames::{FrameCosts, RemovedConnection};
use label_counts::LabeledPairs;
use node_scorer::{
    DirectionSetup, NodeEdgeLengthScorer, ScoringState, SweepObstacle, compass_penalty,
};
pub(super) use node_scorer::{NodeScoreOptions, ScoreBound, ScoringChecks};
use obstruction::ObstructionBounds;
pub(super) use table_columns::CROSSING_COST_WEIGHT;
pub(crate) use table_columns::TablePorts;

#[cfg(test)]
mod tests;

const CONNECTED_NODE_GAP: f64 = 60.0;
const TURN_PENALTY_MULTIPLIER: f64 = 0.125;
const DIRECTION_DELTA_FACTOR: f64 = 0.25;
const SIDE_EDGE_SPACING: f64 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum EndpointId {
    Slot(usize),
    Entity(i64),
}

#[derive(Clone, Copy)]
pub(super) struct IncidentEdge {
    index: usize,
    neighbor: usize,
    directed: bool,
    outgoing: bool,
    labeled: bool,
    paired_labels: u32,
}

pub(super) struct SuppressedSpokes {
    edges: Vec<IncidentEdge>,
    connections: Vec<RemovedConnection>,
}

pub(super) struct EdgeCost {
    adjacency: Vec<Vec<IncidentEdge>>,
    source_terminal_captions: Vec<bool>,
    direction: Option<i32>,
    directions: Vec<Option<i32>>,
    cell_size: f64,
    turn_cost: f64,
    turn_cost_used: AtomicBool,
    max_edge_length: f64,
    obstacle_order: Vec<usize>,
    nears: Vec<Vec<usize>>,
    common_uncles: Vec<Vec<usize>>,
    source_common_uncles: Vec<Vec<CommonUncle>>,
    herds: Vec<Option<HerdSide>>,
    herd_fences: [f64; 4],
    fixed_herds: Vec<Option<HerdFence>>,
    frames: Option<FrameCosts>,
    frame_abductions: usize,
    clusters: Vec<Option<clusters::ClusterLink>>,
    scoped_container: bool,
    table_ports: TablePorts,
}

impl EdgeCost {
    pub(super) fn new(
        graph: &Graph,
        nodes: &[NodeGeometry],
        cell_size: f64,
        obstacle_order: &[usize],
    ) -> Result<Self, Error> {
        geometry_order_ranks(nodes.len(), obstacle_order)?;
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
                paired_labels: 0,
            });
            if from != to {
                adjacency[to].push(IncidentEdge {
                    index,
                    neighbor: from,
                    directed,
                    outgoing: reversed,
                    labeled,
                    paired_labels: 0,
                });
            }
            maximum_length = maximum_length
                .max(Bounds::from(&nodes[from]).distance_to(Bounds::from(&nodes[to])));
        }
        let count = u32::try_from(graph.edges.len()).map_err(|_| Error::WorkLimit)?;
        let mut shapes = vec![crate::ovg_seed::PortShape::Square; nodes.len()];
        for node in &graph.nodes {
            if let Some(index) = indices.get(node.id.as_str())
                && let Ok(shape) = crate::layout_graph::Shape::parse(node)
            {
                shapes[*index] = shape.into();
            }
        }
        // The sized phase caches this using the boxes immediately after transition and halves it.
        let turn_cost = TURN_PENALTY_MULTIPLIER * f64::from(count) * maximum_length / 2.0;
        let mut scorer = Self {
            adjacency,
            source_terminal_captions: Vec::new(),
            direction: preferred_direction(graph)?,
            directions: Vec::new(),
            cell_size,
            turn_cost,
            turn_cost_used: AtomicBool::new(false),
            max_edge_length: maximum_length,
            obstacle_order: obstacle_order.to_vec(),
            nears: Vec::new(),
            common_uncles: Vec::new(),
            source_common_uncles: Vec::new(),
            herds: Vec::new(),
            herd_fences: [0.0; 4],
            fixed_herds: Vec::new(),
            frames: None,
            frame_abductions: 0,
            clusters: Vec::new(),
            scoped_container: false,
            table_ports: TablePorts::without_source(shapes),
        };
        scorer.refresh_label_counts();
        Ok(scorer)
    }

    pub(super) fn install_source_table_ports(&mut self, tables: TablePorts) {
        self.table_ports = tables;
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
        self.frame_abductions = 0;
        self.refresh_label_counts();
        Ok(())
    }

    pub(super) fn set_global_proximity(
        &mut self,
        nears: Vec<Vec<usize>>,
        fences: Vec<Option<HerdFence>>,
    ) {
        self.nears = nears;
        self.fixed_herds = fences;
    }

    pub(super) fn set_common_uncles(&mut self, groups: Vec<Vec<usize>>) {
        self.common_uncles = groups;
    }

    pub(super) fn common_uncles(&self, node: usize) -> &[usize] {
        self.common_uncles.get(node).map_or(&[], Vec::as_slice)
    }

    pub(super) fn set_source_common_uncles(&mut self, groups: Vec<Vec<CommonUncle>>) {
        self.source_common_uncles = groups;
    }

    fn has_common_uncles(&self, node: usize) -> bool {
        !self.common_uncles(node).is_empty()
            || self
                .source_common_uncles
                .get(node)
                .is_some_and(|group| !group.is_empty())
    }

    pub(super) fn incident_clusters(
        &self,
        node: usize,
    ) -> impl Iterator<Item = clusters::ClusterLink> + '_ {
        self.adjacency[node]
            .iter()
            .filter_map(|edge| self.clusters.get(edge.index).copied().flatten())
    }

    pub(super) fn cluster_geometry(&self) -> Vec<Option<clusters::ClusterScoringGeometry>> {
        self.clusters
            .iter()
            .map(|link| link.map(clusters::ClusterLink::scoring_geometry))
            .collect()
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
        self.frame_abductions = abductions.len();
        self.refresh_label_counts();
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

    pub(super) fn set_source_proximity(
        &mut self,
        nears: Vec<Vec<usize>>,
        herds: Vec<Option<HerdSide>>,
    ) {
        self.nears = nears;
        if herds.iter().any(Option::is_some) {
            self.fixed_herds.resize(herds.len(), None);
            self.herds = herds;
        }
    }

    pub(super) fn source_herd_fences_mut(&mut self) -> &mut [Option<HerdFence>] {
        &mut self.fixed_herds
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

    pub(super) fn set_scoped_container(&mut self, enclosed: bool) {
        self.scoped_container = enclosed;
    }

    pub(super) fn set_clusters(&mut self, clusters: &[Option<clusters::ClusterLink>]) {
        self.clusters = clusters.to_vec();
        self.refresh_label_counts();
    }

    fn refresh_label_counts(&mut self) {
        // Resolved IDs stay fixed while candidate positions are scored.
        let mut scratch = LabeledPairs::default();
        for (node, incident) in self.adjacency.iter_mut().enumerate() {
            scratch.recount(incident, |slot, edge| {
                let mut ids = self.frames.as_ref().map_or(
                    [EndpointId::Slot(node), EndpointId::Slot(edge.neighbor)],
                    |frames| {
                        frames
                            .connection(node, slot)
                            .endpoint_ids()
                            .map(EndpointId::Entity)
                    },
                );
                if let Some(cluster) = self.clusters.get(edge.index).copied().flatten() {
                    ids[usize::from(cluster.vessel != node)] = EndpointId::Entity(cluster.member);
                }
                ids
            });
        }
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

    pub(super) fn suppress_spokes(&mut self, node: usize, spokes: &[usize]) -> SuppressedSpokes {
        let edges = std::mem::take(&mut self.adjacency[node]);
        let mut removed = Vec::with_capacity(spokes.len());
        for (slot, edge) in edges.iter().copied().enumerate() {
            if spokes.contains(&edge.neighbor) {
                removed.push(slot);
            } else {
                self.adjacency[node].push(edge);
            }
        }
        let connections = self
            .frames
            .as_mut()
            .map_or_else(Vec::new, |frames| frames.remove_connections(node, &removed));
        SuppressedSpokes { edges, connections }
    }

    pub(super) fn restore_incident_edges(&mut self, node: usize, suppressed: SuppressedSpokes) {
        self.adjacency[node] = suppressed.edges;
        if let Some(frames) = &mut self.frames {
            frames.restore_connections(node, suppressed.connections);
        }
    }

    pub(super) fn set_source_terminal_captions(&mut self, large_captions: &[bool]) {
        self.source_terminal_captions = large_captions.to_vec();
    }

    pub(super) fn restore_full_turn_cost(&mut self) {
        self.turn_cost *= 2.0;
    }

    pub(super) fn turn_cost(&self) -> f64 {
        self.turn_cost
    }

    pub(super) fn observe_turn_cost(&self) -> f64 {
        if !self.turn_cost_used.load(Ordering::Relaxed) {
            self.turn_cost_used.store(true, Ordering::Relaxed);
        }
        self.turn_cost
    }

    pub(super) fn cached_turn_cost(&self) -> f64 {
        if self.turn_cost_used.load(Ordering::Relaxed) {
            self.turn_cost
        } else {
            0.0
        }
    }

    pub(super) fn max_edge_length(&self) -> f64 {
        self.max_edge_length
    }

    pub(super) fn scoring_cell_size(&self) -> f64 {
        self.cell_size
    }

    pub(super) fn has_positioned_scoring_topology(&self) -> bool {
        self.frames.as_ref().is_none_or(FrameCosts::restored)
    }

    pub(super) fn add_positioned_frame_reads(&self, node: usize, reads: &mut Vec<usize>) {
        if let Some(frames) = &self.frames {
            frames.add_positioned_term_reads(node, reads);
        }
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
        self.score_with_checks(
            node,
            nodes,
            work,
            NodeScoreOptions::sized(penalize_direction),
            ScoringChecks(None),
        )
    }

    pub(super) fn score_with_checks(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
        options: NodeScoreOptions,
        checks: ScoringChecks<'_>,
    ) -> Result<f64, Error> {
        let mut scorer = NodeEdgeLengthScorer::new(self, node, options);
        scorer.score(nodes, work, checks.0)
    }

    fn authored_direction(&self, node: usize) -> Option<i32> {
        self.directions.get(node).copied().unwrap_or(self.direction)
    }

    pub(super) fn sweep_scorer(&self, node: usize) -> NodeEdgeLengthScorer<'_> {
        NodeEdgeLengthScorer::sweep(self, node, NodeScoreOptions::sized(true))
    }

    fn prepare_direction(&self, node: usize, options: NodeScoreOptions) -> DirectionSetup {
        let direction = self.authored_direction(node);
        let (desired, factor) = match (options.include_sizes, direction) {
            (false, Some(direction)) => (direction, 1.5),
            (true, Some(direction)) => (direction, 6.0),
            (_, None) if !options.penalize_direction => (3, 0.3),
            (_, None) if self.table_ports.source_table(node) => (2, 0.5),
            (include_sizes, None) => self.vessel_flow_preference(node).unwrap_or_else(|| {
                if include_sizes {
                    self.infer_direction(node)
                } else {
                    (3, 0.3)
                }
            }),
        };
        DirectionSetup {
            direction,
            desired,
            factor,
        }
    }

    fn vessel_flow_preference(&self, node: usize) -> Option<(i32, f64)> {
        self.adjacency[node]
            .iter()
            .filter_map(|edge| self.clusters.get(edge.index).copied().flatten())
            .find(|link| link.vessel == node)
            .map(|link| link.arrangement.vessel_flow_preference())
    }

    fn infer_direction(&self, node: usize) -> (i32, f64) {
        let incident = &self.adjacency[node];
        // Only the original, directly connected peers can elect a flow direction.
        let mut labeled_counts: HashMap<_, (u32, u32)> = HashMap::new();
        let mut repeated_label_neighbor = None;
        for (slot, edge) in incident.iter().enumerate() {
            if !edge.labeled
                || edge.neighbor == node
                || self.clusters.get(edge.index).is_some_and(Option::is_some)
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
        if let Some(neighbor) = repeated_label_neighbor {
            let (count, outgoing) = labeled_counts[&neighbor];
            (if outgoing > count / 2 { -2 } else { 2 }, 10.0)
        } else {
            (3, 0.3)
        }
    }

    fn evaluate_sized(
        &self,
        node: usize,
        nodes: &[NodeGeometry],
        work: &mut Work,
        state: ScoringState<'_, '_>,
    ) -> Result<f64, Error> {
        let ScoringState {
            options,
            setup,
            checks,
            mut sweep,
            bound,
        } = state;
        let incident = &self.adjacency[node];
        let nears = self.nears(node);
        work.add(incident.len().saturating_mul(nodes.len() + incident.len()))?;
        let node_bounds = Bounds::from(&nodes[node]);
        let DirectionSetup {
            direction,
            desired,
            factor: direction_factor,
        } = setup;
        let penalize_direction = options.penalize_direction;
        let minimum_gap = if options.enforce_gap {
            self.cell_size
        } else {
            0.0
        };
        let mut total = 0.0;
        for (slot, &edge) in incident.iter().enumerate() {
            checks.at(slot)?;
            let peer_bounds = Bounds::from(&nodes[edge.neighbor]);
            let connected = self
                .frames
                .as_ref()
                .map(|frames| (frames, frames.connection(node, slot)));
            let (bounds, adjacent) =
                connected.map_or((node_bounds, peer_bounds), |(_, edge)| edge.bounds(nodes));
            let cluster = self.clusters.get(edge.index).copied().flatten();
            let scored = cluster.map(|link| link.endpoints(node, bounds, adjacent));
            let Some(relative) = scored.map_or_else(
                || bounds.direction_relative_to(adjacent),
                |[first, second]| first.direction_relative_to(second),
            ) else {
                continue;
            };
            // The sized edge evaluator reads the graph turn cost once the
            // endpoints have a direction, even without a cluster adjustment.
            self.observe_turn_cost();
            let diagonal = (cluster.is_none() && relative.abs() % 2 == 1).then(|| {
                let a = bounds.center();
                let b = adjacent.center();
                (a, b, Point { x: a.x, y: b.y }, Point { x: b.x, y: a.y })
            });
            let columns = self.table_ports.connection(edge.index);
            let between_columns =
                columns.is_some_and(|columns| columns.columns.iter().all(Option::is_some));
            let resolved_ids = connected.map(|(_, connection)| connection.endpoint_ids());
            let table_distance = columns.and_then(|columns| {
                self.table_ports.distance(
                    columns,
                    node,
                    resolved_ids,
                    [bounds, adjacent],
                    self.cell_size,
                )
            });
            let mut distance = if let Some(table_distance) = table_distance {
                table_distance
            } else if let Some((_, _, corner, _)) = diagonal {
                bounds.distance_to(Bounds::point(corner))
                    + adjacent.distance_to(Bounds::point(corner))
                    + self.turn_cost
            } else {
                // The whole vessel contributes the distance and the alignment term.
                bounds.placement_distance(adjacent)
            };
            let partial = total + distance;
            if bound.is_some_and(|bound| bound.discards(partial)) {
                work.add(nears.len())?;
                return Ok(partial);
            }
            let mut envelope = ObstructionBounds::new(Some(bounds))
                .including(ObstructionBounds::new(Some(adjacent)));
            if let Some([first, second]) = scored {
                envelope = envelope
                    .including(ObstructionBounds::new(Some(first)))
                    .including(ObstructionBounds::new(Some(second)));
            }
            let cached = sweep.as_deref_mut().map(|sweep| {
                sweep.obstacles(slot, incident.len(), || match connected {
                    Some((frames, connection)) => connection
                        .obstacle_bodies()
                        .map(|body| {
                            if frames.travels_with(body, node) {
                                SweepObstacle::Moving(body)
                            } else {
                                SweepObstacle::Fixed(body.bounds(nodes))
                            }
                        })
                        .collect(),
                    None => self
                        .obstacle_order
                        .iter()
                        .copied()
                        .filter(|&owner| owner != node && owner != edge.neighbor)
                        .map(|owner| SweepObstacle::Fixed(Bounds::from(&nodes[owner])))
                        .collect(),
                })
            });
            let obstacles = || {
                let plain_frames = if cached.is_none() { connected } else { None };
                (cached.is_none() && connected.is_none())
                    .then(|| {
                        checks.obstacles(0, self.obstacle_order.iter().copied(), |index| {
                            if index == node || index == edge.neighbor {
                                return None;
                            }
                            let body = &nodes[index];
                            (!envelope.excludes_geometry(
                                Some(Point {
                                    x: body.x,
                                    y: body.y,
                                }),
                                body.width,
                                body.height,
                            ))
                            .then(|| Bounds::from(body))
                        })
                    })
                    .into_iter()
                    .flatten()
                    .chain(
                        plain_frames
                            .into_iter()
                            .flat_map(|(_, edge)| edge.obstacles(nodes, checks))
                            .filter(move |body| match body {
                                Ok(body) => !envelope.excludes(Some(*body)),
                                Err(_) => true,
                            }),
                    )
                    .chain(cached.into_iter().flatten().filter_map(|obstacle| {
                        let body = obstacle.bounds(nodes);
                        (!envelope.excludes(Some(body))).then_some(Ok(body))
                    }))
            };
            if !between_columns {
                if let Some(cluster) = cluster {
                    let [first, second] = scored.expect("cluster endpoints are available");
                    let [start, end] = clusters::route_segment(first, second, relative);
                    for obstacle in obstacles() {
                        if obstacle?.blocks(start, end) {
                            distance += 2.0 * self.turn_cost;
                            break;
                        }
                    }
                    distance = cluster.penalized_distance(
                        node,
                        [bounds, adjacent],
                        relative,
                        nodes,
                        self.turn_cost,
                        distance,
                    );
                } else if let Some((a, b, corner_a, corner_b)) = diagonal {
                    let mut blocked_a = false;
                    let mut blocked_b = false;
                    for obstacle in obstacles() {
                        let obstacle = obstacle?;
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
                            obstacle.map(|obstacle| {
                                if horizontal {
                                    obstacle.transposed()
                                } else {
                                    obstacle
                                }
                            })
                        }),
                    )?;
                    distance += self.turn_cost * f64::from(blocked_turns);
                }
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
            if distance <= minimum_gap {
                distance = minimum_gap;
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
                let delta = compass_penalty(desired, compass, edge.directed);
                distance += direction_factor * delta * self.cell_size * DIRECTION_DELTA_FACTOR;
            }
            let horizontal = relative.abs() == 2;
            if self.source_terminal_captions.get(edge.index) == Some(&true) {
                if !horizontal {
                    distance = source_mul_add(10.0, self.observe_turn_cost(), distance);
                }
            } else if edge.paired_labels > 2
                && (!penalize_direction || desired.rem_euclid(4) != 0)
                && !horizontal
            {
                distance += f64::from(edge.paired_labels) * self.turn_cost;
            }
            total += distance;
            if bound.is_some_and(|bound| bound.discards(total)) {
                work.add(nears.len())?;
                return Ok(total);
            }
        }
        work.add(nears.len())?;
        let mut near_distance = f64::INFINITY;
        for (index, &near) in nears.iter().enumerate() {
            checks.at(index)?;
            near_distance = near_distance.min(node_bounds.distance_to(Bounds::from(&nodes[near])));
        }
        if !nears.is_empty() {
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
        if self.has_common_uncles(node) {
            total += self.uncle_cost(node, nodes, self.cell_size, work)?;
        }
        checks.check()?;
        Ok(total + self.flow_continuity(node, nodes))
    }
    fn uncle_cost(
        &self,
        node: usize,
        positions: &[NodeGeometry],
        scale: f64,
        work: &mut Work,
    ) -> Result<f64, Error> {
        let geometry = |index| {
            let body: &NodeGeometry = &positions[index];
            (Bounds::from(body), [body.width, body.height])
        };
        if let Some(group) = self.source_common_uncles.get(node) {
            return source_uncle_penalty(group, scale, geometry, work);
        }
        uncle_penalty(self.common_uncles(node), scale, geometry, work)
    }
}

pub(super) fn opposite(direction: i32) -> i32 {
    (direction + 7).rem_euclid(8) - 3
}

fn measured_center(node: &NodeGeometry) -> Point {
    Point {
        x: node.x + node.width / 2.0,
        y: node.y + node.height / 2.0,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

#[derive(Clone, Copy)]
pub(crate) enum CommonUncle {
    Local(usize),
    Outside {
        origin: Option<Point>,
        size: [f64; 2],
    },
}

// D2 internal/placementcost/axis.go uses the real body sizes even during
// sizeless search. A pair scores zero only when its boxes are diagonal.
pub(super) fn axis_score(
    adjacent: &[usize],
    geometry: impl Fn(usize) -> (Bounds, [f64; 2]),
) -> f64 {
    axis_score_at(adjacent.len(), |index| {
        let (bounds, size) = geometry(adjacent[index]);
        (Some(bounds), size)
    })
}

fn axis_score_at(count: usize, geometry: impl Fn(usize) -> (Option<Bounds>, [f64; 2])) -> f64 {
    let direction = |first: Option<Bounds>, second: Option<Bounds>| {
        first
            .zip(second)
            .and_then(|(first, second)| first.direction_relative_to(second))
    };
    match count {
        0 | 1 => return 1.0,
        2 => {
            return f64::from(
                !direction(geometry(0).0, geometry(1).0).is_some_and(|angle| angle.abs() % 2 == 1),
            );
        }
        _ => {}
    }
    for across in [1, 0] {
        let largest = (0..count)
            .reduce(|old, index| {
                if geometry(index).1[across] > geometry(old).1[across] {
                    index
                } else {
                    old
                }
            })
            .expect("at least three siblings");
        let (Some(anchor), sizes) = geometry(largest) else {
            return 0.0;
        };
        let others = || (0..count).filter(|&index| index != largest);
        let aligned = |index| {
            let direction = direction(geometry(index).0, Some(anchor));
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
            let neighbor = neighbor.expect("aligned sibling has a position");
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
        let count = u32::try_from(count - 1).expect("validated sibling count");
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
    score_uncle_penalty(
        siblings.len(),
        scale,
        || axis_score(siblings, geometry),
        work,
    )
}

pub(super) fn source_uncle_penalty(
    siblings: &[CommonUncle],
    scale: f64,
    geometry: impl Fn(usize) -> (Bounds, [f64; 2]),
    work: &mut Work,
) -> Result<f64, Error> {
    score_uncle_penalty(
        siblings.len(),
        scale,
        || {
            axis_score_at(siblings.len(), |index| match siblings[index] {
                CommonUncle::Local(index) => {
                    let (bounds, size) = geometry(index);
                    (Some(bounds), size)
                }
                CommonUncle::Outside { origin, size } => (
                    origin.map(|point| Bounds::rectangle(point, size[0], size[1])),
                    size,
                ),
            })
        },
        work,
    )
}

fn score_uncle_penalty(
    count: usize,
    scale: f64,
    score: impl FnOnce() -> f64,
    work: &mut Work,
) -> Result<f64, Error> {
    if count < 2 {
        return Ok(0.0);
    }
    work.add(count)?;
    let count = u32::try_from(count - 1).map_err(|_| Error::WorkLimit)?;
    Ok(scale * (1.0 - score()) * f64::from(count))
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
        crate::layout_graph::geometry::segment_intersects_box(
            Some(a),
            Some(b),
            Some([[self.left, self.right], [self.top, self.bottom]]),
        )
    }
}

fn orthogonal_detour_turns(
    upper: Bounds,
    lower: Bounds,
    obstacles: impl Iterator<Item = Result<Bounds, Error>>,
) -> Result<u32, Error> {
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
        let obstacle = obstacle?;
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
            return Ok(2);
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
            return Ok(2);
        }
    }
    Ok(u32::from(straight_blocked))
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
