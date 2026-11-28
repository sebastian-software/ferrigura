// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use crate::limits::MAX_BIN_PACK_WORK_UNITS;
use crate::placement::routed_inventory::tests::positioned;

#[test]
fn placement_candidates_match_pinned_table_and_fixed_origin_inventory() {
    let (mut graph, layout) = positioned(
        &[
            ("container", None, [0.0, 0.0, 500.0, 430.0]),
            ("fixed", Some("container"), [80.0, 70.0, 20.0, 22.0]),
            ("table", Some("container"), [208.25, 131.5, 90.0, 80.0]),
            ("outside", None, [0.0, 100.0, 120.0, 140.0]),
        ],
        &[("fixed", "table", &[])],
    );
    graph.nodes[1].fixed_top_left = Some(Point { x: 30.0, y: 45.0 });
    graph.nodes[2].shape = Shape::Table;
    let measured: Graph = serde_json::from_value(serde_json::json!({
        "nodes": layout.nodes.iter().map(|node| serde_json::json!({
            "id": node.id, "shape": "rect", "isGroup": false,
            "width": node.width, "height": node.height, "label": "",
            "labelWidth": 0, "labelHeight": 0,
        })).collect::<Vec<_>>(),
        "edges":[{"id":"0", "source":"fixed", "target":"table", "sourceArrow":false,
          "targetArrow":true, "label":"", "labelWidth":0, "labelHeight":0}],
    }))
    .unwrap();
    let adjacency = placement_adjacency(&measured).unwrap();
    let reserves = [LoopExtents::default(); 4];
    let routed: &[&EdgeGeometry] = &[];
    let all = [
        [120.0, 70.0],
        [80.0, 112.0],
        [120.0, 92.0],
        [418.25, 131.5],
        [208.25, 231.5],
        [418.25, 211.5],
        [298.0, 25.0],
        [298.0, 212.0],
        [50.0, 212.0],
        [318.0, 25.0],
        [318.0, 212.0],
        [50.0, 232.0],
    ];
    for (routes, units) in [(None, 12), (Some(routed), 10)] {
        let pack = Pack {
            original: &layout.nodes,
            reserves: &reserves,
            components: &[],
            neighbors: &adjacency,
            edges: &[[1, 2]],
            route_anchors: &[],
            routed: routes,
            graph: Some(&graph),
            children: Some(&[1, 2]),
            frame: None,
            anchors: &[],
            ancestors: Some(&[vec![], vec![0], vec![0], vec![]]),
            allow_above: true,
            allow_left: true,
        };
        let mut work =
            WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap();
        let actual = pack
            .placement_candidates(&layout.nodes, &[3, 1, 2], &mut work)
            .unwrap();
        let expected: Vec<_> = all
            .into_iter()
            .enumerate()
            .filter(|(index, _)| routes.is_some() || *index != 2)
            .map(|(_, [x, y])| Point { x, y })
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(work.used(), units);
    }
}
