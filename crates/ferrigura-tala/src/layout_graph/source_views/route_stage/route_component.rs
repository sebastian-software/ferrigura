// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,ovg_edge_router,graph_stage}.go.

use std::collections::{HashMap, HashSet};

use super::graph::{GraphRouteObservers, MAX_EDGE_ROUTING_WORK, SourceGraphRoute};
use super::ovg::{OvgBuildLimits, SourceOvgBuild, ports::SourceOvg};
use super::route_flavors::{
    SourceRouteFlavor, SourceRouteFlavorCandidate, SourceRouteFlavorError,
    SourceRouteFlavorResponse, select_source_route_flavor,
    successful_source_route_flavor_responses,
};
use super::route_search_work::{
    MAX_ROUTE_SEARCH_WORK, RouteLimit, SourceRouteSearchBudget, SourceRouteSearchWork,
};
use super::route_slingshot::{SlingshotWork, SourceSlingshot};
use super::routing_history::{RoutedPath, RoutingHistory};
use super::selected_routes::{
    SelectedRouteWork, SourceRoute, apply_route_updates, prepare_selected_routes, segment_endpoints,
};
use super::tree_lane::TreeVisibility;
use super::weighted::{WeightedRouter, WeightedState};
use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::Point;
use crate::layout_graph::source_views::RoutingCosts;
use crate::limits::Cancellation;
use crate::ovg_seed::{
    RouteScan,
    grid::{Grid, Segment},
    slingshot::Orientation,
};

pub(crate) struct ComponentRouteSelection {
    pub(crate) flavor: SourceRouteFlavor,
    pub(crate) distance: f64,
    pub(crate) ports: Vec<(usize, [Point; 2])>,
}

type SearchWork<'w, 'a, 's, 'c> = SourceRouteSearchWork<'w, 'a, 's, 'c>;

impl SlingshotWork for SearchWork<'_, '_, '_, '_> {
    fn bind(&mut self) -> Result<(), Error> {
        Self::bind(self)
    }
}

impl SelectedRouteWork for SearchWork<'_, '_, '_, '_> {
    fn bind(&mut self) -> Result<(), Error> {
        Self::bind(self)
    }
    fn finish(&mut self) -> Result<(), Error> {
        Self::finish(self)
    }
}

impl GraphArena {
    pub(crate) fn route_source_graph_components(
        &mut self,
        view: ViewId,
        options: SourceGraphRoute,
        cancellation: Cancellation<'_>,
        observers: GraphRouteObservers<'_, ComponentRouteSelection>,
    ) -> Result<bool, Error> {
        self.route_source_graph_with_observers(
            view,
            options,
            cancellation,
            MAX_EDGE_ROUTING_WORK,
            |aggregate| {
                let mut ovg_work =
                    SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), aggregate)?;
                Ok(
                    move |arena: &mut Self,
                          component,
                          nearby: &[usize],
                          aggregate: &mut SourceRouteGuard<'_>| {
                        let ovg =
                            arena.build_source_ovg(component, nearby, &mut ovg_work, aggregate)?;
                        route_component(
                            arena,
                            component,
                            ovg,
                            cancellation,
                            &mut ovg_work,
                            aggregate,
                        )
                    },
                )
            },
            observers,
        )
    }
}

fn route_component(
    arena: &mut GraphArena,
    view: ViewId,
    ovg: SourceOvg,
    cancellation: Cancellation<'_>,
    ovg_work: &mut SourceOvgBuild<'_>,
    aggregate: &mut SourceRouteGuard<'_>,
) -> Result<ComponentRouteSelection, Error> {
    let tree_routes = arena.source_tree_routes(view, &ovg)?;
    let routes_by_node: HashMap<_, _> = tree_routes
        .iter()
        .map(|route| (route.node, route))
        .collect();
    let mut ready = Vec::with_capacity(tree_routes.len());
    let mut routed = HashSet::new();
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        if arena
            .node_to_tree(view)
            .is_some_and(|trees| trees.contains_key(&node))
        {
            if let Some(route) = routes_by_node.get(&node) {
                routed.insert(route.edge);
                let mut path = RoutedPath::from_ovg(&ovg, route.edge, route.vertices.clone())?;
                path.ports = [route.from_port, route.to_port];
                ready.push(path);
            }
        } else {
            for route in arena.route_source_loops(node, &ovg)? {
                routed.insert(route.edge);
                let mut path = RoutedPath::new(route.edge, route.points, route.vertices)?;
                path.ports = route.ports;
                ready.push(path);
            }
        }
    }
    let reopen = arena.source_tree_annotation_candidates(
        view,
        &ovg,
        &tree_routes,
        ready.len(),
        ovg_work,
        aggregate,
    )?;
    ovg_work.flush(aggregate)?;
    if !reopen.is_empty() {
        return Err(Error::UnsupportedGraph);
    }
    let unrouted: Vec<_> = arena
        .view(view)
        .edges
        .iter()
        .copied()
        .filter(|edge| !routed.contains(edge))
        .collect();
    let costs = RoutingCosts {
        crossing: arena.source_crossing_cost(view),
        turn: arena.source_turn_cost(view),
        non_center_port: arena.source_non_center_port_cost(view),
    };
    let flavors = arena.source_route_flavors(view);
    let budget = SourceRouteSearchBudget::new(aggregate);
    let mut grid = None;
    let mut responses = Vec::with_capacity(flavors.len());
    for &flavor in flavors {
        let mut work = SearchWork::new(MAX_ROUTE_SEARCH_WORK, cancellation, Some(&budget))?;
        let result = generate_routes(
            arena, view, &ovg, costs, flavor, &ready, &unrouted, &mut grid, &mut work,
        );
        let finished = work.finish();
        let result = match finished.and(result) {
            Ok((distance, routes)) => Ok(SourceRouteFlavorCandidate {
                distance,
                value: (routes, work),
            }),
            Err(error) => Err(flavor_error(error, &work)),
        };
        responses.push(SourceRouteFlavorResponse { flavor, result });
    }
    let mut candidates = successful_source_route_flavor_responses(responses)
        .map_err(SourceRouteFlavorError::into_layout_error)?;
    let flavor = select_source_route_flavor(flavors, &mut candidates, |_| Ok(true))
        .map_err(SourceRouteFlavorError::into_layout_error)?
        .ok_or(Error::InvalidGraph)?;
    let selected = candidates
        .remove(&flavor)
        .expect("selected successful flavor");
    let (mut routes, mut work) = selected.value;
    let updates = prepare_selected_routes(arena, view, &mut routes, None, &mut work, true)?;
    apply_route_updates(arena, updates);
    let ports = routes
        .into_iter()
        .map(|route| (route.edge, route.ports))
        .collect();
    Ok(ComponentRouteSelection {
        flavor,
        distance: selected.distance,
        ports,
    })
}

fn flavor_error(error: Error, work: &SearchWork<'_, '_, '_, '_>) -> SourceRouteFlavorError {
    match (error, work.limit_refused()) {
        (Error::WorkLimit, Some(RouteLimit::Aggregate)) => SourceRouteFlavorError::AggregateLimit,
        (Error::WorkLimit, Some(RouteLimit::Flavor)) => SourceRouteFlavorError::SearchLimit,
        (error, _) => SourceRouteFlavorError::Other(error),
    }
}

struct ComponentRouter<'a> {
    view: ViewId,
    ovg: &'a SourceOvg,
    costs: RoutingCosts,
}

#[allow(clippy::too_many_arguments)]
fn generate_routes(
    arena: &mut GraphArena,
    view: ViewId,
    ovg: &SourceOvg,
    costs: RoutingCosts,
    flavor: SourceRouteFlavor,
    existing: &[RoutedPath],
    edges: &[usize],
    grid: &mut Option<Grid>,
    work: &mut SearchWork<'_, '_, '_, '_>,
) -> Result<(f64, Vec<SourceRoute>), Error> {
    let mut ordered = edges.to_vec();
    work.add(ordered.len())?;
    let mut cluster_nodes = HashSet::new();
    for cluster in arena.clusters(view).values() {
        RouteScan::step(work)?;
        for &node in &arena.cluster_records[cluster.0].nodes {
            RouteScan::step(work)?;
            cluster_nodes.insert(node);
        }
    }
    for &edge in &ordered {
        RouteScan::step(work)?;
        let edge = &arena.ordered_graph.edges[edge];
        let [a, b] =
            [edge.from, edge.to].map(|node| arena.ordered_graph.nodes[node].incident_edges.len());
        work.add(a + b)?;
    }
    for _ in 0..2 {
        if ordered.len() < 2 {
            RouteScan::step(work)?;
        } else {
            let bits = (usize::BITS - (ordered.len() - 1).leading_zeros()) as usize;
            work.add(ordered.len().checked_mul(bits).ok_or(Error::WorkLimit)?)?;
        }
    }
    arena.sort_source_route_edges(flavor, &mut ordered, &cluster_nodes)?;
    if let Some(grid) = grid.as_ref() {
        work.add(grid.build_units())?;
        work.check()?;
    } else {
        let segments = ovg
            .edges
            .iter()
            .map(|edge| {
                let [from, to] = edge.ends.map(|slot| ovg.vertices[slot].point);
                Segment { from, to }
            })
            .collect();
        *grid = Some(Grid::from_source_segments(segments, work)?);
    }
    let mut history =
        RoutingHistory::new(ovg, grid.as_ref().expect("grid built for the component"));
    for route in existing {
        RouteScan::step(work)?;
        let ready = RoutedPath::new(route.edge, route.points.clone(), route.vertices.clone())?;
        history.add(arena, ready, work)?;
    }
    work.check()?;
    work.bind()?;
    let mut distance = 0.0;
    let mut state = WeightedState::default();
    let router = ComponentRouter { view, ovg, costs };
    for edge in ordered {
        RouteScan::step(work)?;
        let (route, cost) = router.generate_edge(arena, edge, &mut state, &mut history, work)?;
        distance += cost;
        history.add(arena, route, work)?;
    }
    let routes = history
        .routes
        .into_iter()
        .map(|route| SourceRoute {
            edge: route.edge,
            points: route.points,
            ports: route.ports,
        })
        .collect();
    Ok((distance, routes))
}

impl ComponentRouter<'_> {
    fn generate_edge(
        &self,
        arena: &mut GraphArena,
        edge: usize,
        state: &mut WeightedState,
        history: &mut RoutingHistory<'_>,
        work: &mut SearchWork<'_, '_, '_, '_>,
    ) -> Result<(RoutedPath, f64), Error> {
        let slingshot = SourceSlingshot {
            arena,
            view: self.view,
            ovg: self.ovg,
            crossing_cost: self.costs.crossing,
            turn_cost: self.costs.turn,
        };
        match slingshot.search(edge, history, work) {
            Ok(path) if path.vertices.len() > 1 => {
                return Ok((
                    RoutedPath::from_ovg(self.ovg, edge, path.vertices)?,
                    path.distance,
                ));
            }
            Err(error) if hard_failure(error, work) => return Err(error),
            Err(_) => {
                return self
                    .route_line(arena, edge, history, work, false)?
                    .ok_or(Error::InvalidGraph);
            }
            Ok(_) => {}
        }
        work.bind()?;
        work.bind()?;
        work.check()?;
        let record = &arena.ordered_graph.edges[edge];
        let owners = [record.from, record.to];
        let columns = arena.edge_columns.get(&edge).copied().unwrap_or_default();
        let [first, second] = owners.map(|node| {
            arena
                .node_box(node)
                .and_then(|body| body.ok_or(Error::InvalidGraph))
        });
        let [first, second] = [first?, second?];
        let orientation = Orientation::between_boxes(first, second);
        if columns == [None, None]
            && orientation != Orientation::Overlap
            && orientation.diagonal().is_none()
        {
            let distance = match orientation {
                Orientation::Left => second.x - first.right(),
                Orientation::Right => first.x - second.right(),
                Orientation::Top => second.y - first.bottom(),
                Orientation::Bottom => first.y - second.bottom(),
                _ => 0.0,
            };
            if distance > 20.0 && distance < 42.0 {
                match self.route_line(arena, edge, history, work, true) {
                    Ok(Some(route)) => return Ok(route),
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    _ => {}
                }
            }
        }
        let weighted = WeightedRouter {
            arena,
            view: self.view,
            ovg: self.ovg,
            costs: self.costs,
        };
        match weighted.search(edge, columns, state, history, work) {
            Ok(Some(path)) if path.vertices.len() > 1 => {
                return Ok((
                    RoutedPath::from_ovg(self.ovg, edge, path.vertices)?,
                    path.cost,
                ));
            }
            Err(error) if hard_failure(error, work) => return Err(error),
            _ => {}
        }
        self.route_line(arena, edge, history, work, false)?
            .ok_or(Error::InvalidGraph)
    }

    fn route_line(
        &self,
        arena: &mut GraphArena,
        edge: usize,
        history: &RoutingHistory<'_>,
        work: &mut SearchWork<'_, '_, '_, '_>,
        quick: bool,
    ) -> Result<Option<(RoutedPath, f64)>, Error> {
        let peers: Vec<_> = history.routes.iter().map(|route| route.edge).collect();
        let mut paths = Vec::with_capacity(history.routes.len());
        for route in &history.routes {
            if quick {
                work.add(route.points.len() + 1)?;
            }
            paths.push(segment_endpoints(&route.points));
        }
        if quick {
            work.check()?;
        } else {
            work.bind()?;
        }
        let paths: Vec<_> = paths.iter().map(Vec::as_slice).collect();
        let mut saved = Vec::new();
        if quick {
            for (&peer, &path) in peers.iter().zip(&paths) {
                saved.push((peer, arena.edge_routes.insert(peer, path.to_vec())));
            }
        }
        let line = arena.source_route_line(
            self.view,
            edge,
            &peers,
            (!quick).then_some(paths.as_slice()),
            work,
        );
        for (peer, original) in saved {
            if let Some(original) = original {
                arena.edge_routes.insert(peer, original);
            } else {
                arena.edge_routes.remove(&peer);
            }
        }
        let Some(line) = line? else {
            return Ok(None);
        };
        let graph_edge = &arena.ordered_graph.edges[edge];
        let [from, to] = [graph_edge.from, graph_edge.to]
            .map(|node| self.ovg.center(node).ok_or(Error::InvalidGraph));
        let [from, to] = [from?, to?];
        let [a, b] = line.points;
        let points = vec![self.ovg.point(from), a, b, self.ovg.point(to)];
        let ports = if quick {
            [None, None]
        } else {
            [self.ovg.vertex_at(a), self.ovg.vertex_at(b)]
        };
        let route = RoutedPath::new(edge, points, vec![Some(from), ports[0], ports[1], Some(to)])?;
        Ok(Some((route, line.cost)))
    }
}

fn hard_failure(error: Error, work: &SearchWork<'_, '_, '_, '_>) -> bool {
    error == Error::Cancelled
        || error == Error::WorkLimit && work.limit_refused() == Some(RouteLimit::Aggregate)
}
