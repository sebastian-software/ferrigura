// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,ovg_edge_router,graph_stage}.go.

use std::{cell::OnceCell, sync::Arc};

use super::graph::{GraphRouteObservers, MAX_EDGE_ROUTING_WORK, SourceGraphRoute};
use super::ovg::{OvgBuildLimits, SourceOvgBuild, ports::SourceOvg};
use super::route_flavors::{
    SourceRouteFlavor, SourceRouteFlavorCandidate, SourceRouteFlavorError,
    SourceRouteFlavorResponse, select_source_route_flavor,
    successful_source_route_flavor_responses,
    workers::{
        WorkerResponse, WorkerSignals, run_source_route_flavor_workers,
        run_source_route_flavors_inline,
    },
};
use super::route_search_work::{
    MAX_ROUTE_SEARCH_WORK, RouteLimit, SearchProgress, SourceRouteSearchBudget,
    SourceRouteSearchWork,
};
use super::route_slingshot::{SlingshotWork, SourceSlingshot};
use super::routing_history::{PointClasses, RoutedPath, RoutingHistory};
use super::selected_routes::{
    SelectedRouteWork, SourceRoute, apply_route_updates, prepare_selected_routes, segment_endpoints,
};
use super::tree_lane::TreeVisibility;
use super::weighted::{WeightedRouter, WeightedState};
use super::{Error, GraphArena, SourceRouteGuard, ViewId};
use crate::Point;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::layout_graph::source_views::RoutingCosts;
use crate::limits::Cancellation;
use crate::ovg_seed::{
    RouteScan,
    grid::{Grid, Segment},
    slingshot::Orientation,
};

#[cfg(test)]
mod work_observation;
#[cfg(test)]
pub(crate) use work_observation::observe_search_work;

pub(crate) struct RoutedComponent {
    pub(crate) selection: ComponentRouteSelection,
    pub(crate) visibility: SourceOvg,
}

pub(crate) struct ComponentRouteSelection {
    pub(crate) flavor: Option<SourceRouteFlavor>,
    pub(crate) distance: Option<f64>,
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
        observers: GraphRouteObservers<'_, RoutedComponent>,
    ) -> Result<bool, Error> {
        self.route_source_graph_components_with_limit(
            view,
            options,
            cancellation,
            MAX_EDGE_ROUTING_WORK,
            observers,
        )
    }

    pub(in crate::layout_graph::source_views) fn route_source_graph_components_with_limit(
        &mut self,
        view: ViewId,
        options: SourceGraphRoute,
        cancellation: Cancellation<'_>,
        work_limit: u64,
        observers: GraphRouteObservers<'_, RoutedComponent>,
    ) -> Result<bool, Error> {
        self.route_source_graph_with_observers(
            view,
            options,
            cancellation,
            work_limit,
            |aggregate| {
                let mut ovg_work =
                    SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), aggregate)?;
                Ok(
                    move |arena: &mut Self,
                          component,
                          nearby: &[usize],
                          aggregate: &mut SourceRouteGuard<'_>| {
                        arena.route_source_component(
                            component,
                            nearby,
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

    pub(super) fn route_source_component(
        &mut self,
        view: ViewId,
        nearby: &[usize],
        cancellation: Cancellation<'_>,
        ovg_work: &mut SourceOvgBuild<'_>,
        aggregate: &mut SourceRouteGuard<'_>,
    ) -> Result<RoutedComponent, Error> {
        let visibility = self.build_source_ovg(view, nearby, ovg_work, aggregate)?;
        let selection = route_component(
            self,
            ComponentRouting {
                view,
                nearby,
                ovg: &visibility,
                search_limit: MAX_ROUTE_SEARCH_WORK,
            },
            cancellation,
            ovg_work,
            aggregate,
        )?;
        Ok(RoutedComponent {
            selection,
            visibility,
        })
    }
}

impl GraphArena {
    /// Routes only selected positioned edges. The enclosing source standalone
    /// stage owns the live mutation journal.
    pub(super) fn route_source_additional_edges(
        &mut self,
        view: ViewId,
        selected: &[usize],
        selected_set: &FastHashSet<usize>,
        limits: OvgBuildLimits,
        cancellation: Cancellation<'_>,
    ) -> Result<RoutedComponent, Error> {
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX)?;
        let mut ovg_work = SourceOvgBuild::without_stage(cancellation, limits)?;
        let mut ovg = self.build_source_ovg(view, &[], &mut ovg_work, &mut stage)?;
        let (search, mut existing) = self.seed_source_selected_loops(
            selected,
            selected_set,
            &ovg,
            &mut ovg_work,
            &mut stage,
        )?;
        self.add_source_authoritative_routes(
            view,
            selected_set,
            &mut ovg,
            &mut existing,
            &mut ovg_work,
            &mut stage,
        )?;
        let costs = RoutingCosts {
            crossing: self.source_crossing_cost(view),
            turn: self.source_turn_cost(view),
            non_center_port: self.source_non_center_port_cost(view),
        };
        let flavors = self.source_route_flavors(view);
        let grid = OnceCell::new();
        let mut routers = Vec::with_capacity(flavors.len());
        for &flavor in flavors {
            let mut work = SearchWork::new(MAX_ROUTE_SEARCH_WORK, cancellation, None)?;
            let (ordered, history) = prepare_router(
                self, view, &ovg, flavor, &existing, &search, &grid, &mut work,
            )?;
            routers.push((
                flavor,
                PreparedRouter {
                    ordered,
                    history,
                    progress: work.progress(),
                },
            ));
        }
        let router = ComponentRouter {
            view,
            ovg: &ovg,
            costs,
            consider_node_labels: true,
        };
        let responses = router.run_flavors(self, routers, cancellation, None)?;
        let mut candidates = successful_source_route_flavor_responses(responses)
            .map_err(SourceRouteFlavorError::into_layout_error)?;
        let flavor = select_source_route_flavor(flavors, &mut candidates, |_| Ok(true))
            .map_err(SourceRouteFlavorError::into_layout_error)?
            .ok_or(Error::InvalidGraph)?;
        let winner = candidates
            .remove(&flavor)
            .expect("selected successful flavor");
        let (mut routes, mut work) = winner.value;
        let updates = prepare_selected_routes(
            self,
            view,
            &mut routes,
            Some(selected_set),
            &mut work,
            false,
        )?;
        apply_route_updates(self, updates);
        Ok(RoutedComponent {
            selection: route_selection(Some((flavor, winner.distance)), routes),
            visibility: ovg,
        })
    }
}

struct ComponentRouting<'a> {
    view: ViewId,
    nearby: &'a [usize],
    ovg: &'a SourceOvg,
    search_limit: u64,
}

fn route_component(
    arena: &mut GraphArena,
    ComponentRouting {
        view,
        nearby,
        ovg,
        search_limit,
    }: ComponentRouting<'_>,
    cancellation: Cancellation<'_>,
    ovg_work: &mut SourceOvgBuild<'_>,
    aggregate: &mut SourceRouteGuard<'_>,
) -> Result<ComponentRouteSelection, Error> {
    let tree_routes = arena.source_tree_routes(view, ovg)?;
    let routes_by_node: FastHashMap<_, _> = tree_routes
        .iter()
        .map(|route| (route.node, route))
        .collect();
    let mut ready = Vec::with_capacity(tree_routes.len());
    let mut routed = FastHashSet::default();
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        if arena
            .node_to_tree(view)
            .is_some_and(|trees| trees.contains_key(&node))
        {
            if let Some(route) = routes_by_node.get(&node) {
                routed.insert(route.edge);
                let mut path = RoutedPath::from_ovg(ovg, route.edge, route.vertices.clone())?;
                path.ports = [route.from_port, route.to_port];
                ready.push(path);
            }
        } else {
            for route in arena.route_source_loops(node, ovg)? {
                routed.insert(route.edge);
                let mut path = RoutedPath::new(route.edge, route.points, route.vertices)?;
                path.ports = route.ports;
                ready.push(path);
            }
        }
    }
    let annotations = arena.source_tree_annotation_candidates(
        view,
        ovg,
        &tree_routes,
        ready.len(),
        ovg_work,
        aggregate,
    )?;
    ovg_work.flush(aggregate)?;
    let mut fallback = None;
    if !annotations.reopened.is_empty() {
        fallback = Some(
            ready
                .iter()
                .map(|route| SourceRoute {
                    edge: route.edge,
                    points: route.points.clone(),
                    ports: route.ports,
                })
                .collect::<Vec<_>>(),
        );
        routed.retain(|edge| !annotations.reopened.contains(edge));
        ready.retain(|route| !annotations.reopened.contains(&route.edge));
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
    let grid = OnceCell::new();
    let mut fallback_updates = None;
    let mut routers = Vec::with_capacity(flavors.len());
    for (index, &flavor) in flavors.iter().enumerate() {
        let mut work = SearchWork::new(search_limit, cancellation, Some(&budget))?;
        if index == 0
            && let Some(fallback) = &mut fallback
        {
            fallback_updates = Some(prepare_selected_routes(
                arena, view, fallback, None, &mut work, false,
            )?);
        }
        let router = prepare_router(
            arena, view, ovg, flavor, &ready, &unrouted, &grid, &mut work,
        );
        match router {
            Ok((ordered, history)) => routers.push((
                flavor,
                PreparedRouter {
                    ordered,
                    history,
                    progress: work.progress(),
                },
            )),
            Err(error) => {
                let error = work.finish().err().unwrap_or(error);
                if fallback_updates.is_some()
                    && flavor_error(error, &work) == SourceRouteFlavorError::SearchLimit
                {
                    continue;
                }
                return Err(error);
            }
        }
    }

    let router = ComponentRouter {
        view,
        ovg,
        costs,
        consider_node_labels: false,
    };
    let mut responses = router.run_flavors(arena, routers, cancellation, Some(&budget))?;
    if fallback_updates.is_some() {
        responses.retain(|response| {
            !matches!(response.result, Err(SourceRouteFlavorError::SearchLimit))
        });
    }

    let mut candidates = if responses.is_empty() && fallback_updates.is_some() {
        FastHashMap::default()
    } else {
        successful_source_route_flavor_responses(responses)
            .map_err(SourceRouteFlavorError::into_layout_error)?
    };
    let caption_nodes = [&arena.view(view).nodes[..], nearby];
    let flavor = select_source_route_flavor(flavors, &mut candidates, |(routes, work)| {
        if fallback_updates.is_none() {
            return Ok(true);
        }
        let clear = annotations.clear_nodes(arena, routes, caption_nodes, work);
        work.finish().map_err(|error| flavor_error(error, work))?;
        match clear {
            Ok(clear) => Ok(clear),
            Err(error) if flavor_error(error, work) == SourceRouteFlavorError::SearchLimit => {
                Ok(false)
            }
            Err(error) => Err(flavor_error(error, work)),
        }
    })
    .map_err(SourceRouteFlavorError::into_layout_error)?;
    if let Some(flavor) = flavor {
        let selected = candidates
            .remove(&flavor)
            .expect("selected successful flavor");
        let (mut routes, mut work) = selected.value;
        let hide = if let Some(fallback) = &fallback {
            let hides =
                annotations.obscures_opposing(arena, fallback, &routes, caption_nodes, &mut work);
            // The Go branch calls Finish only when exactly two parent annotations exist.
            if annotations.has_opposing_pair() {
                work.finish()?;
            }
            match hides {
                Ok(hides) => hides,
                Err(error) if flavor_error(error, &work) == SourceRouteFlavorError::SearchLimit => {
                    true
                }
                Err(error) => return Err(error),
            }
        } else {
            false
        };
        if !hide {
            match prepare_selected_routes(arena, view, &mut routes, None, &mut work, true) {
                Ok(updates) => {
                    apply_route_updates(arena, updates);
                    return Ok(route_selection(Some((flavor, selected.distance)), routes));
                }
                Err(error)
                    if fallback_updates.is_some()
                        && flavor_error(error, &work) == SourceRouteFlavorError::SearchLimit => {}
                Err(error) => return Err(error),
            }
        }
    }
    let updates = fallback_updates.ok_or(Error::InvalidGraph)?;
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    apply_route_updates(arena, updates);
    Ok(route_selection(
        None,
        fallback.expect("materialized fallback"),
    ))
}

fn route_selection(
    winner: Option<(SourceRouteFlavor, f64)>,
    routes: Vec<SourceRoute>,
) -> ComponentRouteSelection {
    ComponentRouteSelection {
        flavor: winner.map(|(flavor, _)| flavor),
        distance: winner.map(|(_, distance)| distance),
        ports: routes
            .into_iter()
            .map(|route| (route.edge, route.ports))
            .collect(),
    }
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
    consider_node_labels: bool,
}

struct PreparedRouter<'a> {
    ordered: Vec<usize>,
    history: RoutingHistory<'a>,
    progress: SearchProgress,
}

type FlavorRoutes<'work, 'aggregate, 'stage, 'context> = (
    Vec<SourceRoute>,
    SearchWork<'work, 'aggregate, 'stage, 'context>,
);

impl ComponentRouter<'_> {
    fn run_flavors<'work, 'aggregate, 'stage, 'context>(
        &self,
        arena: &GraphArena,
        routers: Vec<(SourceRouteFlavor, PreparedRouter<'_>)>,
        cancellation: Cancellation<'context>,
        budget: Option<&'work SourceRouteSearchBudget<'aggregate, 'stage>>,
    ) -> Result<
        Vec<SourceRouteFlavorResponse<FlavorRoutes<'work, 'aggregate, 'stage, 'context>>>,
        Error,
    > {
        // Err-only callbacks may count or mutate each poll and cannot be shared
        // across threads. Preserve their local polling, as in the unscheduled
        // source flavor loop. WebAssembly has no system threads. Also run small
        // component flavor batches inline to avoid spawning nested OS threads
        // inside already-parallel seed workers.
        let total_routed_edges: usize = routers
            .iter()
            .map(|(_, prepared)| prepared.ordered.len())
            .sum();
        let small_batch =
            routers.len() <= 1 || total_routed_edges.saturating_mul(self.ovg.active.len()) <= 4_000;
        let responses = if cfg!(target_family = "wasm")
            || matches!(cancellation, Cancellation::Poll(_))
            || small_batch
            || crate::worker_pool::in_parallel_seed()
        {
            run_source_route_flavors_inline(routers, cancellation, |prepared| {
                let work = SearchWork::resume_at_origin(prepared.progress, cancellation, budget);
                self.run_flavor(arena, prepared, work)
            })
        } else {
            let signals = WorkerSignals::default();
            let worker_budget =
                budget.map(|budget| budget.worker_budget(&signals.caller_cancelled));
            let responses = run_source_route_flavor_workers(
                routers,
                cancellation,
                &signals,
                |prepared, signals| {
                    let stopped = || signals.stopped();
                    let work = SearchWork::resume_in_worker(
                        prepared.progress,
                        Cancellation::Signal(&stopped),
                        worker_budget.as_ref(),
                    );
                    self.run_flavor(arena, prepared, work)
                },
            );
            if let (Some(budget), Some(worker_budget)) = (budget, worker_budget) {
                budget.collect_worker_budget(worker_budget);
            }
            responses
        }
        .map_err(SourceRouteFlavorError::into_layout_error)?;

        Ok(responses
            .into_iter()
            .map(|response| SourceRouteFlavorResponse {
                flavor: response.flavor,
                result: response.result.map(|candidate| {
                    let (routes, progress) = candidate.value;
                    let work = SearchWork::resume_at_origin(progress, cancellation, budget);
                    #[cfg(test)]
                    work_observation::record(work.used());
                    SourceRouteFlavorCandidate {
                        distance: candidate.distance,
                        value: (routes, work),
                    }
                }),
            })
            .collect())
    }

    fn run_flavor(
        &self,
        arena: &GraphArena,
        prepared: PreparedRouter<'_>,
        mut work: SearchWork<'_, '_, '_, '_>,
    ) -> WorkerResponse<(Vec<SourceRoute>, SearchProgress)> {
        let result = work.run_bound(|work| {
            self.generate_routes(arena, prepared.ordered, prepared.history, work)
        });
        match result {
            Ok((distance, routes)) => Ok(SourceRouteFlavorCandidate {
                distance,
                value: (routes, work.progress()),
            }),
            Err(error) => Err(flavor_error(error, &work)),
        }
    }
}

struct SharedRouteIndexes {
    grid: Grid,
    points: Arc<PointClasses>,
}

#[allow(clippy::too_many_arguments)]
fn prepare_router<'a>(
    arena: &GraphArena,
    view: ViewId,
    ovg: &'a SourceOvg,
    flavor: SourceRouteFlavor,
    existing: &[RoutedPath],
    edges: &[usize],
    indexes: &'a OnceCell<SharedRouteIndexes>,
    work: &mut SearchWork<'_, '_, '_, '_>,
) -> Result<(Vec<usize>, RoutingHistory<'a>), Error> {
    let mut ordered = edges.to_vec();
    work.add(ordered.len())?;
    let mut cluster_nodes = FastHashSet::default();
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
    if let Some(shared) = indexes.get() {
        work.add(shared.grid.build_units())?;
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
        let grid = Grid::from_source_segments(segments, work)?;
        let points = Arc::new(PointClasses::new(ovg));
        let _ = indexes.set(SharedRouteIndexes { grid, points });
    }
    let shared = indexes.get().expect("indexes built for the component");
    let mut history = RoutingHistory::with_classes(ovg, &shared.grid, Arc::clone(&shared.points));
    for route in existing {
        RouteScan::step(work)?;
        let ready = RoutedPath::from_history(
            route.edge,
            route.points.clone(),
            route.vertices.clone(),
            route.ports,
        )?;
        history.add(arena, ready, work)?;
    }
    work.check()?;
    Ok((ordered, history))
}

impl ComponentRouter<'_> {
    fn generate_routes(
        &self,
        arena: &GraphArena,
        ordered: Vec<usize>,
        mut history: RoutingHistory<'_>,
        work: &mut SearchWork<'_, '_, '_, '_>,
    ) -> Result<(f64, Vec<SourceRoute>), Error> {
        let mut distance = 0.0;
        let mut state = WeightedState::default();
        for edge in ordered {
            RouteScan::step(work)?;
            let (route, cost) = self.generate_edge(arena, edge, &mut state, &mut history, work)?;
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

    fn generate_edge(
        &self,
        arena: &GraphArena,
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
        let node_label_count = if self.consider_node_labels {
            state.prepare_source_node_labels(arena, self.view, self.ovg, edge, work)?
        } else {
            0
        };
        let columns = arena.route_columns(edge);
        if let Some(route) = self.quick_route(arena, edge, history, work)? {
            return Ok(route);
        }
        let weighted = WeightedRouter {
            arena,
            view: self.view,
            ovg: self.ovg,
            costs: self.costs,
        };
        match weighted.search(edge, columns, node_label_count, state, history, work) {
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

    fn quick_route(
        &self,
        arena: &GraphArena,
        edge: usize,
        history: &RoutingHistory<'_>,
        work: &mut SearchWork<'_, '_, '_, '_>,
    ) -> Result<Option<(RoutedPath, f64)>, Error> {
        work.bind()?;
        work.check()?;
        if arena.route_columns(edge).iter().any(Option::is_some) {
            return Ok(None);
        }
        let owners = &arena.ordered_graph.edges[edge];
        let first = arena.node_box(owners.from)?.ok_or(Error::InvalidGraph)?;
        let second = arena.node_box(owners.to)?.ok_or(Error::InvalidGraph)?;
        let distance = match Orientation::between_boxes(first, second) {
            Orientation::Left => second.x - first.right(),
            Orientation::Right => first.x - second.right(),
            Orientation::Top => second.y - first.bottom(),
            Orientation::Bottom => first.y - second.bottom(),
            _ => return Ok(None),
        };
        const MIN_ARROWHEAD_CLEARANCE: f64 = 20.0;
        const MIN_ROUTE_NODE_CLEARANCE: f64 = 20.0;
        if distance <= MIN_ARROWHEAD_CLEARANCE || distance >= 2.0 * (MIN_ROUTE_NODE_CLEARANCE + 1.0)
        {
            return Ok(None);
        }
        match self.route_line(arena, edge, history, work, true) {
            result @ Ok(_) | result @ Err(Error::Cancelled) => result,
            _ => Ok(None),
        }
    }

    fn route_line(
        &self,
        arena: &GraphArena,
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
        let Some(line) =
            arena.source_worker_route_line(self.view, edge, &peers, &paths, quick, work)?
        else {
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

#[cfg(test)]
mod tests;
