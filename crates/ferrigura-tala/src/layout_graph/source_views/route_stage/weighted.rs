// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_edge_router.go (search and bestRoute).

use std::collections::HashSet;

use super::ovg::{ports::SourceOvg, source_ovg_distance};
use super::route_search_work::SourceRouteSearchWork;
use super::{Error, GraphArena, SourceRouteWork, ViewId};
use crate::fast_hash::FastHashSet;
use crate::geometry::Box;
use crate::layout_graph::source_views::RoutingCosts;
use crate::ovg_seed::search::{
    BASICALLY_INFINITY, RouterSearchScratch, SearchRoute, Transition, TurnPolicy, WeightedPolicy,
    ideal_turn_axes,
};
use crate::ovg_seed::{PortOwner, RouteScan, point_key, slingshot::Orientation};
use crate::{NodeGeometry, Point};

mod endpoints;
mod node_labels;
use endpoints::{RouteEndpoints, fixed_overlaps};
use node_labels::NodeLabelBoxes;

type RouteWork<'w, 'a, 's, 'c> = SourceRouteSearchWork<'w, 'a, 's, 'c>;

pub(crate) struct HistoryRoute<'a> {
    pub(crate) edge: usize,
    pub(crate) vertices: &'a [Option<usize>],
    pub(crate) ports: [Point; 2],
}

/// The per-flavor history owns route identity and visibility-link indexes.
/// Weighted search queries those indexes in the same order as the Go router.
pub(crate) trait WeightedHistory {
    fn routes_at(&self, slot: usize) -> &[usize];
    fn route(&self, index: usize) -> HistoryRoute<'_>;
    fn overlapping_routes(&self, link: usize) -> &[usize];
    fn nearby_link(&self, link: usize) -> bool;
    fn crossed_link(&self, link: usize) -> bool;

    fn blocks_traversal(
        &mut self,
        router: &WeightedRouter<'_>,
        directed: bool,
        link: usize,
        ends: [usize; 2],
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<bool, Error>;

    fn positioned_labels_penalty(
        &self,
        router: &WeightedRouter<'_>,
        link: usize,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<f64, Error>;

    fn arrowhead_penalty(
        &self,
        router: &WeightedRouter<'_>,
        edge: usize,
        side: usize,
        points: [Point; 2],
        non_ancestors: &[usize],
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<f64, Error>;
}

pub(crate) struct WeightedRouter<'a> {
    pub(crate) arena: &'a GraphArena,
    pub(crate) view: ViewId,
    pub(crate) ovg: &'a SourceOvg,
    pub(crate) costs: RoutingCosts,
}

#[derive(Default)]
pub(crate) struct WeightedState {
    scratch: RouterSearchScratch,
    fixed_overlaps: Option<FastHashSet<usize>>,
    node_labels: Option<NodeLabelBoxes>,
    occupied: Vec<usize>,
    overlapping: Vec<usize>,
}

impl WeightedRouter<'_> {
    /// Runs the weighted branch after the source shortcut has declined the edge.
    pub(crate) fn search(
        &self,
        edge: usize,
        columns: [Option<usize>; 2],
        node_label_count: usize,
        state: &mut WeightedState,
        history: &mut impl WeightedHistory,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<Option<SearchRoute>, Error> {
        let body = &self.arena.ordered_graph.edges[edge];
        let owners = [body.from, body.to];
        let [source, target] = owners.map(|node| {
            self.ovg
                .centers
                .get(&node)
                .copied()
                .ok_or(Error::InvalidGraph)
        });
        let centers = [source?, target?];
        let [from, to] = centers.map(|slot| self.ovg.states[slot].index);
        if self.ovg.active.get(from) != Some(&centers[0])
            || self.ovg.active.get(to) != Some(&centers[1])
        {
            return Err(Error::InvalidGraph);
        }
        let scratch = state.scratch.get();
        scratch.prepare(self.ovg.active.len(), work)?;
        let ends = RouteEndpoints::new(self, edge, owners, centers, columns, history, work)?;
        if state.fixed_overlaps.is_none() {
            state.fixed_overlaps = Some(fixed_overlaps(self, work)?);
        }
        let [a, b] = ends.bodies.map(geometry);
        let axes = ideal_turn_axes(&a, &b);
        let turns = TurnPolicy {
            axes: &axes,
            cost: self.costs.turn,
            even_arranged_source_cluster: ends.even_cluster,
        };
        state.occupied.clear();
        state.overlapping.clear();
        let mut policy = EdgePolicy {
            router: self,
            ends,
            edge,
            history,
            turns: &turns,
            fixed_overlaps: state.fixed_overlaps.as_ref().expect("cached overlaps"),
            occupied: &mut state.occupied,
            overlapping: &mut state.overlapping,
            occupied_shareable: true,
            node_label_count,
            node_labels: state.node_labels.as_mut(),
        };
        let mut result = scratch.walk_prepared(self.ovg, [from, to], &turns, work, &mut policy)?;
        if let Some(result) = &mut result {
            for vertex in &mut result.vertices {
                *vertex = self.ovg.active[*vertex];
            }
        }
        Ok(result)
    }

    pub(super) fn vertex_point(&self, slot: usize) -> Point {
        self.ovg.vertices[slot].point
    }

    fn overlaps_routes(
        &self,
        edge: usize,
        other: &[usize],
        clusters: &[HashSet<usize>; 2],
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<bool, Error> {
        if other.is_empty() && work.has_signal() {
            RouteScan::check(work)?;
            return Ok(true);
        }
        self.arena
            .source_edges_can_overlap(edge, other, clusters, work)
    }

    fn descends(
        &self,
        descendant: Option<usize>,
        ancestor: usize,
        work: &mut impl SourceRouteWork,
    ) -> Result<bool, Error> {
        match descendant {
            Some(node) => self
                .arena
                .is_source_route_descendant_with(node, ancestor, || work.step()),
            None => {
                work.step()?;
                Ok(false)
            }
        }
    }
}

struct EdgePolicy<'a, H> {
    router: &'a WeightedRouter<'a>,
    ends: RouteEndpoints,
    edge: usize,
    history: &'a mut H,
    turns: &'a TurnPolicy<'a>,
    fixed_overlaps: &'a FastHashSet<usize>,
    occupied: &'a mut Vec<usize>,
    overlapping: &'a mut Vec<usize>,
    occupied_shareable: bool,
    node_label_count: usize,
    node_labels: Option<&'a mut NodeLabelBoxes>,
}

impl<H: WeightedHistory> WeightedPolicy<RouteWork<'_, '_, '_, '_>> for EdgePolicy<'_, H> {
    fn begin_node(
        &mut self,
        index: usize,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<(), Error> {
        let node = self.router.ovg.active[index];
        self.occupied.clear();
        if !self.ends.centers.contains(&node) {
            for &route in self.history.routes_at(node) {
                RouteScan::step(work)?;
                self.occupied.push(self.history.route(route).edge);
            }
        }
        self.occupied_shareable =
            self.router
                .overlaps_routes(self.edge, self.occupied, &self.ends.clusters, work)?;
        Ok(())
    }

    fn before_reconstruct(&mut self, work: &mut RouteWork<'_, '_, '_, '_>) -> Result<(), Error> {
        work.bind()
    }

    fn transition(
        &mut self,
        transition: Transition,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<Option<f64>, Error> {
        let [from, to] =
            [transition.from, transition.to].map(|index| self.router.ovg.active[index]);
        let previous = transition
            .previous
            .map(|index| self.router.ovg.active[index]);
        let [source, target] = self.ends.centers;
        let [owner, destination] = self.ends.owners;
        let [start, end] = [from, to].map(|slot| self.router.vertex_point(slot));
        let from_owners = &self.router.ovg.vertices[from].owners;
        let to_owners = &self.router.ovg.vertices[to].owners;
        let source_role = if from_owners.is_empty() {
            None
        } else {
            from_owners.iter().find(|role| role.node == owner)
        };
        let (target_role, to_source_port) = if to_owners.is_empty() {
            (None, None)
        } else {
            (
                to_owners.iter().find(|role| role.node == destination),
                to_owners.iter().find(|role| role.node == owner),
            )
        };
        let target_is_port = target_role.is_some();
        if source_role
            .is_some_and(|role| !direction_allowed(role.sides, start, end, self.ends.overlap))
            || target_role.is_some_and(|role| {
                self.ends.blocked[1].contains(&point_key(end))
                    || !direction_allowed(role.sides, end, start, self.ends.overlap)
            })
        {
            return Ok(None);
        }
        let states = &self.router.ovg.states;
        let target_container = states[to].container;
        if from != source
            && to != target
            && to_source_port.is_none()
            && !target_is_port
            && let Some(container) = target_container
        {
            let a = self
                .router
                .descends(self.ends.parents[0], container, work)?;
            let b = self
                .router
                .descends(self.ends.parents[1], container, work)?;
            if !a && !b && !self.fixed_overlaps.contains(&container) {
                return Ok(None);
            }
        }
        if to != target && from != source && end.x != start.x && end.y != start.y {
            return Ok(None);
        }
        if to_source_port.is_some() && self.ends.blocked[0].contains(&point_key(end)) {
            return Ok(None);
        }
        let shared_boundary = self.ends.parents[0].is_some()
            && self.ends.parents[0] == self.ends.parents[1]
            && !self.ends.share_ancestry;
        let costs = self.router.costs;
        let mut distance = if from == source {
            self.port_cost(0, to, to_source_port)
        } else {
            self.router.ovg.edges[transition.link].distance
        };
        if shared_boundary
            && target_container != self.ends.parents[0]
            && states[from].container != target_container
        {
            distance += costs.turn * 4.0;
        }
        if !from_owners.is_empty()
            && !to_owners.is_empty()
            && from_owners
                .iter()
                .any(|role| to_owners.iter().any(|other| other.node == role.node))
        {
            distance += costs.turn * 4.0;
        }
        if to == target {
            let from_dest_role = if from_owners.is_empty() {
                None
            } else {
                from_owners.iter().find(|role| role.node == destination)
            };
            distance = self.port_cost(1, from, from_dest_role);
        } else if states[to].center {
            distance = BASICALLY_INFINITY;
        } else {
            distance = self.history_cost(transition.link, [from, to], distance, work)?;
        }
        let label_penalty =
            self.history
                .positioned_labels_penalty(self.router, transition.link, work)?;
        distance += label_penalty;
        if self.node_label_count != 0 {
            RouteScan::steps(work, self.node_label_count)?;
            if let Some(labels) = &mut self.node_labels {
                for &node in labels.hits(Some(transition.link), [start, end]) {
                    if node != owner && node != destination {
                        distance += costs.turn;
                    }
                }
            }
        }
        for (side, is_port) in [source_role.is_some(), target_is_port]
            .into_iter()
            .enumerate()
        {
            if is_port && self.ends.arrow_labels[side] {
                distance += self.history.arrowhead_penalty(
                    self.router,
                    self.edge,
                    side,
                    [start, end],
                    &self.ends.non_ancestors,
                    work,
                )?;
            }
        }
        if previous.is_some_and(|last| last != source) && to != target && from != source {
            let turns = if transition.from_horizontal {
                start.y != end.y
            } else {
                start.x != end.x
            };
            if turns {
                distance = self.turns.add_to(distance, end, work)?;
                if !self.ends.share_ancestry {
                    for body in self.ends.bodies.into_iter().rev() {
                        if boundary_distance(start, body) <= 20.0 {
                            distance += costs.turn;
                        }
                    }
                }
            }
        }
        if from != source
            && to != target
            && !states[to].near.is_empty()
            && self
                .ends
                .owners
                .iter()
                .any(|owner| states[to].near.contains(owner))
        {
            distance += 1.0;
        }
        Ok(Some(distance))
    }
}

impl<H: WeightedHistory> EdgePolicy<'_, H> {
    fn port_cost(&self, end: usize, slot: usize, role: Option<&PortOwner>) -> f64 {
        let key = point_key(self.router.vertex_point(slot));
        let costs = self.router.costs;
        let mut cost = 1.0;
        if !self.ends.allow_sharing[end] && self.ends.duplicate_ports[end].contains(&key) {
            cost = BASICALLY_INFINITY;
        }
        if !self.ends.shared_ports[end].is_empty() && !self.ends.shared_ports[end].contains(&key) {
            cost += 2.0 * costs.turn;
        }
        if self.ends.prefer_facing && !self.ends.facing[end].contains(&key) {
            cost += 2.0 * costs.turn;
        }
        if end == 0 || role.is_some() {
            if !role.is_some_and(|role| role.center) {
                cost += costs.non_center_port;
            } else if !self.ends.symmetrical.contains(&slot) {
                cost += 1.0;
            }
        }
        cost
    }

    fn history_cost(
        &mut self,
        link: usize,
        [from, to]: [usize; 2],
        cost: f64,
        work: &mut RouteWork<'_, '_, '_, '_>,
    ) -> Result<f64, Error> {
        let source = self.ends.centers[0];
        let interior = !self.ends.centers.contains(&from);
        let mut blocked = false;
        self.overlapping.clear();
        if interior {
            for &route in self.history.overlapping_routes(link) {
                RouteScan::step(work)?;
                self.overlapping.push(self.history.route(route).edge);
            }
            blocked = !self.router.overlaps_routes(
                self.edge,
                self.overlapping,
                &self.ends.clusters,
                work,
            )?;
            if !blocked {
                blocked = self.history.blocks_traversal(
                    self.router,
                    self.ends.directed,
                    link,
                    [from, to],
                    work,
                )?;
            }
        }
        let occupied = !self.occupied.is_empty();
        let to_occupied = !blocked && interior && !self.history.routes_at(to).is_empty();
        if !blocked && !occupied && !to_occupied && from != source {
            blocked = self.history.nearby_link(link);
        }
        if blocked {
            return Ok(self.ends.sharing_cost);
        }
        let mut crosses = occupied && !to_occupied && !self.occupied_shareable;
        if !crosses && from != source {
            RouteScan::step(work)?;
            crosses = self.history.crossed_link(link);
        }
        Ok(if crosses {
            cost + self.router.costs.crossing
        } else {
            cost
        })
    }
}

fn direction_allowed(sides: u8, port: Point, outward: Point, overlap: bool) -> bool {
    if sides == 0 {
        return true;
    }
    if overlap {
        return sides & 0b0101 != 0 && port.y != outward.y
            || sides & 0b1010 != 0 && port.x != outward.x;
    }
    sides & 1 != 0 && outward.y < port.y
        || sides & 2 != 0 && outward.x < port.x
        || sides & 4 != 0 && outward.y > port.y
        || sides & 8 != 0 && outward.x > port.x
}

fn boundary_distance(point: Point, body: Box) -> f64 {
    let x = if point.x < body.x {
        body.x
    } else if point.x > body.right() {
        body.right()
    } else {
        point.x
    };
    let y = if point.y < body.y {
        body.y
    } else if point.y > body.bottom() {
        body.bottom()
    } else {
        point.y
    };
    source_ovg_distance(point, Point { x, y })
}

fn geometry(body: Box) -> NodeGeometry {
    NodeGeometry {
        id: String::new(),
        x: body.x,
        y: body.y,
        width: body.width,
        height: body.height,
    }
}
