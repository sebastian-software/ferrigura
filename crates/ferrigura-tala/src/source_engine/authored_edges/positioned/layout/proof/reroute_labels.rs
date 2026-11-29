// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2, d2talalayout/reroute_label_geometry_test.go.

use serde_json::Value;

use super::tree_captions::LayoutReceipt;
use crate::limits::Cancellation;
use crate::source_engine::authored_edges::{LabelGeometry, observe as translate};
use crate::{Error, Options};

fn receipts(test: &str) -> Vec<Value> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../reroute-label-geometry.json")).unwrap();
    cases
        .into_iter()
        .filter(|row| row["name"].as_str().unwrap().split('/').next() == Some(test))
        .collect()
}

fn assert_translation(test: &str, count: usize) {
    let rows = receipts(test);
    assert_eq!(rows.len(), count);
    for mut row in rows {
        let actual = translate(serde_json::from_value(row["input"].take()).unwrap()).unwrap();
        let expected: LabelGeometry = serde_json::from_value(row["expected"].take()).unwrap();
        assert_eq!(actual.error, None, "{}", row["name"]);
        assert_eq!(
            actual.edges[0].label_geometry.as_ref(),
            Some(&expected),
            "{}",
            row["name"]
        );
    }
}

#[test]
fn positioned_translation_preserves_existing_label_geometry() {
    assert_translation("TestTranslateGraphPreservesExistingEdgeLabelGeometry", 96);
}

#[test]
fn positioned_translation_keeps_fresh_label_placement_unset() {
    assert_translation("TestTranslateGraphKeepsFreshEdgeLabelPlacementUnset", 2);
}

#[test]
fn full_layout_ignores_existing_valid_label_geometry() {
    let rows = receipts("TestLayoutIgnoresValidExistingEdgeLabelGeometry");
    assert_eq!(rows.len(), 8);
    for mut row in rows {
        let expected = row.as_object_mut().unwrap().remove("expected").unwrap();
        row.as_object_mut()
            .unwrap()
            .extend(expected.as_object().unwrap().clone());
        serde_json::from_value::<LayoutReceipt>(row)
            .unwrap()
            .assert_layout();
    }
}

#[test]
fn invalid_edge_label_percentages_leave_the_host_graph_unchanged() {
    let rows = receipts("TestInvalidEdgeLabelPercentageIsRejectedAtomically");
    assert_eq!(rows.len(), 10);
    for mut row in rows {
        let mut input: super::AuthoredPositionedGraph =
            serde_json::from_value(row["input"].take()).unwrap();
        let old_objects: Vec<_> = (0..input.objects.len())
            .map(|slot| input.object_layout(slot))
            .collect();
        let old_order = input.edge_order.clone();
        let route = |graph: &super::AuthoredPositionedGraph, slot: usize| {
            let mut state = graph.edge_route(slot).unwrap();
            let percentage = state.label_percentage.take().map(f64::to_bits);
            (
                state,
                percentage,
                graph.edges[slot].authored_storage_identity(),
            )
        };
        let old_edges: Vec<_> = (0..input.edges.len())
            .map(|slot| route(&input, slot))
            .collect();
        let actual = match row["operation"].as_str().unwrap() {
            "Layout" => input.layout(
                None,
                &Options {
                    seeds: Some(vec![1]),
                    max_concurrency: 1,
                },
                || false,
            ),
            "RouteEdges" => input.route_selected(&[1], Cancellation::None),
            _ => panic!("unexpected operation: {}", row["operation"]),
        };
        assert_eq!(actual, Err(Error::InvalidGraph), "{}", row["name"]);
        assert_eq!(input.edge_order, old_order);
        assert_eq!(input.objects.len(), old_objects.len());
        assert_eq!(input.edges.len(), old_edges.len());
        for (slot, old) in old_objects.into_iter().enumerate() {
            assert_eq!(input.object_layout(slot), old);
        }
        for (slot, old) in old_edges.into_iter().enumerate() {
            assert_eq!(route(&input, slot), old);
        }
    }
}
