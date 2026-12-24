// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use std::f64::consts::PI;

use super::super::shape_fit::source_atan2;
use super::{Error, GraphArena, SourceRouteWork, ViewId, cost::estimate_route_cost};
use crate::Point;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::geometry::Box;
use crate::layout_graph::{
    geometry::RouteEndpoint,
    geometry::{go_max, segment_intersects_box},
};
use crate::{
    node_shape::D2ShapeKind,
    ovg_seed::{point_key, slingshot::Orientation},
};

mod labels;
mod overlap;

pub(super) const NON_ORTHOGONAL_FACTOR: f64 = 4.0;
const AXIS_ALIGNMENT_TOLERANCE: f64 = 1.0;
const MIN_STRAIGHT_EDGE_ANGLE: f64 = 30.0;

pub(crate) struct SourceStraightLine {
    pub(crate) points: [Point; 2],
    pub(crate) cost: f64,
}

type PortEdges = FastHashMap<(u64, u64), Vec<usize>>;

impl GraphArena {
    /// Searches the literal source-facing snap-port product. Separate paths
    /// override peer routes only for positioning their endpoint labels.
    pub(crate) fn source_route_line(
        &mut self,
        view: ViewId,
        edge: usize,
        all_edges: &[usize],
        label_paths: Option<&[&[Point]]>,
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<SourceStraightLine>, Error> {
        let mut costs = LineCosts::default();
        let result = self.search_source_route_line(
            view,
            edge,
            LinePeers {
                slots: all_edges,
                geometry: None,
                label_paths,
            },
            &mut costs,
            work,
        );
        if let Some((view, turn)) = costs.turn {
            self.view_mut(view).routing_costs_mut().turn = turn;
        }
        if let Some(value) = costs.non_center {
            self.view_mut(view).routing_costs_mut().non_center_port = value;
        }
        result
    }

    pub(super) fn source_worker_route_line(
        &self,
        view: ViewId,
        edge: usize,
        slots: &[usize],
        paths: &[&[Point]],
        quick: bool,
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<SourceStraightLine>, Error> {
        let peers = LinePeers {
            slots,
            geometry: quick.then(|| slots.iter().copied().zip(paths.iter().copied()).collect()),
            label_paths: (!quick).then_some(paths),
        };
        self.search_source_route_line(view, edge, peers, &mut LineCosts::default(), work)
    }

    fn search_source_route_line(
        &self,
        view: ViewId,
        edge: usize,
        peers: LinePeers<'_>,
        costs: &mut LineCosts,
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<SourceStraightLine>, Error> {
        work.step()?;
        let record = &self.ordered_graph.edges[edge];
        let owners = [record.from, record.to];
        let (Some(from), Some(to)) = (self.node_box(owners[0])?, self.node_box(owners[1])?) else {
            return Ok(None);
        };
        let orientations = [
            Orientation::between_boxes(from, to),
            Orientation::between_boxes(to, from),
        ];
        if orientations.contains(&Orientation::Overlap) {
            return Ok(None);
        }
        let [launch, land] = [
            self.line_ports(owners[0], from, orientations[0])?,
            self.line_ports(owners[1], to, orientations[1])?,
        ];
        let [mut from_occupants, mut to_occupants] = [
            self.line_port_edges(owners[0], &peers, work)?,
            self.line_port_edges(owners[1], &peers, work)?,
        ];
        for occupancy in [&mut from_occupants, &mut to_occupants] {
            for occupants in occupancy.values_mut() {
                for _ in occupants.iter() {
                    work.step()?;
                }
                occupants.retain(|&index| index != edge);
            }
        }
        let cluster_members = self.line_cluster_members(view, owners, work)?;
        let label_nodes = if self.source_has_route_captions(edge) {
            self.source_route_caption_nodes(view, owners, work)?
        } else {
            Vec::new()
        };
        let positioned_labels = self.line_peer_labels(edge, &peers, work)?;
        let mut selector = LineSelector {
            arena: self,
            view,
            edge,
            owners,
            bodies: [from, to],
            orientations,
            peers,
            costs,
            occupants: [from_occupants, to_occupants],
            cluster_members,
            label_nodes,
            positioned_labels,
        };
        selector.select(launch, land, work)
    }

    fn line_ports(
        &self,
        node: usize,
        body: Box,
        orientation: Orientation,
    ) -> Result<LinePorts, Error> {
        let kind = self.source_shape_kind(node);
        let columns = if kind == D2ShapeKind::Table {
            u16::try_from(self.node_state[node].table_columns).map_err(|_| Error::WorkLimit)?
        } else {
            0
        };
        let (groups, centers) = kind.source_snap_ports(body.width, body.height, columns);
        let mut centered = FastHashSet::default();
        let mut slots = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let mut port_index = 0;
        for (group, slots) in groups.into_iter().zip(&mut slots) {
            for [x, y] in group.values() {
                let point = Point {
                    x: body.x + (body.width * x).round(),
                    y: body.y + (body.height * y).round(),
                };
                if centers.contains(&port_index) && !point.x.is_nan() && !point.y.is_nan() {
                    centered.insert(point_key(point));
                }
                slots.push(point);
                port_index += 1;
            }
        }
        let facing = match orientation {
            Orientation::TopLeft => &[2usize, 3][..],
            Orientation::TopRight => &[2, 1],
            Orientation::BottomLeft => &[0, 3],
            Orientation::BottomRight => &[0, 1],
            Orientation::Top => &[2],
            Orientation::Bottom => &[0],
            Orientation::Left => &[3],
            Orientation::Right => &[1],
            Orientation::Overlap => &[],
        };
        let facing = facing
            .iter()
            .flat_map(|&side| slots[side].iter().copied())
            .collect();
        Ok(LinePorts { facing, centered })
    }

    fn line_port_edges(
        &self,
        owner: usize,
        peers: &LinePeers<'_>,
        work: &mut impl SourceRouteWork,
    ) -> Result<PortEdges, Error> {
        let mut ports = PortEdges::default();
        for &index in peers.slots {
            work.step()?;
            let edge = &self.ordered_graph.edges[index];
            let path = peers.path(self, index);
            let port = if edge.from == owner {
                path.first()
            } else if edge.to == owner {
                path.last()
            } else {
                None
            };
            if let Some(&port) = port {
                ports.entry(point_key(port)).or_default().push(index);
            }
        }
        Ok(ports)
    }

    pub(super) fn line_cluster_members(
        &self,
        view: ViewId,
        owners: [usize; 2],
        work: &mut impl SourceRouteWork,
    ) -> Result<[FastHashSet<usize>; 2], Error> {
        let mut peers = [FastHashSet::default(), FastHashSet::default()];
        for &cluster in self.clusters(view).values() {
            work.step()?;
            let members = &self.cluster_records[cluster.0].nodes;
            let mut found = [false, false];
            for &member in members {
                work.step()?;
                for end in 0..2 {
                    found[end] |= member == owners[end];
                }
            }
            for end in 0..2 {
                if found[end] {
                    for &member in members {
                        work.step()?;
                        if member != owners[end] {
                            peers[end].insert(member);
                        }
                    }
                }
            }
        }
        Ok(peers)
    }
}

struct LinePorts {
    facing: Vec<Point>,
    centered: FastHashSet<(u64, u64)>,
}

struct LinePeers<'a> {
    slots: &'a [usize],
    geometry: Option<FastHashMap<usize, &'a [Point]>>,
    label_paths: Option<&'a [&'a [Point]]>,
}

impl<'a> LinePeers<'a> {
    fn path(&self, arena: &'a GraphArena, edge: usize) -> &'a [Point] {
        self.geometry
            .as_ref()
            .and_then(|paths| paths.get(&edge).copied())
            .unwrap_or_else(|| arena.port_path(edge))
    }
}

#[derive(Default)]
struct LineCosts {
    turn: Option<(ViewId, f64)>,
    non_center: Option<f64>,
}

struct LineSelector<'a> {
    arena: &'a GraphArena,
    view: ViewId,
    edge: usize,
    owners: [usize; 2],
    bodies: [Box; 2],
    orientations: [Orientation; 2],
    peers: LinePeers<'a>,
    costs: &'a mut LineCosts,
    occupants: [PortEdges; 2],
    cluster_members: [FastHashSet<usize>; 2],
    label_nodes: Vec<usize>,
    positioned_labels: Vec<super::route_caption_cost::SourceRouteCaption>,
}

impl LineSelector<'_> {
    fn select(
        &mut self,
        launch: LinePorts,
        land: LinePorts,
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<SourceStraightLine>, Error> {
        let mut best = None;
        let mut lowest = f64::INFINITY;
        for from in launch.facing {
            work.step()?;
            let Some(from_cost) = self.port_cost(from, 0, work)? else {
                continue;
            };
            for &to in &land.facing {
                work.step()?;
                let Some(to_cost) = self.port_cost(to, 1, work)? else {
                    continue;
                };
                let points = [from, to];
                if self.hits_node(points, work)? {
                    continue;
                }
                let mut others = Vec::new();
                for &other in self.peers.slots {
                    work.step()?;
                    if other != self.edge {
                        others.push(other);
                    }
                }
                if !self.line_may_overlap(points, &others, work)? {
                    continue;
                }
                let route_cost = estimate_route_cost(
                    &points,
                    None,
                    &others,
                    |edge| self.peers.path(self.arena, edge),
                    work,
                )?;
                let mut cost = from_cost + to_cost + route_cost;
                if from.x != to.x
                    && from.y != to.y
                    && (from.x - to.x).abs() >= AXIS_ALIGNMENT_TOLERANCE
                    && (from.y - to.y).abs() >= AXIS_ALIGNMENT_TOLERANCE
                {
                    cost *= NON_ORTHOGONAL_FACTOR;
                }
                if self
                    .orientations
                    .into_iter()
                    .any(|orientation| sharp_angle(points, orientation))
                {
                    continue;
                }
                for (centers, point) in [(&launch.centered, from), (&land.centered, to)] {
                    if !centers.contains(&point_key(point)) {
                        cost += *self.costs.non_center.get_or_insert_with(|| {
                            self.arena.source_non_center_port_cost_value(self.view)
                        });
                    }
                }
                for end in 0..2 {
                    if let Some(label) = self
                        .arena
                        .source_position_route_caption(self.edge, end, &points)?
                    {
                        cost += self.positioned_label_cost(&label, &others, work)?;
                    }
                }
                if cost < lowest {
                    lowest = cost;
                    best = Some(SourceStraightLine { points, cost });
                }
            }
        }
        Ok(best)
    }

    fn port_cost(
        &self,
        port: Point,
        end: usize,
        work: &mut impl SourceRouteWork,
    ) -> Result<Option<f64>, Error> {
        let Some(occupants) = self.occupants[end].get(&point_key(port)) else {
            return Ok(Some(0.0));
        };
        if occupants.is_empty() || port.x.is_nan() || port.y.is_nan() {
            return Ok(Some(0.0));
        }
        let owner = self.owners[end];
        for &other in occupants {
            work.step()?;
            let other = &self.arena.ordered_graph.edges[other];
            let endpoints = [other.from, other.to];
            if endpoints == self.owners || [endpoints[1], endpoints[0]] == self.owners {
                return Ok(None);
            }
        }
        let arrow = self.arena.port_arrowhead(RouteEndpoint {
            edge: self.edge,
            reverse: end == 1,
        });
        for &other in occupants {
            work.step()?;
            let record = &self.arena.ordered_graph.edges[other];
            let reverse = if end == 0 {
                record.from != owner
            } else {
                record.to == owner
            };
            if self.arena.port_arrowhead(RouteEndpoint {
                edge: other,
                reverse,
            }) != arrow
            {
                return Ok(None);
            }
        }
        if end == 0 && (arrow.is_empty() || arrow == "none") {
            return Ok(Some(0.0));
        }
        let body = self.bodies[end];
        let extent = match self.orientations[end] {
            Orientation::Top | Orientation::Bottom => body.width,
            Orientation::Left | Orientation::Right => body.height,
            _ => go_max(body.width, body.height),
        };
        Ok(Some(extent / 2.0))
    }

    fn hits_node(
        &self,
        [from, to]: [Point; 2],
        work: &mut impl SourceRouteWork,
    ) -> Result<bool, Error> {
        for &node in &self.arena.view(self.view).nodes {
            work.step()?;
            if self
                .owners
                .into_iter()
                .any(|end| self.arena.is_descendant_of(end, node))
            {
                continue;
            }
            work.step()?;
            let bounds = self
                .arena
                .node_box(node)?
                .map(|body| [[body.x, body.right()], [body.y, body.bottom()]]);
            if segment_intersects_box(Some(from), Some(to), bounds) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn sharp_angle([from, to]: [Point; 2], orientation: Orientation) -> bool {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let angle = match orientation {
        Orientation::Top | Orientation::Bottom => source_atan2(dy, dx),
        Orientation::Left | Orientation::Right => source_atan2(dx, dy),
        _ => return false,
    };
    let angle = (180.0 * angle / PI).abs();
    let angle = if angle > 90.0 { 180.0 - angle } else { angle };
    angle < MIN_STRAIGHT_EDGE_ANGLE
}
