// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/edge_routing_stage_resource_test.go.

use serde::Deserialize;

use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    first_route: Vec<Point>,
    second_route: Vec<Point>,
    first_used: u64,
    first_ovg: u64,
    limit: u64,
    second_used: u64,
    second_ovg: u64,
    error: String,
}

fn component(id: i64) -> GraphArena {
    let mut graph = arena(2, &[[0, 1]]);
    for slot in 0..2 {
        graph.ordered_graph.nodes[slot].id = id + slot as i64;
        graph.node_state[slot].top_left = Some(Point {
            x: 100.0 * slot as f64,
            y: 0.0,
        });
    }
    graph.ordered_graph.edges[0].target_arrow = false;
    graph.compute_cell_size(graph.root());
    graph
}

#[test]
fn source_routing_shares_aggregate_budget_across_successive_subgraphs() {
    let expected: Receipt = serde_json::from_str(include_str!("nested-budget.json")).unwrap();
    let mut aggregate = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut ovg_work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &aggregate).unwrap();
    let mut first = component(1);
    let mut second = component(100);
    first
        .route_source_component(
            first.root(),
            &[],
            Cancellation::None,
            &mut ovg_work,
            &mut aggregate,
        )
        .unwrap();
    assert_eq!(first.edge_routes[&0], expected.first_route);
    assert_eq!(aggregate.used(), expected.first_used);
    assert_eq!(ovg_work.usage()[3], expected.first_ovg);

    aggregate.limit = aggregate.used() + 1;
    assert_eq!(aggregate.limit(), expected.limit);
    let failed = second.route_source_component(
        second.root(),
        &[],
        Cancellation::None,
        &mut ovg_work,
        &mut aggregate,
    );
    assert!(matches!(failed, Err(Error::WorkLimit)));
    assert!(aggregate.limit_refused());
    assert_eq!(aggregate.used(), expected.second_used);
    assert_eq!(ovg_work.usage()[3], expected.second_ovg);
    assert_eq!(
        second
            .edge_routes
            .get(&0)
            .map(|points| points.as_slice())
            .unwrap_or_default(),
        expected.second_route
    );
    assert_eq!(first.edge_routes[&0], expected.first_route);
    assert!(expected.error.ends_with(&format!(
        "EdgeRouting work exceeds limit {}",
        expected.limit
    )));
}
