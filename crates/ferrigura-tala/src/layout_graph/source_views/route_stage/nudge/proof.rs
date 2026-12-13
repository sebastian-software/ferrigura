// SPDX-License-Identifier: MPL-2.0

use std::{cell::Cell, collections::HashMap};

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::source_views::label_placement::proof::SourcePlaceLabelScenario;
use crate::limits::CancelReason;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceNudgeScenario {
    fixture: SourcePlaceLabelScenario,
    route_caps: Vec<usize>,
    node_capacity: usize,
    edge_capacity: usize,
    incidence: HashMap<i64, (Vec<i64>, usize)>,
    container_caps: Vec<(Option<i64>, usize)>,
    hubs: Vec<(i64, Vec<i64>, usize)>,
    limit: u64,
    cancel_at: usize,
    #[serde(default)]
    unlisted_edges: Vec<usize>,
    #[serde(default)]
    ignore_work: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    used: Option<u64>,
    polls: Option<usize>,
    routes: Vec<Vec<[String; 2]>>,
    capacities: Vec<usize>,
    backing_preserved: Vec<bool>,
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_NUDGE_INPUT from the pinned Go oracle"]
fn source_nudge_matches_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_NUDGE_INPUT").expect("set TALA_SOURCE_NUDGE_INPUT");
    let input = std::fs::read(path).unwrap();
    let cases: Vec<SourceNudgeScenario> = serde_json::from_slice(&input).unwrap();
    for case in cases {
        let observed = observe(case).unwrap();
        println!(
            "TALA_SOURCE_NUDGE {}",
            serde_json::to_string(&observed).unwrap()
        );
    }
}

fn observe(input: SourceNudgeScenario) -> Result<Observation, Error> {
    let mut arena = input.fixture.arena()?;
    let view = arena.root();
    if input.route_caps.len() != arena.ordered_graph.edges.len() {
        return Err(Error::InvalidGraph);
    }
    for (slot, capacity) in input.route_caps.into_iter().enumerate() {
        let route = arena.edge_routes.remove(&slot).unwrap_or_default();
        if route.len() > capacity {
            return Err(Error::InvalidGraph);
        }
        if capacity > 0 {
            let mut exact = Vec::with_capacity(capacity);
            exact.extend(route);
            arena.edge_routes.insert(slot, exact);
        }
    }
    arena
        .view_mut(view)
        .edges
        .retain(|slot| !input.unlisted_edges.contains(slot));
    let slots: HashMap<_, _> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let node_slot = |id: i64| slots.get(&id).copied().ok_or(Error::InvalidGraph);
    let graph = arena.view_mut(view);
    with_capacity(&mut graph.nodes, input.node_capacity)?;
    with_capacity(&mut graph.edges, input.edge_capacity)?;
    let edge_slots: HashMap<_, _> = arena
        .ordered_graph
        .edges
        .iter()
        .enumerate()
        .map(|(slot, edge)| (edge.id, slot))
        .collect();
    for (id, (edges, capacity)) in input.incidence {
        let node = &mut arena.ordered_graph.nodes[node_slot(id)?];
        node.incident_edges = edges
            .into_iter()
            .map(|id| edge_slots.get(&id).copied().ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()?;
        with_capacity(&mut node.incident_edges, capacity)?;
    }
    for (id, capacity) in input.container_caps {
        let container = id.map(node_slot).transpose()?;
        let children = arena
            .containers_mut(view)
            .get_mut(&container)
            .ok_or(Error::InvalidGraph)?;
        with_capacity(children, capacity)?;
    }
    let hubs_table = arena.view(view).entities.hubs;
    for (id, spokes, capacity) in input.hubs {
        let mut spokes = spokes
            .into_iter()
            .map(node_slot)
            .collect::<Result<Vec<_>, _>>()?;
        with_capacity(&mut spokes, capacity)?;
        arena
            .tables
            .hubs
            .get_mut(hubs_table)
            .insert(node_slot(id)?, spokes.into());
    }
    let backing =
        |arena: &GraphArena, edge| arena.edge_routes.get(&edge).map(|points| points.as_ptr());
    let before_backings: Vec<_> = (0..arena.ordered_graph.edges.len())
        .map(|slot| backing(&arena, slot))
        .collect();
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        (input.cancel_at != 0 && polls.get() >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&check);
    let mut used = 0;
    let stage = if input.ignore_work {
        arena.source_nudge_edge_channels(view, cancellation)
    } else {
        arena.source_nudge_channels_observed(view, cancellation, input.limit, false, |work| {
            used = work
        })
    };
    let status = match stage {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let routes = (0..arena.ordered_graph.edges.len())
        .map(|slot| {
            arena
                .edge_routes
                .get(&slot)
                .into_iter()
                .flatten()
                .map(|point| [bits(point.x), bits(point.y)])
                .collect()
        })
        .collect();
    let capacities = (0..arena.ordered_graph.edges.len())
        .map(|slot| {
            arena
                .edge_routes
                .get(&slot)
                .map_or(0, |points| points.capacity())
        })
        .collect();
    Ok(Observation {
        status,
        used: (!input.ignore_work).then_some(used),
        polls: (!input.ignore_work).then_some(polls.get()),
        routes,
        capacities,
        backing_preserved: before_backings
            .iter()
            .enumerate()
            .map(|(slot, pointer)| *pointer == backing(&arena, slot))
            .collect(),
    })
}

fn with_capacity(items: &mut Vec<usize>, capacity: usize) -> Result<(), Error> {
    if items.len() > capacity {
        return Err(Error::InvalidGraph);
    }
    let mut exact = Vec::with_capacity(capacity);
    exact.extend_from_slice(items);
    *items = exact;
    Ok(())
}
