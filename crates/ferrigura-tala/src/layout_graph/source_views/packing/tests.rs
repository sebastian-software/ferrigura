// SPDX-License-Identifier: MPL-2.0

use serde_json::{Value, json};

use super::super::tests::arena;
use super::*;
use crate::{Point, limits::Cancellation};

fn fixture(name: &str) -> GraphArena {
    let mut arena = arena(9, &[[3, 5], [5, 8], [4, 1], [7, 0]]);
    let view = arena.root();
    let containers = arena.containers_mut(view);
    containers.insert(None, vec![0, 1, 2]);
    containers.insert(Some(0), vec![3, 4, 5, 6, 7]);
    containers.insert(Some(3), vec![8]);
    for (node, parent) in [(3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 3)] {
        arena.ordered_graph.nodes[node].parent = Some(parent);
    }
    for node in [0, 3] {
        arena.node_state[node].is_container = true;
    }
    for (i, state) in arena.node_state.iter_mut().enumerate() {
        let index = f64::from(u32::try_from(i).unwrap());
        state.top_left = Some(Point {
            x: index * 70.0,
            y: index * 10.0,
        });
    }
    if name == "fixed" {
        for node in [5, 2] {
            arena.ordered_graph.nodes[node].fixed_top_left = arena.node_state[node].top_left;
        }
        arena.node_state[6].nears.insert(2);
        arena.node_state[2].nears.insert(6);
    }
    if name == "incident-duplicate" {
        arena.ordered_graph.nodes[3].incident_edges.push(0);
    }
    if name == "incident-missing" {
        arena.ordered_graph.nodes[7].incident_edges.clear();
    }
    for (slot, edge) in arena.ordered_graph.edges.iter().enumerate() {
        let from = arena.node_state[edge.from].top_left.unwrap();
        let to = arena.node_state[edge.to].top_left.unwrap();
        if name == "nested-routed" || name == "routed-partial" && slot == 0 {
            arena.edge_routes.insert(slot, vec![from, to]);
        }
        if name == "route-single-point" && slot == 0 {
            arena.edge_routes.insert(slot, vec![from]);
        }
    }
    arena
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "BinPack", limit).unwrap()
}

fn ids(arena: &GraphArena, nodes: &[usize]) -> Vec<i64> {
    nodes
        .iter()
        .map(|&node| arena.ordered_graph.nodes[node].id)
        .collect()
}

fn observation(input: &Value) -> Value {
    let name = input["name"].as_str().unwrap();
    let root_id = input["root"].as_i64().unwrap();
    let root = usize::try_from(root_id - 1).ok();
    let arena = fixture(name);
    let view = arena.root();
    let mut guard = work(i64::MAX);
    if input["inventoryWork"].as_i64().unwrap() > 0 {
        let result = arena.source_packing_inventory(view, root, &mut guard);
        let error = result.is_err();
        let (routed, incident) = result.map_or((false, Vec::new()), |inventory| {
            let edges = inventory
                .incident_routes
                .into_iter()
                .map(|slot| arena.ordered_graph.edges[slot].id)
                .collect();
            (inventory.routes_placed, edges)
        });
        return json!({
            "name": name, "root": root_id, "routed": routed, "fixed": null, "crossing": null,
            "movable": null, "work": 0, "inventoryWork": guard.used(), "incident": incident,
            "error": error,
        });
    }
    let routed = name == "nested-routed";
    let result = arena
        .source_packing_components(view, root, routed, &mut guard)
        .unwrap();
    let rows = |groups: &[Vec<usize>]| {
        groups
            .iter()
            .map(|row| ids(&arena, row))
            .collect::<Vec<_>>()
    };
    json!({
        "name": name, "root": root_id, "routed": routed, "fixed": ids(&arena, &result.fixed),
        "crossing": rows(&result.crossing), "movable": rows(&result.movable), "work": guard.used(),
        "inventoryWork": 0, "incident": null, "error": false,
    })
}

#[test]
fn source_packing_membership_matches_pinned_go() {
    let observations: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-packing-membership.json"
    ))
    .unwrap();
    assert_eq!(observations.len(), 30);
    for expected in observations {
        let actual = observation(&expected);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_PACK_MEMBERSHIP {actual}");
        }
        assert_eq!(actual, expected);
    }
}
