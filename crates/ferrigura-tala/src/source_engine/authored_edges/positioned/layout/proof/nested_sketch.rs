// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{large_nested_routing,large_routing}_test.go.

use serde::Deserialize;

use super::tree_captions::LayoutReceipt;
use crate::layout_graph::source_views::route_stage::route_component::observe_search_work;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SketchRouting {
    #[serde(flatten)]
    layout: LayoutReceipt,
    go_peak: u64,
    search_limit: u64,
}

#[test]
fn nested_sketch_routes_all_230_edges_within_the_source_search_budget() {
    let case: SketchRouting = serde_json::from_str(include_str!("../nested-sketch.json")).unwrap();
    assert_eq!(case.layout.name, "TestLargeNestedSketchRouting");
    assert_eq!(case.layout.scenario.seeds.as_deref(), Some([1].as_slice()));
    assert_eq!(case.search_limit, 120_000_000);
    assert!(case.go_peak > 0 && case.go_peak < case.search_limit);
    let (result, work) = observe_search_work(|| case.layout.into_matching_layout());
    assert_eq!(result.objects.len(), 168);
    assert_eq!(result.edges.len(), 230);
    assert!(result.edges.iter().all(|edge| edge.points.len() >= 2));
    let peak = work.into_iter().max().expect("completed route search work");
    assert!(peak > 0 && peak < case.search_limit);
    println!(
        "Nested Sketch peak route-search work: Go {}, Rust {peak}, limit {}",
        case.go_peak, case.search_limit
    );
}
