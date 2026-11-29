// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_edge_router,route_flavor_worker}_test.go.

use super::*;

#[derive(Deserialize)]
struct Case {
    name: String,
    input: SourceRouteFlavorScenario,
    expected: Value,
    expected_amd64: Option<Value>,
}

fn check(prefix: &str, count: usize) {
    let cases: Vec<Case> = serde_json::from_str(include_str!("testdata/named.json")).unwrap();
    let matching = cases
        .into_iter()
        .filter(|record| record.name.starts_with(prefix))
        .collect::<Vec<_>>();
    assert_eq!(matching.len(), count, "{prefix}");
    for case in matching {
        let amd64 = if cfg!(target_arch = "aarch64") {
            None
        } else {
            case.expected_amd64
        };
        assert_eq!(
            observe(case.input).unwrap(),
            amd64.unwrap_or(case.expected),
            "{}",
            case.name
        );
    }
}

#[test]
fn source_sort_edges_top_down_left_right() {
    check("named-top-down-left-right", 1);
}

#[test]
fn source_sort_edges_preserves_equal_distance_order() {
    check("named-distance-ties", 2);
}

#[test]
fn source_sort_edges_preserves_cluster_ties() {
    check("named-cluster-ties", 1);
}

#[test]
fn source_sort_edges_preserves_unordered_distance_ties() {
    check("named-nan-ties", 2);
    check("source-symmerge-", 4);
}

#[test]
fn source_route_flavor_aggregate_failure_rejects_successful_fallback() {
    check("named aggregate failure", 1);
    check("aggregate limit after", 1);
}

#[test]
fn source_route_flavor_candidate_filtering_uses_first_error_and_last_success() {
    check("named ordinary error allows", 1);
    check("first failure wins", 1);
    check("a later", 2);
    check("no responses", 1);
    check("optional", 3);
}

#[test]
fn source_route_flavor_compares_declared_order_and_strict_pinned_precision() {
    check("strict score tolerance", 5);
    check("declared ties", 1);
    check("negative infinity", 1);
    check("normal empty outcome", 1);
}

#[test]
fn source_route_flavor_checks_optional_captions_only_for_better_candidates() {
    check("caption", 2);
    check("competitive caption", 1);
}
