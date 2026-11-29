// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use super::*;
use crate::limits::MAX_BIN_PACK_WORK_UNITS;
use crate::placement::routed_inventory::tests::positioned;

#[test]
fn blocks_routes_observes_cancellation_during_the_packed_bounds_scan() {
    use crate::limits::{CancelReason, MAX_ENGINE_WORK_UNITS, WorkErrorKind};
    use std::cell::Cell;

    let body = |index: usize, x, y| NodeGeometry {
        id: index.to_string(),
        x,
        y,
        width: 10.0,
        height: 10.0,
    };
    let mut nodes: Vec<_> = (0..130)
        .map(|index| body(index, f64::from(index as u32) * 20.0, 0.0))
        .collect();
    nodes.push(body(1000, 0.0, 100.0));
    let packing: Vec<_> = (0..130).collect();
    let packed = [vec![130]];
    let reserves = vec![LoopExtents::default(); nodes.len()];
    let pack = Pack {
        original: &nodes,
        reserves: &reserves,
        components: &[],
        neighbors: &[],
        edges: &[],
        route_anchors: &[],
        routed: None,
        graph: None,
        children: None,
        frame: None,
        anchors: &[],
        ancestors: None,
        allow_above: true,
        allow_left: true,
    };
    let polls = Cell::new(0);
    let stop = || {
        polls.set(polls.get() + 1);
        (polls.get() > 1).then_some(CancelReason::Cancelled)
    };
    let mut work = WorkGuard::new(
        Cancellation::Poll(&stop),
        "BinPackRoutes",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    let blocked = pack
        .smallest_extents(&nodes, &packed, &mut work)
        .and_then(|gaps| pack.blocks_routes(&nodes, &packing, &packed, &[], gaps, &mut work));
    assert_eq!(blocked, Err(Error::Cancelled));
    assert_eq!(polls.get(), 2);
    assert_eq!(work.used(), 2);
    let error = work.finish().unwrap_err();
    assert_eq!(error.location, "BinPackRoutes");
    assert_eq!(
        error.kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
}

#[test]
fn outside_icon_reserve_keeps_sibling_clearance() {
    use crate::label_geometry::{CaptionAlignment::Middle, CaptionPosition::Right};

    for framed in [false, true] {
        let parent = framed.then_some("frame");
        let mut cases = Vec::new();
        if framed {
            cases.push(("frame", None, [0.0, 0.0, 200.0, 180.0]));
        }
        cases.push(("owner", parent, [0.0, 0.0, 80.0, 60.0]));
        for (fixed, sibling, expected) in [
            (false, false, 64.0),
            (true, false, 32.0),
            (true, true, 64.0),
        ] {
            let mut cases = cases.clone();
            if sibling {
                cases.push(("sibling", parent, [120.0, 0.0, 80.0, 60.0]));
            }
            let (mut graph, layout) = positioned(&cases, &[]);
            let owner = usize::from(framed);
            graph.nodes[owner].packing_decoration.icon_position = Some(Right(Middle));
            graph.nodes[owner].packing_decoration.icon_position_fixed = fixed;
            let reserves = vec![LoopExtents::default(); graph.nodes.len()];
            let pack = Pack {
                original: &layout.nodes,
                reserves: &reserves,
                components: &[],
                neighbors: &[],
                edges: &[],
                route_anchors: &[],
                routed: None,
                graph: Some(&graph),
                children: None,
                frame: None,
                anchors: &[],
                ancestors: None,
                allow_above: true,
                allow_left: true,
            };
            assert_eq!(
                pack.bounds_node(&layout.nodes, owner)
                    .unwrap()
                    .outside_icon_reserve(),
                expected
            );
        }
    }
}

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
