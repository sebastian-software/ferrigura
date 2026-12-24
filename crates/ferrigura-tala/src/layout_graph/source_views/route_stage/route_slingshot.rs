// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/slingshot.go.

use super::ovg::{ports::SourceOvg, source_ovg_distance};
use super::tree_lane::TreeVisibility;
use super::{GraphArena, ViewId};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::ovg_seed::RouteScan;
use crate::ovg_seed::slingshot::{Diagonal, Flight, Orientation};
use crate::{Error, NodeGeometry, Point};

mod l_shape;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
mod s_shape;
#[cfg(test)]
mod tests;

pub(crate) struct SourceSlingshot<'a> {
    pub(crate) arena: &'a GraphArena,
    pub(crate) view: ViewId,
    pub(crate) ovg: &'a SourceOvg,
    pub(crate) crossing_cost: f64,
    pub(crate) turn_cost: f64,
}

#[derive(Debug, PartialEq)]
pub(crate) struct SlingshotResult {
    pub(crate) vertices: Vec<usize>,
    pub(crate) distance: f64,
}

pub(crate) struct SlingshotExisting<'a> {
    pub(crate) points: &'a [Point],
    pub(crate) ports: [Point; 2],
}

pub(crate) trait SlingshotWork: RouteScan {
    /// Switches to the current worker context and resets its poll stride.
    fn bind(&mut self) -> Result<(), Error>;
}

pub(crate) trait SlingshotHistory<W: SlingshotWork> {
    fn len(&self) -> usize;
    fn route(&self, index: usize) -> SlingshotExisting<'_>;

    fn occupied(
        &mut self,
        search: &SourceSlingshot<'_>,
        edge: usize,
        vertices: [usize; 2],
        work: &mut W,
    ) -> Result<bool, Error>;

    fn crossed(
        &mut self,
        search: &SourceSlingshot<'_>,
        vertices: [usize; 2],
        work: &mut W,
    ) -> Result<bool, Error>;

    fn arrowhead_penalty(
        &mut self,
        search: &SourceSlingshot<'_>,
        edge: usize,
        path: &[usize],
        work: &mut W,
    ) -> Result<f64, Error>;
}

impl<'a> SourceSlingshot<'a> {
    pub(crate) fn search<W: SlingshotWork, H: SlingshotHistory<W>>(
        &self,
        edge: usize,
        history: &mut H,
        work: &mut W,
    ) -> Result<SlingshotResult, Error> {
        work.bind()?;
        work.step()?;
        let body = &self.arena.ordered_graph.edges[edge];
        let endpoints = [body.from, body.to];
        if endpoints
            .iter()
            .any(|&node| self.arena.node_state[node].cluster.is_some())
        {
            return Ok(SlingshotResult::empty(0.0));
        }

        let [source, target] = [self.geometry(body.from)?, self.geometry(body.to)?];
        let orientation = Orientation::between(&source, &target);
        if self
            .arena
            .edge_columns
            .get(&edge)
            .is_some_and(|ends| ends.iter().any(Option::is_some))
        {
            return Ok(SlingshotResult::empty(0.0));
        }
        let Some(diagonal) = orientation.diagonal() else {
            return Ok(SlingshotResult::empty(0.0));
        };

        let [from, to] = endpoints.map(|slot| &self.arena.ordered_graph.nodes[slot]);
        work.add(from.incident_edges.len() + to.incident_edges.len())?;
        let mut search = self.flight_search(edge, [source, target], diagonal, history)?;
        let mut route = search.find_l_shaped_route(work)?;
        if route.distance != f64::INFINITY {
            route.distance += self.turn_cost;
            return Ok(route);
        }
        search.find_s_shaped_route(work)
    }

    fn flight_search<'r, H>(
        &'r self,
        edge: usize,
        nodes: [NodeGeometry; 2],
        diagonal: Diagonal,
        history: &'r mut H,
    ) -> Result<FlightSearch<'r, 'a, H>, Error> {
        let body = &self.arena.ordered_graph.edges[edge];
        let endpoints = [body.from, body.to];
        let [from, to] = endpoints.map(|node| &self.arena.ordered_graph.nodes[node]);
        let (vertical, strong) = diagonal.prefer_launching_vertically(
            from.id,
            to.id,
            self.neighbor_orientations(endpoints, &nodes[0])?,
            self.neighbor_orientations([body.to, body.from], &nodes[1])?,
        );
        Ok(FlightSearch {
            geometry: self,
            history,
            edge,
            endpoints,
            centers: [
                self.ovg.center(body.from).ok_or(Error::InvalidGraph)?,
                self.ovg.center(body.to).ok_or(Error::InvalidGraph)?,
            ],
            nodes,
            diagonal,
            vertical,
            strong,
            occupied: FastHashMap::default(),
            crossed: FastHashMap::default(),
        })
    }

    fn geometry(&self, slot: usize) -> Result<NodeGeometry, Error> {
        let body = self.arena.node_box(slot)?.ok_or(Error::InvalidGraph)?;
        Ok(NodeGeometry {
            id: self.arena.ordered_graph.nodes[slot].absolute_id.clone(),
            x: body.x,
            y: body.y,
            width: body.width,
            height: body.height,
        })
    }

    fn neighbor_orientations(
        &self,
        [owner, opposite]: [usize; 2],
        reference: &NodeGeometry,
    ) -> Result<Vec<Orientation>, Error> {
        let mut orientations = Vec::new();
        for &edge in &self.arena.ordered_graph.nodes[owner].incident_edges {
            let ends = &self.arena.ordered_graph.edges[edge];
            let neighbor = if ends.from == owner {
                ends.to
            } else {
                ends.from
            };
            if neighbor != opposite {
                orientations.push(Orientation::between(&self.geometry(neighbor)?, reference));
            }
        }
        Ok(orientations)
    }
}

impl SlingshotResult {
    fn empty(distance: f64) -> Self {
        Self {
            vertices: Vec::new(),
            distance,
        }
    }
}

struct FlightSearch<'r, 'a, H> {
    geometry: &'r SourceSlingshot<'a>,
    history: &'r mut H,
    edge: usize,
    endpoints: [usize; 2],
    centers: [usize; 2],
    nodes: [NodeGeometry; 2],
    diagonal: Diagonal,
    vertical: bool,
    strong: bool,
    occupied: FastHashMap<[usize; 2], bool>,
    crossed: FastHashMap<[usize; 2], bool>,
}

impl<H> FlightSearch<'_, '_, H> {
    fn point(&self, slot: usize) -> Point {
        self.geometry.ovg.point(slot)
    }

    fn next(
        &self,
        current: usize,
        flight: Flight,
        work: &mut impl RouteScan,
    ) -> Result<Option<usize>, Error> {
        work.step()?;
        let from = self.point(current);
        for next in self.geometry.ovg.neighbors(current) {
            work.step()?;
            if flight.on_flight_plan(from, self.point(next)) {
                return Ok(Some(next));
            }
        }
        Ok(None)
    }

    fn fill(
        &self,
        from: usize,
        to: usize,
        work: &mut impl RouteScan,
    ) -> Result<Option<Vec<usize>>, Error> {
        let first = self.point(from);
        let last = self.point(to);
        let mut current = from;
        let mut path = vec![from];
        loop {
            work.step()?;
            let p = self.point(current);
            let mut chosen = None;
            for next in self.geometry.ovg.neighbors(current) {
                work.step()?;
                let q = self.point(next);
                let on_path = if first.x == last.x && q.x == p.x {
                    first.y < last.y && p.y < q.y || first.y > last.y && p.y > q.y
                } else if first.y == last.y && q.y == p.y {
                    first.x < last.x && p.x < q.x || first.x > last.x && p.x > q.x
                } else {
                    false
                };
                if on_path {
                    chosen = Some(next);
                    break;
                }
            }
            let Some(next) = chosen else { return Ok(None) };
            if next == to {
                return Ok(Some(path));
            }
            path.push(next);
            current = next;
        }
    }

    fn ports<W: RouteScan>(
        &self,
        vertical: bool,
        l_shaped: bool,
        work: &mut W,
    ) -> Result<[Vec<usize>; 2], Error> {
        let sides = [
            self.diagonal.flight(vertical).launch_side(),
            self.diagonal.flight(vertical == l_shaped).landing_side(),
        ];
        let find = |slot: usize, side: u8, work: &mut W| -> Result<Vec<usize>, Error> {
            let ovg = self.geometry.ovg;
            let ports = ovg.ports(slot);
            work.add(ports.len())?;
            let mut seen = FastHashSet::with_capacity_and_hasher(ports.len(), FastBuildHasher);
            Ok(ports
                .iter()
                .copied()
                .filter(|&port| {
                    seen.insert(port)
                        && ovg.vertices[port]
                            .owners
                            .iter()
                            .any(|owner| owner.node == slot && owner.sides & side != 0)
                })
                .collect())
        };
        Ok([
            find(self.endpoints[0], sides[0], work)?,
            find(self.endpoints[1], sides[1], work)?,
        ])
    }

    fn hits_node(&self, [from, to]: [usize; 2], work: &mut impl RouteScan) -> Result<bool, Error> {
        let arena = self.geometry.arena;
        let [a, b] = [self.point(from), self.point(to)];
        for &node in &self.geometry.ovg.inside {
            work.step()?;
            if self
                .endpoints
                .iter()
                .any(|&end| arena.is_descendant_of(end, node))
            {
                continue;
            }
            work.step()?;
            if arena.source_node_passes_through(node, a, b)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn distance(&self, [from, to]: [usize; 2]) -> f64 {
        source_ovg_distance(self.point(from), self.point(to))
    }

    fn occupies<W: SlingshotWork>(&mut self, pair: [usize; 2], work: &mut W) -> Result<bool, Error>
    where
        H: SlingshotHistory<W>,
    {
        if let Some(&occupied) = self.occupied.get(&pair) {
            return Ok(occupied);
        }
        let occupied = self
            .history
            .occupied(self.geometry, self.edge, pair, work)?;
        self.occupied.insert(pair, occupied);
        Ok(occupied)
    }

    fn crosses<W: SlingshotWork>(&mut self, pair: [usize; 2], work: &mut W) -> Result<bool, Error>
    where
        H: SlingshotHistory<W>,
    {
        if let Some(&crossed) = self.crossed.get(&pair) {
            return Ok(crossed);
        }
        let crossed = self.history.crossed(self.geometry, pair, work)?;
        self.crossed.insert(pair, crossed);
        Ok(crossed)
    }

    fn shares<W: SlingshotWork>(&mut self, path: &[usize], work: &mut W) -> Result<bool, Error>
    where
        H: SlingshotHistory<W>,
    {
        for pair in path.windows(2).take(path.len().saturating_sub(2)) {
            work.step()?;
            if self.occupies([pair[0], pair[1]], work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn add_preference(&self, distance: f64, vertical: bool) -> f64 {
        if self.strong && self.vertical != vertical {
            distance + self.geometry.crossing_cost / 2.0
        } else {
            distance
        }
    }

    fn label_penalty<W: SlingshotWork>(
        &mut self,
        path: &[usize],
        work: &mut W,
    ) -> Result<f64, Error>
    where
        H: SlingshotHistory<W>,
    {
        if self
            .geometry
            .arena
            .edge_endpoint_labels
            .get(&self.edge)
            .is_some_and(|metadata| metadata.size.iter().any(Option::is_some))
        {
            self.history
                .arrowhead_penalty(self.geometry, self.edge, path, work)
        } else {
            Ok(0.0)
        }
    }
}
