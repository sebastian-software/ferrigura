// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceGraphRoute, SourceRouteGuard, ViewId};
use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::Cancellation;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceGraphRoutingScenario {
    graph: TreePreprocessInput,
    force_reroute: bool,
    previously_completed: bool,
    #[serde(default)]
    probe: Option<GraphProbe>,
}

#[derive(Serialize)]
struct Component {
    nodes: Vec<i64>,
    edges: Vec<i64>,
    nearby: Vec<i64>,
    cell: String,
}

#[derive(Serialize)]
struct Observation {
    complete: Option<bool>,
    components: Vec<Component>,
    owners: Vec<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    probe: Option<ProbeObservation>,
}

/// Observes the ordered input to each OVG build and route-complete transition.
/// # Errors
/// Returns an error for malformed diagnostic inputs.
pub fn source_graph_routing_checkpoints(
    cases: Vec<SourceGraphRoutingScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(mut input: SourceGraphRoutingScenario) -> Result<Observation, Error> {
    if let Some(probe) = input.probe.take() {
        let observed = SourceGraphRoutingProbe {
            scenario: input,
            probe,
        }
        .observe()?;
        return Ok(Observation {
            complete: None,
            components: Vec::new(),
            owners: Vec::new(),
            probe: Some(observed),
        });
    }
    let mut arena = source_fixture(&input.graph)?;
    let root = arena.root();
    let mut components = Vec::new();
    let complete = arena.route_source_graph(
        root,
        SourceGraphRoute {
            force_reroute: input.force_reroute,
            previously_completed: input.previously_completed,
        },
        Cancellation::None,
        |_| {
            Ok(
                |arena: &mut GraphArena,
                 view: ViewId,
                 nearby: &[usize],
                 _: &mut SourceRouteGuard<'_>| {
                    components.push(component(arena, view, nearby));
                    Ok(())
                },
            )
        },
    );
    Ok(Observation {
        complete: complete.ok(),
        components,
        owners: arena
            .node_state
            .iter()
            .map(|node| node.graph == Some(root))
            .collect(),
        probe: None,
    })
}

fn component(arena: &GraphArena, view: ViewId, nearby: &[usize]) -> Component {
    let graph = arena.view(view);
    let node_id = |&node: &usize| arena.ordered_graph.nodes[node].id;
    Component {
        nodes: graph.nodes.iter().map(node_id).collect(),
        edges: graph
            .edges
            .iter()
            .map(|&edge| arena.ordered_graph.edges[edge].id)
            .collect(),
        nearby: nearby.iter().map(node_id).collect(),
        cell: bits(graph.cell_size),
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GraphProbe {
    limit: u64,
    cancel_at: Option<usize>,
    stop: Option<Stop>,
    observer_error: Option<usize>,
    foreign_owner: Option<usize>,
    route_capacities: Vec<usize>,
    label_kind: Option<usize>,
}

impl Default for GraphProbe {
    fn default() -> Self {
        Self {
            limit: super::MAX_EDGE_ROUTING_WORK,
            cancel_at: None,
            stop: None,
            observer_error: None,
            foreign_owner: None,
            route_capacities: Vec::new(),
            label_kind: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Stop {
    RouteCancellation,
    RoutePanic,
    Completion,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProbeObservation {
    status: &'static str,
    used: Option<u64>,
    polls: usize,
    completion_calls: usize,
    observed_components: Vec<Vec<i64>>,
    plans: Vec<Component>,
    owners_restored: Vec<bool>,
    routes: Vec<Vec<[String; 2]>>,
    capacities: Vec<usize>,
    backing_preserved: Vec<bool>,
    cell: String,
    costs: [String; 3],
}

struct SourceGraphRoutingProbe {
    scenario: SourceGraphRoutingScenario,
    probe: GraphProbe,
}

impl SourceGraphRoutingProbe {
    fn arena(&self) -> Result<GraphArena, Error> {
        let mut arena = source_fixture(&self.scenario.graph)?;
        let root = arena.root();
        arena.view_mut(root).cell_size = 17.0;
        *arena.view_mut(root).routing_costs_mut() =
            crate::layout_graph::source_views::RoutingCosts {
                crossing: 3.0,
                turn: 5.0,
                non_center_port: 7.0,
            };
        if let Some(slot) = self.probe.foreign_owner {
            let view = ViewId(arena.views.len());
            let mut owner = arena.empty_view_with_entities(root);
            owner.nodes.push(slot);
            arena.views.push(owner);
            arena
                .node_state
                .get_mut(slot)
                .ok_or(Error::InvalidGraph)?
                .graph = Some(view);
        }
        for (edge, &capacity) in self.probe.route_capacities.iter().enumerate() {
            let original = arena.edge_routes.remove(&edge).unwrap_or_default();
            if original.len() > capacity {
                return Err(Error::InvalidGraph);
            }
            let mut points = Vec::with_capacity(capacity);
            points.extend(original);
            arena.edge_routes.insert(edge, points);
        }
        if let Some(kind) = self.probe.label_kind {
            use crate::layout_graph::source_views::{EdgeEndpointLabels, EdgeLabelState};
            let edge = arena
                .ordered_graph
                .edges
                .first_mut()
                .ok_or(Error::InvalidGraph)?;
            if kind == 0 {
                edge.label = Some(crate::layout_graph::Label {
                    text: String::new(),
                    width: 30.0,
                    height: 12.0,
                });
                arena.edge_labels.insert(
                    0,
                    EdgeLabelState {
                        anchor: Some(crate::route_output::Anchor::UnlockedMiddle),
                        percentage: 0.0,
                        fixed: false,
                    },
                );
            } else {
                let mut size = [None; 2];
                *size.get_mut(kind - 1).ok_or(Error::InvalidGraph)? = Some([20.0, 10.0]);
                arena.edge_endpoint_labels.insert(
                    0,
                    EdgeEndpointLabels::from_authored(size, None, [None, None]),
                );
            }
        }
        Ok(arena)
    }

    fn observe(self) -> Result<ProbeObservation, Error> {
        use std::cell::Cell;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let mut arena = self.arena()?;
        let root = arena.root();
        let previous = owners(&arena);
        let initial_backings = route_backings(&arena);

        let mut plans = Vec::new();
        let mut observed_components = Vec::new();
        let polls = Cell::new(0);
        let completions = Cell::new(0);
        let mutated = Cell::new(false);
        let stop = self.probe.stop;
        let cancel_poll = || {
            let count = polls.get() + 1;
            polls.set(count);
            assert!(
                !(mutated.get() && stop == Some(Stop::RoutePanic)),
                "source graph route probe"
            );
            (self.probe.cancel_at.is_some_and(|at| count >= at)
                || stop == Some(Stop::Completion) && completions.get() > 0
                || stop == Some(Stop::RouteCancellation) && mutated.get())
            .then_some(crate::limits::CancelReason::Cancelled)
        };
        let mut complete = || completions.set(completions.get() + 1);
        let mut observe_component = |arena: &GraphArena, view: ViewId, _output| {
            observed_components.push(
                arena
                    .view(view)
                    .edges
                    .iter()
                    .map(|&edge| arena.ordered_graph.edges[edge].id)
                    .collect::<Vec<_>>(),
            );
            if self.probe.observer_error == Some(observed_components.len()) {
                return Err(Error::UnsupportedGraph);
            }
            Ok(())
        };
        let cancellation = Cancellation::Poll(&cancel_poll);
        let mut guard = None;
        let result = catch_unwind(AssertUnwindSafe(|| {
            guard = Some(SourceRouteGuard::new(cancellation, self.probe.limit)?);
            let guard = guard.as_mut().expect("graph route guard is available");
            arena.route_source_graph_with_guard(
                root,
                SourceGraphRoute {
                    force_reroute: self.scenario.force_reroute,
                    previously_completed: self.scenario.previously_completed,
                },
                cancellation,
                guard,
                |guard| {
                    // The real shared OVG guard checks context on construction.
                    guard.finish()?;
                    Ok(
                        |arena: &mut GraphArena,
                         view: ViewId,
                         nearby: &[usize],
                         _guard: &mut SourceRouteGuard<'_>| {
                            plans.push(component(arena, view, nearby));
                            let edges = arena.view(view).edges.clone();
                            for edge in edges {
                                let record = &arena.ordered_graph.edges[edge];
                                let points = [record.from, record.to]
                                    .map(|node| arena.node_state[node].top_left.unwrap());
                                arena.edge_routes.insert(edge, Vec::from(points));
                            }
                            mutated.set(true);
                            Ok(())
                        },
                    )
                },
                super::GraphRouteObservers {
                    routing_completed: Some(&mut complete),
                    subgraph_routed: Some(&mut observe_component),
                    #[cfg(test)]
                    split_owner_changed: None,
                },
            )
        }));
        let status = match result {
            Ok(Ok(_)) => "ok",
            Ok(Err(Error::WorkLimit)) => "limit",
            Ok(Err(Error::Cancelled)) => "cancelled",
            Ok(Err(Error::UnsupportedGraph)) => "observer-error",
            Ok(Err(_)) => "invalid",
            Err(payload) => {
                assert_eq!(
                    payload.downcast_ref::<&str>(),
                    Some(&"source graph route probe")
                );
                "panic"
            }
        };
        let view = arena.view(root);
        let costs = view.routing_costs();
        Ok(ProbeObservation {
            status,
            used: guard.as_ref().map(SourceRouteGuard::used),
            polls: polls.get(),
            completion_calls: completions.get(),
            observed_components,
            plans,
            owners_restored: owners(&arena)
                .into_iter()
                .zip(previous)
                .map(|(after, before)| after == before)
                .collect(),
            routes: (0..arena.ordered_graph.edges.len())
                .map(|edge| {
                    arena
                        .edge_routes
                        .get(&edge)
                        .into_iter()
                        .flatten()
                        .map(|p| [bits(p.x), bits(p.y)])
                        .collect()
                })
                .collect(),
            capacities: (0..arena.ordered_graph.edges.len())
                .map(|edge| {
                    arena
                        .edge_routes
                        .get(&edge)
                        .map_or(0, |points| points.capacity())
                })
                .collect(),
            backing_preserved: route_backings(&arena)
                .into_iter()
                .zip(initial_backings)
                .map(|(after, before)| after == before)
                .collect(),
            cell: bits(view.cell_size),
            costs: [costs.crossing, costs.turn, costs.non_center_port].map(bits),
        })
    }
}

fn owners(arena: &GraphArena) -> Vec<Option<ViewId>> {
    arena.node_state.iter().map(|node| node.graph).collect()
}

fn route_backings(arena: &GraphArena) -> Vec<Option<*const crate::Point>> {
    (0..arena.ordered_graph.edges.len())
        .map(|edge| {
            arena
                .edge_routes
                .get(&edge)
                .filter(|route| route.capacity() != 0)
                .map(|route| route.as_ptr())
        })
        .collect()
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
