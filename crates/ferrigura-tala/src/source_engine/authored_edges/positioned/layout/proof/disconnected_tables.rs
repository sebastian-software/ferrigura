// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/disconnected_table_test.go.

use std::collections::BTreeMap;

use super::tree_captions::LayoutReceipt;

fn cases(test: &str) -> Vec<LayoutReceipt> {
    let rows: Vec<LayoutReceipt> =
        serde_json::from_str(include_str!("../disconnected-tables.json")).unwrap();
    rows.into_iter()
        .filter(|row| row.name.split('/').next() == Some(test))
        .collect()
}

fn exported_boxes(case: LayoutReceipt) -> BTreeMap<String, [i64; 4]> {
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
        .zip(layout.objects.into_iter().map(|shape| {
            let [x, y] = shape.top_left.unwrap();
            let [w, h] = shape.size.unwrap();
            [x, y, w, h].map(|value| value as i64)
        }))
        .collect()
}

#[test]
fn disconnected_sql_table_preserves_every_authored_tree_rank_offset() {
    let [without, with]: [_; 2] = cases("TestDisconnectedTablePreservesTreeRanks")
        .try_into()
        .ok()
        .unwrap();
    let without = exported_boxes(without);
    let with = exported_boxes(with);
    assert!(!without.contains_key("Registry"));
    assert!(with.contains_key("Registry"));
    for id in ["Verify", "Review", "Approve"] {
        for axis in 0..2 {
            assert_eq!(
                without[id][axis] - without["Intake"][axis],
                with[id][axis] - with["Intake"][axis],
                "{id} axis {axis}"
            );
        }
    }
}

#[test]
fn tree_junction_retains_fixed_coordinates_with_or_without_disconnected_sql_table() {
    let cases = cases("TestTreeJunctionRetainsFixedCoordinates");
    assert_eq!(cases.len(), 2);
    for (case, has_table) in cases.into_iter().zip([false, true]) {
        let shapes = exported_boxes(case);
        assert_eq!(shapes.contains_key("Registry"), has_table);
        assert_eq!(&shapes["Review"][..2], &[125, 165]);
        assert_eq!(&shapes["Reference"][..2], &[600, 165]);
    }
}

#[test]
fn tree_junction_stays_nearest_to_its_fixed_neighbor_among_all_shapes() {
    let mut cases = cases("TestTreeJunctionStaysNearFixedNeighbor");
    assert_eq!(cases.len(), 1);
    let shapes = exported_boxes(cases.pop().unwrap());
    let [ref_x, ref_y, ref_width, ref_height] = shapes["Reference"];
    assert_eq!([ref_x, ref_y], [600, 360]);
    assert!(shapes.contains_key("Registry"));
    let distance = |[x, y, width, height]: [i64; 4]| {
        let dx = 0.max(x - ref_x - ref_width).max(ref_x - x - width);
        let dy = 0.max(y - ref_y - ref_height).max(ref_y - y - height);
        dx * dx + dy * dy
    };
    let hub = distance(shapes["Hub"]);
    for (id, body) in shapes {
        if id != "Reference" {
            assert!(distance(body) >= hub, "{id}");
        }
    }
}
