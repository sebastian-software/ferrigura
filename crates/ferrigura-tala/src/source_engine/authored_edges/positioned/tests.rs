// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/adapter_test.go.

use std::cell::Cell;

use super::*;
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct GoCase {
    name: String,
    scenario: AuthoredPositionedScenario,
    expected: RouteObservation,
}

fn load_case(name: &str) -> GoCase {
    let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-cases.json")).unwrap();
    cases.into_iter().find(|case| case.name == name).unwrap()
}

fn assert_case(name: &str) {
    let GoCase {
        scenario, expected, ..
    } = load_case(name);
    assert_eq!(observe(scenario).unwrap(), expected, "{name}");
}

#[test]
fn positioned_authored_routing_preserves_the_unselected_lifeline_destination() {
    assert_case("TestRouteEdgesPreservesUnselectedLifelineDestination");
    assert_case("lifeline/unselected-while-changing-selected");
    assert_case("lifeline/selected-attaches");
}

#[test]
fn positioned_authored_routing_preserves_sql_ports_in_both_directions() {
    assert_case("TestRouteEdgesPreservesSelectedSQLTableRowPorts");
    assert_case("table/reversed");
}

#[test]
fn positioned_authored_routing_checks_cancellation_before_publishing_the_patch() {
    let name = "lifeline/unselected-while-changing-selected";
    let AuthoredPositionedScenario {
        input: mut successful,
        requested,
    } = load_case(name).scenario;
    let polls = Cell::new(0);
    let count = || {
        polls.set(polls.get() + 1);
        None
    };
    successful
        .route_selected(&requested, Cancellation::Poll(&count))
        .unwrap();
    let final_poll = polls.get();
    assert!(final_poll > 1);

    let AuthoredPositionedScenario {
        mut input,
        requested,
        ..
    } = load_case(name).scenario;
    let originals: Vec<_> = (0..input.edges.len())
        .map(|slot| input.edge_route(slot))
        .collect();
    let storage: Vec<_> = input
        .edges
        .iter()
        .map(AuthoredEdge::authored_storage_identity)
        .collect();
    assert_ne!(successful.edge_route(requested[0]), originals[requested[0]]);
    polls.set(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == final_poll).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        input.route_selected(&requested, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), final_poll);
    for (slot, edge) in input.edges.iter().enumerate() {
        assert_eq!(input.edge_route(slot), originals[slot]);
        assert_eq!(edge.authored_storage_identity(), storage[slot]);
    }
}
