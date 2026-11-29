// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/placement_cost_test.go.

use serde_json::json;

use super::super::{GraphArena, tests::arena};
use super::*;
use crate::layout_graph::LayoutGraph;
use crate::limits::Cancellation;

fn routing_costs(crossing: f64, turn: f64, non_center_port: f64) -> RoutingCosts {
    RoutingCosts {
        crossing,
        turn,
        non_center_port,
    }
}

fn observed_costs(view: &GraphView) -> [f64; 3] {
    let costs = view.routing_costs();
    [costs.crossing, costs.turn, costs.non_center_port]
}

#[test]
fn source_placement_cost_snapshot_reattaches_the_original_cache() {
    let mut arena = arena(1, &[]);
    let root = arena.root();
    let view = arena.view_mut(root);
    view.edge_length_cache.extend([(1, 10.), (2, 20.)]);
    *view.routing_costs_mut() = routing_costs(30., 40., 50.);
    let original = view.edge_length_cache.alias();
    let snapshot = view.snapshot_placement_costs();

    view.edge_length_cache = EdgeLengthCache::default();
    view.edge_length_cache.insert(3, 300.);
    *view.routing_costs_mut() = routing_costs(300., 400., 500.);
    snapshot.restore(view);

    original.insert(99, 990.);
    let alias_value = view.edge_length_cache.get(&99);
    assert_eq!(alias_value, Some(990.));
    original.0.as_ref().unwrap().write().unwrap().remove(&99);
    assert_eq!(view.routing_costs(), routing_costs(30., 40., 50.));
    assert_eq!(view.edge_length_cache.len(), 2);
    let values = [1, 2].map(|key| view.edge_length_cache.get(&key));
    assert_eq!(values, [Some(10.), Some(20.)]);
    println!(
        "TALA_COST_CACHE {}",
        json!([
            "snapshot",
            [
                alias_value,
                observed_costs(view),
                view.edge_length_cache.len(),
                values
            ]
        ])
    );
}

#[test]
fn source_reset_retains_enabled_cache_and_preserves_disabled_mode() {
    let mut arena = arena(1, &[]);
    let root = arena.root();
    let view = arena.view_mut(root);
    let original = view.edge_length_cache.alias();
    view.edge_length_cache.insert(1, 10.);
    *view.routing_costs_mut() = routing_costs(20., 30., 40.);

    view.reset_placement_costs();
    original.insert(2, 20.);
    let via_alias = view.edge_length_cache.get(&2);
    assert_eq!(via_alias, Some(20.));
    assert_eq!(view.edge_length_cache.get(&1), None);
    assert_eq!(view.routing_costs(), RoutingCosts::default());

    view.edge_length_cache = EdgeLengthCache(None);
    view.reset_placement_costs();
    assert!(view.edge_length_cache.0.is_none());
    println!(
        "TALA_COST_CACHE {}",
        json!([
            "reset",
            [
                via_alias,
                observed_costs(view),
                view.edge_length_cache.0.is_none()
            ]
        ])
    );
}

#[test]
fn source_graph_json_publication_installs_an_enabled_independent_cache() {
    let mut destination = arena(1, &[]);
    let root = destination.root();
    destination.view(root).edge_length_cache.insert(1, 10.);
    let original = destination.view(root).edge_length_cache.alias();

    let mut staged = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    let staged_root = staged.root();
    *staged.view_mut(staged_root).routing_costs_mut() = routing_costs(2., 3., 4.);
    let cancellation = Some(Cancellation::None);
    let wire =
        GraphArena::marshal_source_graph(Some((&staged, staged_root)), cancellation).unwrap();
    GraphArena::unmarshal_source_graph(&wire, Some(&mut destination), cancellation).unwrap();

    let view = destination.view(destination.root());
    assert!(view.edge_length_cache.0.is_some());
    assert!(view.edge_length_cache.is_empty());
    assert_eq!(original.get(&1), Some(10.));
    original.insert(2, 20.);
    assert_eq!(view.edge_length_cache.get(&2), None);
    assert_eq!(view.routing_costs(), routing_costs(2., 3., 4.));
    println!(
        "TALA_COST_CACHE {}",
        json!([
            "publish",
            [
                view.edge_length_cache.0.is_some(),
                view.edge_length_cache.len(),
                original.get(&1),
                view.edge_length_cache.get(&2),
                observed_costs(view)
            ]
        ])
    );
}
