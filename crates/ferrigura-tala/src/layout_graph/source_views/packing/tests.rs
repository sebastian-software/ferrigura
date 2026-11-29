// SPDX-License-Identifier: MPL-2.0

use serde_json::{Value, json};

use super::super::tests::arena;
use super::*;
use crate::{Point, limits::Cancellation};

fn fixture(name: &str) -> GraphArena {
    let mut arena = arena(9, &[[3, 5], [5, 8], [4, 1], [7, 0]]);
    let view = arena.root();
    let containers = arena.containers_mut(view);
    containers.insert(None, vec![0, 1, 2]);
    containers.insert(Some(0), vec![3, 4, 5, 6, 7]);
    containers.insert(Some(3), vec![8]);
    for (node, parent) in [(3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 3)] {
        arena.ordered_graph.nodes[node].parent = Some(parent);
    }
    for node in [0, 3] {
        arena.node_state[node].is_container = true;
    }
    for (i, state) in arena.node_state.iter_mut().enumerate() {
        let index = f64::from(u32::try_from(i).unwrap());
        state.top_left = Some(Point {
            x: index * 70.0,
            y: index * 10.0,
        });
    }
    if name == "fixed" {
        for node in [5, 2] {
            arena.ordered_graph.nodes[node].fixed_top_left = arena.node_state[node].top_left;
        }
        arena.node_state[6].nears.insert(2);
        arena.node_state[2].nears.insert(6);
    }
    if name == "incident-duplicate" {
        arena.ordered_graph.nodes[3].incident_edges.push(0);
    }
    if name == "incident-missing" {
        arena.ordered_graph.nodes[7].incident_edges.clear();
    }
    for (slot, edge) in arena.ordered_graph.edges.iter().enumerate() {
        let from = arena.node_state[edge.from].top_left.unwrap();
        let to = arena.node_state[edge.to].top_left.unwrap();
        if name == "nested-routed" || name == "routed-partial" && slot == 0 {
            arena.edge_routes.insert(slot, vec![from, to]);
        }
        if name == "route-single-point" && slot == 0 {
            arena.edge_routes.insert(slot, vec![from]);
        }
    }
    arena
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "BinPack", limit).unwrap()
}

fn ids(arena: &GraphArena, nodes: &[usize]) -> Vec<i64> {
    nodes
        .iter()
        .map(|&node| arena.ordered_graph.nodes[node].id)
        .collect()
}

fn observation(input: &Value) -> Value {
    let name = input["name"].as_str().unwrap();
    let root_id = input["root"].as_i64().unwrap();
    let root = usize::try_from(root_id - 1).ok();
    let arena = fixture(name);
    let view = arena.root();
    let mut guard = work(i64::MAX);
    if input["inventoryWork"].as_i64().unwrap() > 0 {
        let result = arena.source_packing_inventory(view, root, &mut guard);
        let error = result.is_err();
        let (routed, incident) = result.map_or((false, Vec::new()), |inventory| {
            let edges = inventory
                .incident_routes
                .into_iter()
                .map(|slot| arena.ordered_graph.edges[slot].id)
                .collect();
            (inventory.routes_placed, edges)
        });
        return json!({
            "name": name, "root": root_id, "routed": routed, "fixed": null, "crossing": null,
            "movable": null, "work": 0, "inventoryWork": guard.used(), "incident": incident,
            "error": error,
        });
    }
    let routed = name == "nested-routed";
    let result = arena
        .source_packing_components(view, root, routed, &mut guard)
        .unwrap();
    let rows = |groups: &[Vec<usize>]| {
        groups
            .iter()
            .map(|row| ids(&arena, row))
            .collect::<Vec<_>>()
    };
    json!({
        "name": name, "root": root_id, "routed": routed, "fixed": ids(&arena, &result.fixed),
        "crossing": rows(&result.crossing), "movable": rows(&result.movable), "work": guard.used(),
        "inventoryWork": 0, "incident": null, "error": false,
    })
}

#[test]
fn source_packing_membership_matches_pinned_go() {
    let observations: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-packing-membership.json"
    ))
    .unwrap();
    assert_eq!(observations.len(), 30);
    for expected in observations {
        let actual = observation(&expected);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_PACK_MEMBERSHIP {actual}");
        }
        assert_eq!(actual, expected);
    }
}

fn geometry_fixture(name: &str) -> GraphArena {
    use super::super::{ClusterId, ClusterView};
    use crate::layout_graph::Arrangement;
    use crate::node_shape::D2ShapeKind;
    let mut arena = arena(8, &[[1, 3], [1, 4], [1, 5], [2, 4], [3, 7], [2, 6]]);
    let view = arena.root();
    arena.containers_mut(view).insert(None, vec![0, 7]);
    arena.containers_mut(view).insert(Some(0), (1..7).collect());
    for (slot, [x, y, width, height]) in [
        [0.25, 1.125, 600., 450.],
        [10.5, 82.25, 20.125, 26.75],
        [81.125, 14.5, 22., 20.],
        [200., 82.5, 82., 36.],
        [102.5, 112., 32., 70.],
        [20., 225., 28., 38.],
        [108., 160., 60., 20.],
        [240., 90., 60., 70.],
    ]
    .into_iter()
    .enumerate()
    {
        let node = &mut arena.ordered_graph.nodes[slot];
        node.parent = (1..7).contains(&slot).then_some(0);
        node.width = width;
        node.height = height;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    arena.node_state[0].is_container = true;
    if name == "table" {
        arena.node_state[1].source_shape = Some(D2ShapeKind::Table);
    }
    let arrangement = match name {
        "row" => Some(Arrangement::Row),
        "column" => Some(Arrangement::Column),
        "unarranged" => None,
        _ => return arena,
    };
    arena.node_state[3].is_cluster_vessel = true;
    let id = ClusterId(arena.cluster_records.len());
    arena.cluster_records.push(ClusterView {
        vessel: Some(3),
        arrangement,
        ..ClusterView::default()
    });
    arena.clusters_mut(view).insert(3, id);
    arena
}

#[test]
fn source_packing_geometry_matches_pinned_go() {
    let observations: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-packing-geometry.json"
    ))
    .unwrap();
    assert_eq!(observations.len(), 25);
    let bits = |p: Point| {
        [
            format!("{:016x}", p.x.to_bits()),
            format!("{:016x}", p.y.to_bits()),
        ]
    };
    for expected in observations {
        let name = expected[0].as_str().unwrap();
        let id = expected[1].as_u64().unwrap();
        let arena = geometry_fixture(name);
        let view = arena.root();
        let packed = [1, 2, 3, 5, 7];
        let mut guard = work(i64::MAX);
        let value = match id {
            0 | 1 => {
                let points = arena
                    .packing_placement_candidates(&packed, Some(0), true, id == 1, &mut guard)
                    .unwrap();
                json!(points.into_iter().map(bits).collect::<Vec<_>>())
            }
            2 => {
                let segments = arena
                    .packing_estimate_routes(view, &packed, [40., 62.], &mut guard)
                    .unwrap();
                json!(
                    segments
                        .into_iter()
                        .map(|pair| pair.map(bits))
                        .collect::<Vec<_>>()
                )
            }
            3 => json!(bits(
                arena
                    .packing_root_origin(view, Some(0), &packed, &mut guard)
                    .unwrap()
            )),
            4 => json!(
                arena
                    .packing_blocks_routes(
                        view,
                        &[1],
                        &[vec![6]],
                        &[[Point { x: 0., y: 100. }, Point { x: 300., y: 100. }]],
                        [40., 62.],
                        &mut guard,
                    )
                    .unwrap()
            ),
            _ => unreachable!(),
        };
        let actual = json!([name, id, guard.used(), value]);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_PACK_GEOMETRY {actual}");
        }
        assert_eq!(actual, expected);
    }
}

fn score_fixture(name: &str) -> (GraphArena, Option<usize>) {
    use crate::{
        label_geometry::{CaptionAlignment::Middle, CaptionPosition},
        layout_graph::Label,
        ovg_seed::D2ShapeKind,
    };
    let grouped = matches!(
        name,
        "cluster-vessel" | "sequence-vessel" | "cluster-rollback"
    );
    let mut arena = arena(if grouped { 6 } else { 4 }, &[]);
    let view = arena.root();
    let root = (!matches!(
        name,
        "canvas" | "caption-pair" | "caption-icon" | "oversized" | "near"
    ) && !grouped)
        .then_some(0);
    if root.is_some() {
        arena.node_state[0].is_container = true;
        arena.containers_mut(view).insert(None, vec![0]);
    } else {
        arena.view_mut(view).nodes.remove(0);
    }
    arena.containers_mut(view).insert(root, vec![1, 2, 3]);
    for (slot, [x, y, width, height]) in [
        [11., 15., 410., 270.],
        [2.125, 0.375, 30.25, 20.75],
        [45.875, 4.625, 30.25, 20.75],
        [104.375, 89.125, 30.25, 20.75],
    ]
    .into_iter()
    .enumerate()
    {
        let node = &mut arena.ordered_graph.nodes[slot];
        node.parent = (slot > 0).then_some(root).flatten();
        node.width = width;
        node.height = height;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    if root.is_none() && name != "canvas" && !grouped {
        for (slot, width, position) in [
            (1, 54., CaptionPosition::Right(Middle)),
            (2, 60., CaptionPosition::Left(Middle)),
        ] {
            let node = &mut arena.ordered_graph.nodes[slot];
            node.label = Some(Label {
                text: String::new(),
                width,
                height: 14.,
            });
            node.packing_decoration.label_position = Some(position);
            node.packing_decoration.label_position_fixed = slot == 1 || name != "oversized";
        }
    }
    if matches!(name, "caption-icon" | "oversized") {
        let decoration = &mut arena.ordered_graph.nodes[2].packing_decoration;
        decoration.icon_position = Some(CaptionPosition::Top(Middle));
        decoration.icon_position_fixed = true;
    }
    if name == "near" {
        arena.node_state[1].nears.insert(2);
        arena.node_state[2].nears.insert(1);
    }
    if matches!(
        name,
        "width-reserved" | "width-penalty" | "grid" | "grid-unequal" | "frame-oval" | "fixed-child"
    ) {
        arena.ordered_graph.nodes[0].desired_width =
            Some(if name == "width-penalty" { 160. } else { 300. });
    }
    if matches!(name, "height-reserved" | "grid" | "grid-unequal") {
        arena.ordered_graph.nodes[0].desired_height = Some(250.);
    }
    if name == "grid-unequal" {
        arena.ordered_graph.nodes[2].width += 0.25;
    }
    if name == "frame-oval" {
        arena.node_state[0].source_shape = Some(D2ShapeKind::Oval);
    }
    if name == "fixed-child" {
        arena.ordered_graph.nodes[1].fixed_top_left = Some(Point { x: 0.5, y: 0.25 });
    }
    if grouped {
        use super::super::{ClusterId, ClusterView, SequenceId, SequenceView};
        use crate::layout_graph::{Arrangement, source_sequences::sequence_advance};
        arena.view_mut(view).nodes.truncate(3);
        let origin = arena.node_state[1].top_left.unwrap();
        let sequence = name == "sequence-vessel";
        let [first, second] = if sequence {
            [80., sequence_advance(80.)]
        } else {
            [20., 30.]
        };
        for (index, slot) in [4, 5].into_iter().enumerate() {
            let body = &mut arena.ordered_graph.nodes[slot];
            body.width = first;
            body.height = 20.;
            arena.node_state[slot].top_left = Some(Point {
                x: origin.x + f64::from(u32::try_from(index).unwrap()) * second,
                y: origin.y,
            });
            if sequence {
                arena.node_state[slot].sequence = Some(SequenceId(0));
            } else {
                arena.node_state[slot].cluster = Some(ClusterId(0));
            }
        }
        arena.ordered_graph.nodes[1].width = first + second;
        arena.ordered_graph.nodes[1].height = 20.;
        if sequence {
            arena.sequence_records.push(SequenceView {
                vessel: Some(1),
                nodes: vec![4, 5].into(),
                owner: Some(view),
                ..SequenceView::default()
            });
            arena.sequences_mut(view).insert(1, SequenceId(0));
        } else {
            arena.node_state[1].is_cluster_vessel = true;
            arena.cluster_records.push(ClusterView {
                vessel: Some(1),
                nodes: vec![4, 5].into(),
                arrangement: Some(Arrangement::Row),
                padding: 10.,
                ..ClusterView::default()
            });
            arena.clusters_mut(view).insert(1, ClusterId(0));
            if name == "cluster-rollback" {
                for slot in [1, 2, 3] {
                    arena.node_state[slot].top_left = Some(Point { x: 0., y: 0. });
                }
                arena.sync_cluster_geometry(ClusterId(0)).unwrap();
            }
        }
    }
    (arena, root)
}

#[test]
fn source_packing_score_matches_pinned_go() {
    use super::score::PackingFrame;
    let observations: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-packing-score.json"
    ))
    .unwrap();
    assert_eq!(observations.len(), 36);
    for expected in observations {
        let name = expected[0].as_str().unwrap();
        let mode = expected[1].as_u64().unwrap();
        let (mut arena, root) = score_fixture(name);
        let children = [1, 2, 3];
        let mut guard = work(i64::MAX);
        let mut frame =
            PackingFrame::new(&arena, arena.root(), root, &children, &mut guard).unwrap();
        if mode != 0 {
            frame = frame
                .for_candidates(&arena, &children[..2], &children[2..], root, &mut guard)
                .unwrap();
        }
        if mode == 2 {
            let point = arena.node_state[3].top_left.as_mut().unwrap();
            point.x -= 70.;
            point.y -= 85.;
        }
        let score = frame.score(&arena, &children, &mut guard).unwrap();
        let actual = json!([
            name,
            mode,
            guard.used(),
            score.decoration_body_overlaps,
            score.decoration_pairs,
            format!("{:016x}", score.excess_area.to_bits()),
            format!("{:016x}", score.footprint.to_bits())
        ]);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_PACK_SCORE {actual}");
        }
        assert_eq!(actual, expected);
    }
}

#[test]
fn source_packing_stage_matches_pinned_go() {
    let observations: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-packing-stage.json"
    ))
    .unwrap();
    assert_eq!(observations.len(), 80);
    let mut differences = Vec::new();
    for expected in observations {
        let name = expected[0].as_str().unwrap();
        let limit = expected[1].as_i64().unwrap();
        let (mut arena, _) = score_fixture(name);
        if name == "frame-circle" {
            arena.node_state[0].source_shape = Some(crate::node_shape::D2ShapeKind::Circle);
            arena.ordered_graph.nodes[0].height = 410.;
            arena.ordered_graph.nodes[0].desired_width = Some(300.);
        }
        let view = arena.root();
        let mut guard = work(limit);
        let result = arena.source_bin_pack_atomic(view, None, Cancellation::None, &mut guard);
        let mut observed = arena.view(view).nodes.clone();
        if matches!(
            name,
            "cluster-vessel" | "sequence-vessel" | "cluster-rollback"
        ) {
            observed.extend([4, 5]);
        }
        let geometry = observed
            .iter()
            .map(|&slot| {
                let point = arena.node_state[slot].top_left.unwrap();
                let node = &arena.ordered_graph.nodes[slot];
                [point.x, point.y, node.width, node.height]
                    .map(|value| format!("{:016x}", value.to_bits()))
            })
            .collect::<Vec<_>>();
        let actual = json!([name, limit, guard.used(), result.is_err(), geometry]);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_PACK_STAGE {actual}");
        }
        if expected != actual {
            differences.push(json!([
                name,
                limit,
                [expected[2], actual[2]],
                [expected[3], actual[3]],
                if expected[4] == actual[4] {
                    Value::Null
                } else {
                    json!([expected[4], actual[4]])
                }
            ]));
        }
    }
    assert!(
        differences.is_empty(),
        "\n{}",
        serde_json::to_string_pretty(&differences).unwrap()
    );
}

#[test]
fn source_bin_pack_score_guarded_matches_legacy_policy() {
    use super::score::{PackingFrame, PackingScore};

    let mut arena = arena(3, &[]);
    let view = arena.root();
    for (slot, [x, y, width, height]) in
        [[0., 0., 80., 20.], [90., 40., 20., 30.], [0., 0., 1., 1.]]
            .into_iter()
            .enumerate()
    {
        let node = &mut arena.ordered_graph.nodes[slot];
        node.width = width;
        node.height = height;
        arena.node_state[slot].top_left = Some(Point { x, y });
    }
    // The pinned fixture supplies requested frame dimensions on a detached root.
    arena.node_state[2].graph = None;
    for (root, [width, height], shortfall) in [
        (None, [None, None], 0.0_f64),
        (Some(2), [Some(300.), None], 190.0),
        (Some(2), [None, Some(250.)], 180.0),
    ] {
        arena.ordered_graph.nodes[2].desired_width = width;
        arena.ordered_graph.nodes[2].desired_height = height;
        let mut guard = work(i64::MAX);
        let frame = PackingFrame::new(&arena, view, root, &[0, 1], &mut guard).unwrap();
        let actual = frame.score(&arena, &[0, 1], &mut guard).unwrap();
        let expected = 110. * 70. + (110.0_f64 - 70.).powi(2) * 0.5 + shortfall.powi(2) * 0.5;
        assert_eq!(
            actual,
            PackingScore {
                footprint: expected,
                ..PackingScore::default()
            }
        );
    }
}

#[test]
fn source_packing_score_orders_collision_and_frame_costs() {
    use super::score::PackingScore;

    let collision = PackingScore {
        decoration_body_overlaps: 1,
        footprint: 10.,
        ..PackingScore::default()
    };
    let clear = PackingScore {
        excess_area: 1e19,
        footprint: 1e20,
        ..PackingScore::default()
    };
    let within_frame = PackingScore {
        footprint: 1e25,
        ..PackingScore::default()
    };
    assert!(clear.compare(collision).is_lt());
    assert!(within_frame.compare(clear).is_lt());
}

#[test]
fn source_routed_packing_matches_pinned_go() {
    let rows: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../tools/tala-pilot/fixtures/source-routed-packing.json"
    ))
    .unwrap();
    assert_eq!(rows.len(), 55);
    let mut differences = Vec::new();
    let bits = |coordinate: f64| format!("{:016x}", coordinate.to_bits());
    for expected in rows {
        let name = expected[0].as_str().unwrap();
        let root = usize::try_from(expected[1].as_i64().unwrap()).ok();
        let bodies = expected[2].as_array().unwrap();
        let edges = expected[3].as_array().unwrap();
        let ends = edges
            .iter()
            .map(|edge| {
                std::array::from_fn(|i| {
                    usize::try_from(edge["endpoints"][i].as_u64().unwrap()).unwrap()
                })
            })
            .collect::<Vec<_>>();
        let mut arena = arena(bodies.len(), &ends);
        let view = arena.root();
        arena.containers_mut(view).clear();
        for (slot, record) in bodies.iter().enumerate() {
            let [x, y, width, height] =
                std::array::from_fn(|i| record["body"][i].as_f64().unwrap());
            let parent = usize::try_from(record["parent"].as_i64().unwrap()).ok();
            let body = &mut arena.ordered_graph.nodes[slot];
            [body.width, body.height] = [width, height];
            body.parent = parent;
            body.desired_width = record["desiredWidth"].as_f64();
            body.fixed_top_left = record["fixed"].as_array().map(|f| Point {
                x: f[0].as_f64().unwrap(),
                y: f[1].as_f64().unwrap(),
            });
            arena.node_state[slot].top_left = Some(Point { x, y });
            arena
                .containers_mut(view)
                .entry(parent)
                .or_default()
                .push(slot);
            if let Some(parent) = parent {
                arena.node_state[parent].is_container = true;
            }
        }
        for (slot, record) in edges.iter().enumerate() {
            arena.ordered_graph.edges[slot].is_curve = record["curve"].as_bool().unwrap();
            let capacity = usize::try_from(record["capacity"].as_u64().unwrap()).unwrap();
            let mut points = Vec::with_capacity(capacity);
            if let Some(route) = record["route"].as_array() {
                points.extend(route.iter().map(|p| Point {
                    x: p[0].as_f64().unwrap(),
                    y: p[1].as_f64().unwrap(),
                }));
            }
            arena.edge_routes.insert(slot, points);
        }
        let backing = (0..edges.len())
            .map(|edge| arena.edge_routes[&edge].as_ptr())
            .collect::<Vec<_>>();
        let limit = expected[4].as_i64().unwrap();
        let mut guard = work(limit);
        let result = arena.source_bin_pack_atomic(view, root, Cancellation::None, &mut guard);
        for (edge, original) in backing.into_iter().enumerate() {
            assert_eq!(
                arena.edge_routes[&edge].as_ptr(),
                original,
                "{name}, work limit {limit}, edge {edge}"
            );
        }
        let geometry = arena
            .view(view)
            .nodes
            .iter()
            .map(|&slot| {
                let point = arena.node_state[slot].top_left.unwrap();
                let node = &arena.ordered_graph.nodes[slot];
                [point.x, point.y, node.width, node.height].map(bits)
            })
            .collect::<Vec<_>>();
        let routes = (0..edges.len())
            .map(|edge| {
                arena.edge_routes[&edge]
                    .iter()
                    .map(|p| [p.x, p.y].map(bits))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let actual = json!([
            name,
            expected[1],
            expected[2],
            expected[3],
            limit,
            guard.used(),
            result.is_err(),
            geometry,
            routes
        ]);
        if std::env::var_os("TALA_SOURCE_PACKING_TRACE").is_some() {
            println!("FERRIGURA_ROUTED_PACK {actual}");
        }
        if expected != actual {
            differences.push(json!([
                name,
                limit,
                [expected[5], actual[5]],
                [expected[6], actual[6]],
                if expected[7] == actual[7] {
                    Value::Null
                } else {
                    json!([expected[7], actual[7]])
                },
                if expected[8] == actual[8] {
                    Value::Null
                } else {
                    json!([expected[8], actual[8]])
                }
            ]));
        }
    }
    assert!(
        differences.is_empty(),
        "\n{}",
        serde_json::to_string_pretty(&differences).unwrap()
    );
}

#[test]
fn routed_candidate_rejection_restores_the_same_route_storage_before_retry() {
    use super::super::{PlacementCandidate, PlacementTransactionOptions};

    let mut arena = arena(3, &[[0, 1]]);
    for (node, coordinate) in arena.node_state.iter_mut().zip([0., 500., 1000.]) {
        node.top_left = Some(Point {
            x: coordinate,
            y: coordinate,
        });
    }
    arena.view_mut(arena.root()).cell_size = 0.;
    arena.ordered_graph.edges[0].target_arrow = false;
    let view = arena.root();
    let initial = [
        Point { x: 10., y: 5. },
        Point { x: 250., y: 5. },
        Point { x: 250., y: 505. },
        Point { x: 500., y: 505. },
    ];
    let route = super::atomicity_tests::exact_route_fixture(initial);
    let backing = route.as_ptr();
    let capacity = route.capacity();
    let initialized = route.initialized_backing().to_vec();
    arena.edge_routes.insert(0, route);

    let mut guard = work(i64::MAX);
    let mut transaction = arena
        .begin_placement_transaction_with_routes(
            view,
            PlacementTransactionOptions {
                ignore_container_escape: true,
                ..PlacementTransactionOptions::default()
            },
            true,
            &mut guard,
        )
        .unwrap();
    let first = transaction.commit(&mut arena, Cancellation::None, &mut guard, |arena, _| {
        let points = arena.edge_routes.get_mut(&0).unwrap();
        points[0].x = 999.;
        points[0] = Point { x: 777., y: 888. };
        points.push(Point { x: 500., y: 500. });
        Err(Error::InvalidGraph)
    });
    assert_eq!(first, Err(Error::InvalidGraph));
    let assert_original = |arena: &GraphArena, stage| {
        let route = &arena.edge_routes[&0];
        assert_eq!(route.as_ptr(), backing);
        assert_eq!(route.capacity(), capacity);
        assert_eq!(route, &initial);
        assert_eq!(route.initialized_backing(), initialized);
        super::atomicity_tests::emit_route_backing(stage, route);
    };
    assert_original(&arena, "after rejection");

    let second = transaction.commit(&mut arena, Cancellation::None, &mut guard, |arena, _| {
        assert_eq!(arena.edge_routes[&0], initial);
        assert_eq!(arena.edge_routes[&0].capacity(), capacity);
        assert_eq!(arena.edge_routes[&0].initialized_backing(), initialized);
        Ok(PlacementCandidate::Accepted)
    });
    assert_eq!(second, Ok(PlacementCandidate::Accepted));
    assert_original(&arena, "after retry");
}

#[test]
fn source_routed_container_retains_the_original_box_for_unsupported_shrink_shapes() {
    use super::routed_container::RoutedBox;
    use crate::{geometry::Box, ovg_seed::D2ShapeKind};

    let original = Box {
        x: 0.,
        y: 0.,
        width: 300.,
        height: 300.,
    };
    for (shape, is_3d, is_multiple) in [
        (D2ShapeKind::Oval, false, false),
        (D2ShapeKind::Square, true, false),
        (D2ShapeKind::Square, false, true),
        (D2ShapeKind::Image, false, false),
    ] {
        let mut arena = arena(3, &[[0, 2]]);
        let view = arena.root();
        arena.containers_mut(view).insert(None, vec![0, 2]);
        arena.containers_mut(view).insert(Some(0), vec![1]);
        for (slot, [x, y, width, height]) in [
            [0., 0., 300., 180.],
            [100., 100., 20., 20.],
            [90., -100., 20., 20.],
        ]
        .into_iter()
        .enumerate()
        {
            let node = &mut arena.ordered_graph.nodes[slot];
            [node.width, node.height] = [width, height];
            arena.node_state[slot].top_left = Some(Point { x, y });
        }
        arena.ordered_graph.nodes[1].parent = Some(0);
        arena.node_state[0].source_shape = Some(shape);
        arena.node_state[0].is_container = true;
        let frame = &mut arena.ordered_graph.nodes[0].packing_decoration;
        frame.is_3d = is_3d;
        frame.is_multiple = is_multiple;
        arena.edge_routes.insert(
            0,
            vec![Point { x: 100., y: 0. }, Point { x: 100., y: -80. }],
        );
        let mut guard = work(1_000_000);
        let decision = arena
            .packing_routed_container_decision(view, 0, original, &[0], &mut guard)
            .unwrap();
        assert_eq!(
            decision,
            RoutedBox::Original,
            "{shape:?}, {is_3d}, {is_multiple}"
        );
    }
}
