// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    layout_graph::source_views::{
        HierarchyId, HierarchyView, label_placement::proof::SourcePlaceLabelScenario,
    },
    limits::CancelReason,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scenario {
    fixture: SourcePlaceLabelScenario,
    hierarchy: Vec<i64>,
    forced: Vec<i64>,
    root_hierarchy: bool,
    cancel_at: usize,
    route_caps: Vec<usize>,
    #[serde(default)]
    direct_stage: String,
    #[serde(default)]
    selection: Vec<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: String,
    polls: usize,
    operations: Vec<String>,
    routes: Vec<Vec<[String; 2]>>,
    capacities: Vec<usize>,
    backing_preserved: Vec<bool>,
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_REFINE_SELECTED_INPUT from the pinned Go oracle"]
fn source_refine_selected_matches_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_REFINE_SELECTED_INPUT")
        .expect("set TALA_SOURCE_REFINE_SELECTED_INPUT");
    let inputs = std::fs::read(path).unwrap();
    let scenarios: Vec<Scenario> = serde_json::from_slice(&inputs).unwrap();
    for scenario in scenarios {
        let observed = observe(scenario);
        println!(
            "TALA_SOURCE_REFINE_SELECTED {}",
            serde_json::to_string(&observed).unwrap()
        );
    }
}

fn observe(scenario: Scenario) -> Observation {
    let mut arena = scenario.fixture.arena().unwrap();
    let view = arena.root();
    arena.view_mut(view).is_root_hierarchy = scenario.root_hierarchy;
    if !scenario.hierarchy.is_empty() {
        arena.hierarchy_records.push(HierarchyView::default());
    }
    for (slot, node) in arena.ordered_graph.nodes.iter().enumerate() {
        arena.node_state[slot].force_hierarchy = scenario.forced.contains(&node.id);
        if scenario.hierarchy.contains(&node.id) {
            arena.node_state[slot].hierarchy = Some(HierarchyId(0));
        }
    }
    let mut before = Vec::new();
    for (slot, capacity) in scenario.route_caps.into_iter().enumerate() {
        let route = arena.edge_routes.remove(&slot).unwrap_or_default();
        assert!(route.len() <= capacity);
        if capacity != 0 {
            let mut exact = Vec::with_capacity(capacity);
            exact.extend(route);
            arena.edge_routes.insert(slot, exact);
        }
        before.push(arena.edge_routes.get(&slot).map(|points| points.as_ptr()));
    }
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        (scenario.cancel_at > 0 && polls.get() >= scenario.cancel_at)
            .then_some(CancelReason::Cancelled)
    };
    let mut operations = Vec::new();
    let cancellation = Cancellation::Poll(&check);
    let mut direct = |operation: SelectedRefinement| {
        operations.push(format!("{operation:?}"));
    };
    let result = match scenario.direct_stage.as_str() {
        "HierarchyCorridors" => {
            direct(SelectedRefinement::HierarchyCorridors);
            arena.refine_source_hierarchy_corridors(view, cancellation)
        }
        "HierarchyFanPorts" => {
            direct(SelectedRefinement::HierarchyFanPorts);
            arena.refine_source_hierarchy_fan(view, cancellation)
        }
        "OrdinaryLabelRoutes" => {
            direct(SelectedRefinement::OrdinaryLabelRoutes);
            arena.refine_source_ordinary_labels(view, cancellation)
        }
        "OrdinaryDetours" => {
            direct(SelectedRefinement::OrdinaryDetours);
            arena.refine_source_ordinary_detours(view, cancellation)
        }
        "OrdinaryFanLanes" => {
            direct(SelectedRefinement::OrdinaryFanLanes);
            let selected = scenario
                .selection
                .iter()
                .map(|id| {
                    arena
                        .ordered_graph
                        .edges
                        .iter()
                        .position(|edge| edge.id == *id)
                        .unwrap()
                })
                .collect::<Vec<_>>();
            arena.refine_source_ordinary_fan(view, &selected, cancellation)
        }
        "" => arena.refine_source_selected_routes_observed(view, cancellation, direct),
        name => panic!("unknown selected route operation {name}"),
    };
    let status = match result {
        Err(Error::Cancelled) => "cancelled".into(),
        Err(error) => format!("error: {error:?}"),
        Ok(()) => "ok".into(),
    };
    let routes = (0..arena.ordered_graph.edges.len())
        .map(|slot| {
            arena
                .selected_route(slot)
                .iter()
                .map(|point| {
                    [point.x, point.y].map(|coordinate| format!("{:016x}", coordinate.to_bits()))
                })
                .collect()
        })
        .collect();
    Observation {
        status,
        polls: polls.get(),
        operations,
        routes,
        capacities: (0..arena.ordered_graph.edges.len())
            .map(|slot| {
                arena
                    .edge_routes
                    .get(&slot)
                    .map_or(0, |points| points.capacity())
            })
            .collect(),
        backing_preserved: before
            .into_iter()
            .enumerate()
            .map(|(slot, prior)| {
                prior == arena.edge_routes.get(&slot).map(|points| points.as_ptr())
            })
            .collect(),
    }
}
