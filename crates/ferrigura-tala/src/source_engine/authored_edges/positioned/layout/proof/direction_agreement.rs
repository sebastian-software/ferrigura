// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/direction_agreement_test.go.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::tree_captions::LayoutReceipt;
use super::*;

#[derive(Deserialize)]
struct Receipt {
    layouts: Vec<LayoutReceipt>,
}

fn layouts(test: &str) -> Vec<LayoutReceipt> {
    let Receipt { layouts } = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/source_engine/placement_axes/testdata/named-agreement.json"
    )))
    .unwrap();
    layouts.into_iter().filter(|row| row.name == test).collect()
}

fn doubled_centers(case: LayoutReceipt, axis: usize) -> BTreeMap<String, i64> {
    let ids: Vec<_> = case
        .scenario
        .input
        .graph
        .nodes
        .iter()
        .map(|node| node.id.clone())
        .collect();
    let layout = case.into_matching_layout();
    ids.into_iter()
        .zip(layout.objects.into_iter().map(|object| {
            // D2 exports position and dimension separately as integers.
            2 * object.top_left.unwrap()[axis] as i64 + object.size.unwrap()[axis] as i64
        }))
        .collect()
}

#[test]
fn parallel_returns_keep_workflow_direction_with_either_authored_arrow() {
    let cases = layouts("TestParallelReturnsKeepWorkflowDirection");
    assert_eq!(cases.len(), 2);
    for (case, reversed) in cases.into_iter().zip([false, true]) {
        let returns = &case.scenario.input.graph.edges[4..];
        assert_eq!(returns.len(), 4);
        for edge in returns {
            let (from, to) = if reversed { ("a", "d") } else { ("d", "a") };
            assert_eq!((edge.source.as_str(), edge.target.as_str()), (from, to));
            assert_eq!(
                [edge.source_arrow, edge.target_arrow],
                [reversed, !reversed]
            );
        }
        let centers = doubled_centers(case, 0);
        for (from, to) in [("a", "b"), ("b", "c"), ("c", "d"), ("b", "d")] {
            assert!(centers[from] < centers[to], "{from} -> {to}");
        }
    }
}

#[test]
fn parallel_returns_retain_a_completed_layout_with_better_direction_agreement() {
    let mut cases = layouts("TestParallelReturnsRetainBetterCompletedDrawing");
    assert_eq!(cases.len(), 1);
    let case = cases.pop().unwrap();
    let returns = &case.scenario.input.graph.edges[6..];
    assert_eq!(returns.len(), 8);
    assert!(
        returns
            .iter()
            .all(|edge| edge.source == "d" && edge.target == "a")
    );
    let centers = doubled_centers(case, 1);
    let votes = [
        ("a", "b"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("b", "e"),
        ("a", "c"),
        ("d", "a"),
    ];
    let net = votes
        .into_iter()
        .map(|(from, to)| match centers[to].cmp(&centers[from]) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        })
        .sum::<i32>();
    assert!(net >= 3, "{net}");
}
