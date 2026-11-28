// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg_edge_router,coordinator,route}.go and
// internal/layoutgraph/{edge,node}.go.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use crate::{Error, NodeGeometry, Point};

use super::super::RouteScan;
use super::super::grid::{Grid, charge, charge_sort};
use super::super::search::{SearchRoute, SearchScratch};
use super::super::slingshot::{Orientation, step};
use super::{Appearance, ExistingLine, FlatSearch, OrdinaryEdge, Rectangle, RouteHistory};

const MIN_ROUTE_NODE_CLEARANCE: f64 = 20.0;
const MIN_ARROWHEAD_CLEARANCE: f64 = 20.0;
const PRECISION: f64 = 0.0001;
const MAX_ROUTE_SEARCH_FLAVORS: usize = 3;
const MAX_ROUTE_SEARCH_WORK: usize = 120_000_000;
const ORDINARY_FLAVORS: [Flavor; MAX_ROUTE_SEARCH_FLAVORS] = [
    Flavor::ShortestToLongest,
    Flavor::LongestToShortest,
    Flavor::Default,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    ShortestToLongest,
    LongestToShortest,
    Default,
    TopDownLeftRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteStrategy {
    Loop,
    Tree,
    Slingshot,
    Quick,
    Weighted,
    Fallback,
}

/// Self-edge already routed on its positioned shape before ordinary search.
pub struct FixedLoop<'a> {
    /// Index in the component's authored edge order after endpoint orientation.
    pub edge: usize,
    /// Port and bend points in routing orientation.
    pub points: &'a [Point],
}

pub(crate) enum FixedPath<'a> {
    Loop(&'a FixedLoop<'a>),
    Tree { edge: usize, vertices: &'a [usize] },
    Retained { edge: usize, vertices: &'a [usize] },
}

impl FixedPath<'_> {
    fn edge(&self) -> usize {
        match self {
            Self::Loop(fixed) => fixed.edge,
            Self::Tree { edge, .. } | Self::Retained { edge, .. } => *edge,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct RouteChoice {
    /// Index of the edge in the reference input order.
    pub edge: usize,
    pub strategy: RouteStrategy,
    pub route: SearchRoute,
}

#[derive(Debug, PartialEq)]
pub struct FlavorRoutes {
    pub flavor: Flavor,
    pub cost: f64,
    /// Routing order for this flavor.
    pub routes: Vec<RouteChoice>,
    pub(super) detached: Vec<Point>,
    pub(super) preparation_work: usize,
    pub(super) remaining_work: usize,
}

impl FlavorRoutes {
    /// Work charged before this flavor starts searching ordinary edges.
    #[must_use]
    pub const fn preparation_work(&self) -> usize {
        self.preparation_work
    }
}

#[derive(Clone, Copy)]
struct FlavorInput<'a> {
    node_ids: &'a [i64],
    edges: &'a [OrdinaryEdge],
    fixed_paths: &'a [FixedPath<'a>],
    cluster_nodes: &'a HashSet<usize>,
}

struct PreparedFlavor<'a> {
    flavor: Flavor,
    history: RouteHistory<'a>,
    routes: Vec<RouteChoice>,
    order: Vec<usize>,
    work: usize,
}

struct SharedGrid {
    grid: Arc<Grid>,
    work: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum FlavorFailure {
    Local(Error),
    Aggregate,
}

impl FlavorFailure {
    pub(super) fn into_error(self) -> Error {
        match self {
            Self::Local(error) => error,
            Self::Aggregate => Error::WorkLimit,
        }
    }
}

pub(super) struct FlavorWork<'a> {
    local: &'a mut usize,
    aggregate: &'a mut usize,
    aggregate_failed: bool,
}

impl RouteScan for FlavorWork<'_> {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        // Go charges the local guard first. A local refusal leaves the
        // aggregate available for another flavor, even when both are low.
        self.local.add(amount)?;
        self.aggregate
            .add(amount)
            .inspect_err(|_| self.aggregate_failed = true)
    }

    fn steps(&mut self, count: usize) -> Result<(), Error> {
        let accepted = count.min(*self.local).min(*self.aggregate);
        *self.local -= accepted;
        *self.aggregate -= accepted;
        if accepted < count {
            self.step()?;
        }
        Ok(())
    }
}

pub(super) fn with_flavor_budget<T>(
    local: &mut usize,
    aggregate: &mut usize,
    run: impl FnOnce(&mut FlavorWork<'_>) -> Result<T, Error>,
) -> Result<T, FlavorFailure> {
    let mut work = FlavorWork {
        local,
        aggregate,
        aggregate_failed: false,
    };
    let result = run(&mut work);
    if work.aggregate_failed {
        return Err(FlavorFailure::Aggregate);
    }
    result.map_err(FlavorFailure::Local)
}

fn coordinate_flavors<P>(
    flavors: &[Flavor],
    per_flavor: usize,
    aggregate: &mut usize,
    mut prepare: impl FnMut(Flavor, &mut FlavorWork<'_>) -> Result<P, Error>,
    mut run: impl FnMut(P, &mut FlavorWork<'_>) -> Result<Option<FlavorRoutes>, Error>,
) -> Result<Option<FlavorRoutes>, Error> {
    if flavors.len() > MAX_ROUTE_SEARCH_FLAVORS {
        return Err(Error::WorkLimit);
    }
    let mut prepared = Vec::with_capacity(flavors.len());
    for &flavor in flavors {
        let mut local = per_flavor;
        let plan = with_flavor_budget(&mut local, aggregate, |work| prepare(flavor, work))
            .map_err(FlavorFailure::into_error)?;
        prepared.push((plan, local));
    }
    let mut first_failure = None;
    let mut aggregate_failed = false;
    let mut best = None::<FlavorRoutes>;
    for (plan, mut local) in prepared {
        let result = match with_flavor_budget(&mut local, aggregate, |work| run(plan, work)) {
            Ok(Some(result)) => result,
            Ok(None) => continue,
            Err(FlavorFailure::Aggregate) => {
                aggregate_failed = true;
                continue;
            }
            Err(FlavorFailure::Local(Error::Cancelled)) => return Err(Error::Cancelled),
            Err(FlavorFailure::Local(error)) => {
                first_failure.get_or_insert(error);
                continue;
            }
        };
        let least = best.as_ref().map_or(f64::INFINITY, |routes| routes.cost);
        if (result.cost - least).abs() >= PRECISION && result.cost < least {
            best = Some(result);
        }
    }
    if aggregate_failed {
        return Err(Error::WorkLimit);
    }
    match (best, first_failure) {
        (None, Some(error)) => Err(error),
        (best, _) => Ok(best),
    }
}

/// Orders edges by the reference flavor and stably moves cluster edges first.
///
/// # Errors
/// Returns an invalid graph error for nonexistent endpoints and a work limit
/// when ordering the routes exceeds the remaining work.
pub fn order_routes(
    flavor: Flavor,
    nodes: &[NodeGeometry],
    edges: &[[usize; 2]],
    cluster_nodes: &HashSet<usize>,
    work: &mut usize,
) -> Result<Vec<usize>, Error> {
    charge(work, edges.len())?;
    let mut order: Vec<_> = (0..edges.len()).collect();
    let mut degree = vec![0; nodes.len()];
    for &[from, to] in edges {
        *degree.get_mut(from).ok_or(Error::InvalidGraph)? += 1;
        if from != to {
            *degree.get_mut(to).ok_or(Error::InvalidGraph)? += 1;
        }
    }
    let owners = |index| edges[index];
    charge_edge_order(&order, owners, &degree, work)?;
    sort_flavor(flavor, nodes, owners, cluster_nodes, &mut order);
    Ok(order)
}

fn charge_edge_order(
    order: &[usize],
    owners: impl Fn(usize) -> [usize; 2],
    degree: &[usize],
    work: &mut impl RouteScan,
) -> Result<(), Error> {
    for &index in order {
        let [from, to] = owners(index);
        step(work)?;
        charge(work, degree[from] + degree[to])?;
    }
    charge_sort(work, order.len())?;
    charge_sort(work, order.len())
}

fn sort_flavor(
    flavor: Flavor,
    nodes: &[NodeGeometry],
    owners: impl Fn(usize) -> [usize; 2],
    cluster_nodes: &HashSet<usize>,
    order: &mut [usize],
) {
    match flavor {
        Flavor::ShortestToLongest | Flavor::LongestToShortest => {
            let distance = |index| {
                let [from, to] = owners(index);
                routing_distance(&nodes[from], &nodes[to])
            };
            order.sort_by(|&first, &second| {
                let a: f64 = distance(first);
                let b: f64 = distance(second);
                let cmp = a.partial_cmp(&b).unwrap_or(Ordering::Equal);
                if flavor == Flavor::ShortestToLongest {
                    cmp
                } else {
                    cmp.reverse()
                }
            });
        }
        Flavor::TopDownLeftRight => {
            order.sort_by(|&first, &second| compare_top_left(nodes, owners(first), owners(second)));
        }
        Flavor::Default => {}
    }
    order.sort_by_key(|&index| {
        !owners(index)
            .iter()
            .any(|node| cluster_nodes.contains(node))
    });
}

fn compare_top_left(
    nodes: &[NodeGeometry],
    mut first: [usize; 2],
    mut second: [usize; 2],
) -> Ordering {
    for endpoints in [&mut first, &mut second] {
        if nodes[endpoints[0]].y > nodes[endpoints[1]].y {
            endpoints.swap(0, 1);
        }
    }
    let [first_top, first_bottom] = first.map(|index| &nodes[index]);
    let [second_top, second_bottom] = second.map(|index| &nodes[index]);
    let compare = |a: f64, b: f64| a.partial_cmp(&b).unwrap_or(Ordering::Equal);
    if first_top.y != second_top.y {
        compare(first_top.y, second_top.y)
    } else if first[0] != second[0] {
        compare(first_top.x, second_top.x)
    } else if first_bottom.y == second_bottom.y {
        compare(first_bottom.x, second_bottom.x)
    } else {
        compare(first_bottom.y, second_bottom.y)
    }
}

fn routing_distance(first: &NodeGeometry, second: &NodeGeometry) -> f64 {
    let dx = ((first.x + first.width / 2.0) - (second.x + second.width / 2.0)).abs()
        / (first.width + second.width);
    let dy = ((first.y + first.height / 2.0) - (second.y + second.height / 2.0)).abs()
        / (first.height + second.height);
    if dx.is_nan() || dy.is_nan() {
        return f64::NAN;
    }
    Rectangle::from(first).distance_to(Rectangle::from(second)) + (1.0 / 20.0) * dx.min(dy)
}

impl FlatSearch<'_> {
    /// Produces raw paths for the reference ordering of an ordinary flavor.
    /// This stage tries slingshot, quick straight lines, and weighted paths,
    /// with a direct fallback when the visibility graph has no usable path.
    ///
    /// # Errors
    /// Returns an invalid graph or work limit for malformed input or an
    /// exhausted routing budget.
    pub fn route_flavor(
        &self,
        flavor: Flavor,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        self.route_flavor_with_fixed_loops(flavor, node_ids, edges, &[], work)
    }

    /// Routes a flavor after registering fixed loops in the reference node and
    /// per-node loop order. The loops use detached OVG vertices and contribute
    /// history and geometry, with zero search cost.
    /// # Errors
    /// Returns invalid graph for missing or duplicate self-edges or invalid
    /// path points, or a work limit if routing the flavor exceeds its allowance.
    pub fn route_flavor_with_fixed_loops(
        &self,
        flavor: Flavor,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        fixed_loops: &[FixedLoop<'_>],
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        let fixed = fixed_loops.iter().map(FixedPath::Loop).collect::<Vec<_>>();
        let clustered = self.clusters.owners().collect();
        self.route_flavor_with_topology(flavor, node_ids, edges, &fixed, &clustered, work)
    }

    pub(crate) fn route_flavor_with_topology(
        &self,
        flavor: Flavor,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        fixed_paths: &[FixedPath<'_>],
        cluster_nodes: &HashSet<usize>,
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        let input = FlavorInput {
            node_ids,
            edges,
            fixed_paths,
            cluster_nodes,
        };
        let mut local = MAX_ROUTE_SEARCH_WORK;
        with_flavor_budget(&mut local, work, |work| {
            let prepared = self.prepare_flavor(flavor, input, &mut None, work)?;
            self.run_flavor(prepared, input, work)
        })
        .map_err(FlavorFailure::into_error)
    }

    fn prepare_flavor(
        &self,
        flavor: Flavor,
        input: FlavorInput<'_>,
        shared: &mut Option<SharedGrid>,
        work: &mut FlavorWork<'_>,
    ) -> Result<PreparedFlavor<'_>, Error> {
        let FlavorInput {
            node_ids,
            edges,
            fixed_paths,
            cluster_nodes,
        } = input;
        if node_ids.len() != self.nodes.len()
            || edges
                .iter()
                .flat_map(|edge| edge.owners)
                .any(|owner| owner < self.nearby || owner >= self.nodes.len())
        {
            return Err(Error::InvalidGraph);
        }
        let initial = *work.local;
        let ordinary_count = edges
            .len()
            .checked_sub(fixed_paths.len())
            .ok_or(Error::InvalidGraph)?;
        charge(work, ordinary_count)?;
        let mut routed = vec![false; edges.len()];
        for fixed in fixed_paths {
            let slot = routed.get_mut(fixed.edge()).ok_or(Error::InvalidGraph)?;
            if std::mem::replace(slot, true) {
                return Err(Error::InvalidGraph);
            }
        }
        let mut order = Vec::with_capacity(ordinary_count);
        let mut degree = vec![0; self.nodes.len()];
        for (index, edge) in edges.iter().enumerate() {
            let [from, to] = edge.owners;
            degree[from] += 1;
            if from != to {
                degree[to] += 1;
            }
            if !routed[index] {
                if from == to {
                    return Err(Error::InvalidGraph);
                }
                order.push(index);
            }
        }
        work.steps(self.clusters.groups().len() + cluster_nodes.len())?;
        let owners = |index: usize| edges[index].owners;
        charge_edge_order(&order, owners, &degree, work)?;
        sort_flavor(flavor, self.nodes, owners, cluster_nodes, &mut order);
        let grid = if let Some(cached) = shared {
            charge(work, cached.work)?;
            Arc::clone(&cached.grid)
        } else {
            let before = *work.local;
            let grid = Arc::new(Grid::new(self.graph, work)?);
            *shared = Some(SharedGrid {
                grid: Arc::clone(&grid),
                work: before - *work.local,
            });
            grid
        };
        let mut history = RouteHistory::with_grid(self.graph, grid)?;
        let mut routes = Vec::with_capacity(edges.len());
        for fixed in fixed_paths {
            step(work)?;
            let index = fixed.edge();
            let edge = &edges[index];
            let [source, target] = edge
                .owners
                .map(|owner| self.graph.centers_by_node.get(owner).copied());
            let source = source.ok_or(Error::InvalidGraph)?;
            let target = target.ok_or(Error::InvalidGraph)?;
            let (strategy, vertices) = match fixed {
                FixedPath::Loop(fixed) => {
                    if source != target
                        || fixed.points.len() < 2
                        || fixed
                            .points
                            .iter()
                            .any(|p| !p.x.is_finite() || !p.y.is_finite())
                    {
                        return Err(Error::InvalidGraph);
                    }
                    charge(work, fixed.points.len())?;
                    let mut vertices = Vec::with_capacity(fixed.points.len() + 2);
                    vertices.push(source);
                    vertices.extend(history.add_detached_vertices(fixed.points));
                    vertices.push(target);
                    (RouteStrategy::Loop, vertices)
                }
                FixedPath::Tree { vertices, .. } => {
                    if source == target
                        || vertices.len() < 4
                        || vertices.first() != Some(&source)
                        || vertices.last() != Some(&target)
                        || vertices
                            .iter()
                            .any(|&vertex| vertex >= self.graph.vertices.len())
                    {
                        return Err(Error::InvalidGraph);
                    }
                    charge(work, vertices.len())?;
                    (RouteStrategy::Tree, vertices.to_vec())
                }
                FixedPath::Retained { vertices, .. } => {
                    if vertices.len() < 3
                        || vertices.first() != Some(&source)
                        || vertices.last() != Some(&target)
                        || vertices
                            .iter()
                            .any(|&vertex| vertex >= self.graph.vertices.len())
                    {
                        return Err(Error::InvalidGraph);
                    }
                    charge(work, vertices.len())?;
                    (RouteStrategy::Weighted, vertices.to_vec())
                }
            };
            let route = SearchRoute {
                vertices,
                cost: 0.0,
            };
            history.accept(edge.clone(), route.clone(), work)?;
            routes.push(RouteChoice {
                edge: index,
                strategy,
                route,
            });
        }

        Ok(PreparedFlavor {
            flavor,
            history,
            routes,
            order,
            work: initial - *work.local,
        })
    }

    fn run_flavor(
        &self,
        prepared: PreparedFlavor<'_>,
        input: FlavorInput<'_>,
        work: &mut FlavorWork<'_>,
    ) -> Result<Option<FlavorRoutes>, Error> {
        let FlavorInput {
            node_ids,
            edges,
            cluster_nodes,
            ..
        } = input;
        let PreparedFlavor {
            flavor,
            mut history,
            mut routes,
            order,
            work: preparation_work,
        } = prepared;
        let mut scratch = SearchScratch::default();
        let mut cost = 0.0;
        for index in order {
            step(work)?;
            let edge = &edges[index];
            let (strategy, route) = if !edge.owners.iter().any(|node| cluster_nodes.contains(node))
                && let Some(route) = self.slingshot(&mut history, edge, node_ids, edges, work)?
            {
                (RouteStrategy::Slingshot, route)
            } else if self.uses_direct_shortcut(edge)
                && let Some(route) = self.quick_route(edge, edges, &routes, &mut history, work)?
            {
                (RouteStrategy::Quick, route)
            } else {
                match self.find(&mut scratch, &mut history, edge, work) {
                    Ok(Some(route)) => (RouteStrategy::Weighted, route),
                    Ok(None) | Err(Error::InvalidGraph) => (
                        RouteStrategy::Fallback,
                        self.line_fallback(edge, edges, &routes, &mut history, work)?,
                    ),
                    Err(error) => return Err(error),
                }
            };
            cost += route.cost;
            history.accept(edge.clone(), route.clone(), work)?;
            routes.push(RouteChoice {
                edge: index,
                strategy,
                route,
            });
        }
        Ok(Some(FlavorRoutes {
            flavor,
            cost,
            routes,
            detached: history.into_detached(),
            preparation_work,
            remaining_work: *work.local,
        }))
    }

    /// Selects the lowest-cost resolvable flavor. A cost difference smaller
    /// than the reference precision retains the first flavor.
    ///
    /// # Errors
    /// Returns an invalid graph or work limit from a flavor search.
    pub fn select_flavor(
        &self,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        self.select_flavor_with_fixed_loops(node_ids, edges, &[], work)
    }

    /// Selects the least-cost ordinary flavor with the same retained loops.
    /// # Errors
    /// Returns an invalid graph or work limit from the flavor searches.
    pub fn select_flavor_with_fixed_loops(
        &self,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        fixed_loops: &[FixedLoop<'_>],
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        let fixed = fixed_loops.iter().map(FixedPath::Loop).collect::<Vec<_>>();
        let clustered = self.clusters.owners().collect();
        self.select_flavor_with_topology(node_ids, edges, &fixed, &clustered, work)
    }

    pub(crate) fn select_flavor_with_topology(
        &self,
        node_ids: &[i64],
        edges: &[OrdinaryEdge],
        fixed_paths: &[FixedPath<'_>],
        cluster_nodes: &HashSet<usize>,
        work: &mut usize,
    ) -> Result<Option<FlavorRoutes>, Error> {
        let input = FlavorInput {
            node_ids,
            edges,
            fixed_paths,
            cluster_nodes,
        };
        let mut shared = None;
        coordinate_flavors(
            &ORDINARY_FLAVORS,
            MAX_ROUTE_SEARCH_WORK,
            work,
            |flavor, work| self.prepare_flavor(flavor, input, &mut shared, work),
            |prepared, work| self.run_flavor(prepared, input, work),
        )
    }

    fn quick_route(
        &self,
        edge: &OrdinaryEdge,
        edges: &[OrdinaryEdge],
        routes: &[RouteChoice],
        history: &mut RouteHistory<'_>,
        work: &mut impl RouteScan,
    ) -> Result<Option<SearchRoute>, Error> {
        let previous = routes
            .iter()
            .map(|choice| {
                charge(work, choice.route.vertices.len() + 1)?;
                let mut routed_edge = edges[choice.edge].clone();
                routed_edge.appearance = Appearance {
                    stroke_width: routed_edge.appearance.stroke_width,
                    ..Appearance::default()
                };
                Ok((
                    routed_edge,
                    self.materialize(&choice.route, history.detached())?,
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let materialized = previous
            .iter()
            .map(|(edge, points)| ExistingLine { edge, points })
            .collect::<Vec<_>>();
        let Some(line) = self.straight_line(edge, &materialized, work)? else {
            return Ok(None);
        };
        let centers = edge.owners.map(|owner| self.graph.centers_by_node[owner]);
        let ports = history.add_detached(line.ports);
        Ok(Some(route_between(centers, ports, line.cost)))
    }

    fn line_fallback(
        &self,
        edge: &OrdinaryEdge,
        edges: &[OrdinaryEdge],
        routes: &[RouteChoice],
        history: &mut RouteHistory<'_>,
        work: &mut impl RouteScan,
    ) -> Result<SearchRoute, Error> {
        // Newly routed ordinary edges do not have materialized graph points
        // yet. Go passes their original edges, not quick-style copies.
        let points = routes
            .iter()
            .map(|choice| {
                if choice.strategy == RouteStrategy::Loop {
                    self.materialize(&choice.route, history.detached())
                } else {
                    Ok(Vec::new())
                }
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let previous = routes
            .iter()
            .zip(&points)
            .map(|(route, points)| ExistingLine {
                edge: &edges[route.edge],
                points,
            })
            .collect::<Vec<_>>();
        let centers = edge.owners.map(|owner| self.graph.centers_by_node[owner]);
        if let Some(line) = self.straight_line(edge, &previous, work)? {
            let [from, to] = line.ports.map(|point| {
                self.graph
                    .vertices
                    .iter()
                    .rposition(|vertex| vertex.point == point)
                    .ok_or(Error::InvalidGraph)
            });
            return Ok(route_between(centers, [from?, to?], line.cost));
        }
        let [from, to] = centers.map(|vertex| self.graph.vertices[vertex].point);
        let [a, b] = edge.owners.map(|owner| Rectangle::from(&self.nodes[owner]));
        let start = first_border_intersection(a, from, to).unwrap_or(from);
        let end = first_border_intersection(b, start, to).unwrap_or(to);
        let ports = history.add_detached([start, end]);
        Ok(route_between(centers, ports, super::euclidean(from, to)))
    }

    fn uses_direct_shortcut(&self, edge: &OrdinaryEdge) -> bool {
        let [from, to] = edge.owners.map(|owner| &self.nodes[owner]);
        let orientation = Orientation::between(from, to);
        let distance = Rectangle::from(from).distance_to(Rectangle::from(to));
        orientation != Orientation::Overlap
            && orientation.diagonal().is_none()
            && distance < 2.0 * (MIN_ROUTE_NODE_CLEARANCE + 1.0)
            && distance > MIN_ARROWHEAD_CLEARANCE
    }

    /// Materializes the selected port and turn points in input edge order.
    ///
    /// # Errors
    /// Returns invalid graph for missing or duplicate routes, invalid edge
    /// indices, and incomplete visibility paths.
    pub fn route_points_in_input_order(
        &self,
        routes: &FlavorRoutes,
    ) -> Result<Vec<Vec<Point>>, Error> {
        let mut points = vec![None; routes.routes.len()];
        for choice in &routes.routes {
            let slot = points.get_mut(choice.edge).ok_or(Error::InvalidGraph)?;
            if slot.is_some() {
                return Err(Error::InvalidGraph);
            }
            *slot = Some(self.materialize(&choice.route, &routes.detached)?);
        }
        points
            .into_iter()
            .map(|points| points.ok_or(Error::InvalidGraph))
            .collect()
    }

    pub(crate) fn materialize_additional_routes(
        &self,
        flavor: &FlavorRoutes,
        fixed_count: usize,
        paths: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        if flavor.routes.len() != paths.len() || fixed_count > paths.len() {
            return Err(Error::InvalidGraph);
        }
        for choice in &flavor.routes[fixed_count..] {
            charge(work, choice.route.vertices.len())?;
            let points = paths.get_mut(choice.edge).ok_or(Error::InvalidGraph)?;
            *points = self.materialize(&choice.route, &flavor.detached)?;
        }
        Ok(())
    }

    /// Copies only the port and turn points from the raw visibility path.
    ///
    /// # Errors
    /// Returns an invalid graph error for an incomplete path or nonexistent
    /// visibility vertex.
    pub fn route_points(&self, route: &SearchRoute) -> Result<Vec<Point>, Error> {
        self.materialize(route, &[])
    }

    /// Resolves all raw OVG coordinates, including detached straight ports.
    ///
    /// # Errors
    /// Returns invalid graph if any referenced vertex does not exist.
    pub fn raw_route_points(
        &self,
        routes: &FlavorRoutes,
        route: &SearchRoute,
    ) -> Result<Vec<Point>, Error> {
        self.resolve_points(&route.vertices, &routes.detached)
    }

    fn resolve_points(&self, vertices: &[usize], detached: &[Point]) -> Result<Vec<Point>, Error> {
        let size = self.graph.vertices.len();
        vertices
            .iter()
            .map(|&index| {
                if let Some(vertex) = self.graph.vertices.get(index) {
                    Ok(vertex.point)
                } else {
                    detached
                        .get(index - size)
                        .copied()
                        .ok_or(Error::InvalidGraph)
                }
            })
            .collect()
    }

    pub(super) fn materialize(
        &self,
        route: &SearchRoute,
        detached: &[Point],
    ) -> Result<Vec<Point>, Error> {
        let interior = route
            .vertices
            .get(1..route.vertices.len().saturating_sub(1))
            .filter(|points| points.len() >= 2)
            .ok_or(Error::InvalidGraph)?;
        let interior = self.resolve_points(interior, detached)?;
        let mut points = vec![interior[0]];
        for triplet in interior.windows(3) {
            let [last, current, next] = [triplet[0], triplet[1], triplet[2]];
            if (current.x == last.x && current.x != next.x)
                || (current.y == last.y && current.y != next.y)
            {
                points.push(current);
            }
        }
        points.push(interior[interior.len() - 1]);
        Ok(points)
    }
}

fn route_between([source, target]: [usize; 2], [from, to]: [usize; 2], cost: f64) -> SearchRoute {
    SearchRoute {
        vertices: vec![source, from, to, target],
        cost,
    }
}

fn first_border_intersection(rectangle: Rectangle, from: Point, to: Point) -> Option<Point> {
    let [[left, right], [top, bottom]] = rectangle.limits();
    let rect = [
        Point { x: left, y: top },
        Point { x: right, y: top },
        Point {
            x: right,
            y: bottom,
        },
        Point { x: left, y: bottom },
    ];
    for edge in [[0, 1], [1, 2], [2, 3], [3, 0]] {
        let [a, b] = edge.map(|index| rect[index]);
        if let Some(point) = segment_intersection(from, to, a, b) {
            return Some(point);
        }
    }
    None
}

// The fallback uses the reference's rounded segment intersections, whose
// coordinates are measured from the beginning of the center-to-center line.
pub(super) fn segment_intersection(u0: Point, u1: Point, v0: Point, v1: Point) -> Option<Point> {
    let udx = u1.x - u0.x;
    let vdx = v1.x - v0.x;
    let uvdx = v0.x - u0.x;
    let udy = u1.y - u0.y;
    let vdy = v1.y - v0.y;
    let uvdy = v0.y - u0.y;
    let denominator = udy * vdx - udx * vdy;
    if denominator == 0.0 {
        return None;
    }
    let s = (vdx * uvdy - vdy * uvdx) / denominator;
    let t = (udx * uvdy - udy * uvdx) / denominator;
    if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
        return None;
    }
    Some(Point {
        x: u0.x + (s * udx).round(),
        y: u0.y + (s * udy).round(),
    })
}

#[cfg(test)]
mod tests;
