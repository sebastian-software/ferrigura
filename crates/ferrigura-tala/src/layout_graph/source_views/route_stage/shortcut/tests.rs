// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/shortcut_routes_test.go.

use std::cell::Cell;

use serde::Deserialize;
use serde_json::Value;

use super::{clearance::Projection, contacts::contacts_preserved, *};
use crate::{
    geometry::Box,
    layout_graph::source_views::{
        route_stage::proof::{SourceRouteStageScenario, source_shortcut_checkpoints},
        tests::arena,
    },
    limits::CancelReason,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    input: SourceRouteStageScenario,
    expected: Value,
    open_inventory: u64,
}

fn witnesses() -> Vec<Case> {
    serde_json::from_str(include_str!("testdata/named.json")).unwrap()
}

fn witness(name: &str) -> Case {
    witnesses()
        .into_iter()
        .find(|case| case.name == name)
        .unwrap()
}

fn compare(case: Case) {
    let actual = source_shortcut_checkpoints(vec![case.input]).unwrap();
    let rendered = serde_json::to_value(actual).unwrap();
    let mut expected = case.expected;
    if case.open_inventory > 0 {
        let used = rendered[0]["used"].as_u64().unwrap();
        assert!(expected["used"].as_u64().unwrap().abs_diff(used) <= case.open_inventory);
        expected["used"] = Value::from(used);
    }
    assert_eq!(rendered[0], expected, "{}", case.name);
}

fn matches(names: &[&str]) {
    for name in names {
        compare(witness(name));
    }
}

fn guard() -> SourceRouteGuard<'static> {
    SourceRouteGuard::new(Cancellation::None, MAX_ROUTE_STAGE_WORK).unwrap()
}

fn points(values: &[[f64; 2]]) -> Vec<Point> {
    values.iter().map(|&[x, y]| Point { x, y }).collect()
}

fn staircase() -> (GraphArena, ViewId) {
    witness("public-default").input.arena().unwrap()
}

fn tightened() -> Vec<Point> {
    points(&[[100., 250.], [400., 250.], [400., 50.], [500., 50.]])
}

#[test]
fn source_shortcut_removes_staircase_bends_and_keeps_signed_port_approaches() {
    matches(&[
        "public-default",
        "staircase-transpose",
        "two-independent-staircases",
    ]);
    let (mut arena, view) = staircase();
    let before = arena.edge_routes[&0].clone();
    arena
        .simplify_source_routes(view, Cancellation::None)
        .unwrap();
    assert_eq!(arena.edge_routes[&0], before);
    let backing = arena.edge_routes[&0].as_ptr();
    arena
        .shortcut_source_edge_routes(view, Cancellation::None)
        .unwrap();
    let after = &arena.edge_routes[&0];
    assert_ne!(backing, after.as_ptr());
    assert_eq!(bends(after), 2);
    assert_eq!(length(after), length(&before));
    assert_eq!(after.first(), before.first());
    assert_eq!(after.last(), before.last());
    assert!(same_direction(before[0], before[1], after[0], after[1]));
    assert!(same_direction(before[4], before[5], after[2], after[3]));
    let backing = after.as_ptr();
    let after = after.clone();
    arena
        .shortcut_source_edge_routes(view, Cancellation::None)
        .unwrap();
    assert_eq!(arena.edge_routes[&0].as_ptr(), backing);
    assert_eq!(arena.edge_routes[&0], after);
}

#[test]
fn source_shortcut_rejects_bodies_labels_walls_and_bad_approaches() {
    matches(&["node", "wall", "node-label", "icon", "route-label"]);
    for case in ["node", "wall"] {
        let (arena, view) = witness(case).input.arena().unwrap();
        assert!(
            !arena
                .shortcut_geometry_safe(view, 0, &tightened(), &[], &mut guard())
                .unwrap()
        );
    }
    let (arena, view) = staircase();
    let labels = [Box {
        x: 280.,
        y: 230.,
        width: 40.,
        height: 40.,
    }];
    assert!(
        !arena
            .shortcut_geometry_safe(view, 0, &tightened(), &labels, &mut guard())
            .unwrap()
    );
    for x in [60., 120.] {
        let candidate = points(&[[100., 250.], [x, 250.], [x, 50.], [500., 50.]]);
        assert!(
            !arena
                .shortcut_geometry_safe(view, 0, &candidate, &[], &mut guard())
                .unwrap()
        );
    }
}

#[test]
fn source_shortcut_retains_only_existing_short_legs() {
    let (mut arena, view) = staircase();
    arena.edge_routes.insert(
        0,
        points(&[
            [100., 250.],
            [200., 250.],
            [200., 150.],
            [300., 150.],
            [300., 60.],
            [400., 60.],
            [400., 50.],
            [500., 50.],
        ]),
    );
    for x in [400., 350.] {
        let candidate = points(&[
            [100., 250.],
            [300., 250.],
            [300., 60.],
            [x, 60.],
            [x, 50.],
            [500., 50.],
        ]);
        assert_eq!(
            arena.shortcut_geometry_safe(view, 0, &candidate, &[], &mut guard()),
            Ok(x == 400.)
        );
    }
}

#[test]
fn source_shortcut_preserves_contacts_across_segment_renumbering() {
    let (arena, _) = staircase();
    let before = &arena.edge_routes[&0];
    let after = tightened();
    for (segment, safe) in [
        ([[300., 220.], [300., 280.]], false),
        ([[300., 250.], [300., 300.]], false),
        ([[300., 250.], [350., 250.]], false),
        ([[150., 250.], [350., 250.]], false),
        ([[150., 250.], [180., 250.]], true),
        ([[150., 220.], [150., 280.]], true),
        ([[250., 300.], [350., 300.]], true),
    ] {
        assert_eq!(
            contacts_preserved(before, &after, &points(&segment), &mut guard()),
            Ok(safe)
        );
    }
}

#[test]
fn source_shortcut_refuses_to_turn_shared_corners_into_through_crossings() {
    let before = points(&[
        [0., 0.],
        [100., 0.],
        [100., 100.],
        [200., 100.],
        [200., 200.],
        [300., 200.],
        [300., 300.],
    ]);
    let after = points(&[[0., 0.], [300., 0.], [300., 300.]]);
    for other in [
        points(&[[100., -100.], [100., 300.]]),
        points(&[[100., -100.], [100., 0.], [100., 300.]]),
    ] {
        assert_eq!(
            contacts_preserved(&before, &after, &other, &mut guard()),
            Ok(false)
        );
    }
}

#[test]
fn source_shortcut_preserves_parallel_route_clearance() {
    let (mut arena, view) = witness("route-label").input.arena().unwrap();
    let from = &mut arena.node_state[2];
    from.top_left = Some(Point { x: 600., y: 170. });
    let to = &mut arena.node_state[3];
    to.top_left = Some(Point { x: 600., y: 220. });
    for x in [401., 440.] {
        arena.edge_routes.insert(
            1,
            points(&[[600., 180.], [x, 180.], [x, 230.], [600., 230.]]),
        );
        assert_eq!(
            arena.shortcut_geometry_safe(view, 0, &tightened(), &[], &mut guard()),
            Ok(x == 440.)
        );
    }
}

#[test]
fn source_shortcut_shared_trunk_does_not_allow_a_new_narrow_corridor() {
    let (mut arena, view) = witness("route-label").input.arena().unwrap();
    arena.edge_routes.insert(
        1,
        points(&[
            [100., 250.],
            [200., 250.],
            [200., 350.],
            [500., 350.],
            [500., 50.],
        ]),
    );
    for y in [250., 251.] {
        let leg = Projection::new(Point { x: 100., y }, Point { x: 400., y });
        assert_eq!(
            arena.shortcut_parallel_clearance(view, 0, leg, &mut guard()),
            Ok(y == 250.)
        );
    }
}

#[test]
fn source_shortcut_leaves_labeled_and_curved_edges_and_external_owners_unchanged() {
    matches(&[
        "labeled",
        "source-label",
        "target-label",
        "curved-other",
        "external-edge",
    ]);
}

#[test]
fn source_shortcut_late_cancellation_exhaustion_and_unwind_restore_original_backings() {
    for case in witnesses().into_iter().filter(|case| {
        case.name.starts_with("panic-after-mutation")
            || case.name.starts_with("cancel-two-")
            || case.name.starts_with("budget-two-")
    }) {
        assert!(
            case.expected["backingPreserved"]
                .as_array()
                .unwrap()
                .iter()
                .all(|value| value == &Value::Bool(true))
        );
        compare(case);
    }
}

#[test]
fn source_shortcut_checks_cancellation_before_oversized_snapshot_allocation() {
    matches(&["invalid-one-point-path"]);
    let mut arena = arena(MAX_INPUT + 1, &[]);
    let view = arena.root();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            arena.shortcut_source_edge_routes(view, Cancellation::None),
            Ok(())
        );
    });
    assert_eq!(allocations.count_total, 0);
    let polls = Cell::new(0_u8);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == 2).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        arena.shortcut_source_edge_routes(view, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), 2);
}

#[test]
fn source_shortcut_admits_the_256_point_envelope_and_respects_its_budget() {
    let pairs = (0..8)
        .map(|index| [2 * index, 2 * index + 1])
        .collect::<Vec<_>>();
    let mut arena = arena(16, &pairs);
    let view = arena.root();
    for (edge, &[first, last]) in pairs.iter().enumerate() {
        let y = f64::from(u32::try_from(edge).unwrap()) * 2000.0;
        arena.node_state[first].top_left = Some(Point { x: 0.0, y });
        arena.node_state[last].top_left = Some(Point {
            x: 1700.0,
            y: y + 1500.0,
        });
        for node in [first, last] {
            arena.ordered_graph.nodes[node].width = 100.0;
            arena.ordered_graph.nodes[node].height = 100.0;
        }
        let mut route = Vec::with_capacity(34);
        let mut position = Point {
            x: 100.0,
            y: y + 50.0,
        };
        route.push(position);
        for step in 0..31 {
            if step % 2 == 0 {
                position.x += 100.0;
            } else {
                position.y += 100.0;
            }
            route.push(position);
        }
        arena.edge_routes.insert(edge, route);
    }
    assert_eq!(arena.shortcut_admitted(view, Cancellation::None), Ok(true));
    let before = arena.edge_routes.clone();
    let backing = (0..8)
        .map(|edge| arena.edge_routes[&edge].as_ptr())
        .collect::<Vec<_>>();
    let mut guard = SourceRouteGuard::new(Cancellation::None, 10_000).unwrap();
    arena
        .validate_source_route_geometry(view, &[], &mut guard)
        .unwrap();
    assert_eq!(
        arena.source_route_transaction(view, &[], &mut guard, |arena, work| {
            arena.shortcut_live_routes(view, work)
        }),
        Err(Error::WorkLimit)
    );
    assert_eq!(guard.used(), 10_000);
    assert_eq!(arena.edge_routes, before);
    for (edge, pointer) in backing.into_iter().enumerate() {
        assert_eq!(arena.edge_routes[&edge].as_ptr(), pointer);
        assert_eq!(arena.edge_routes[&edge].capacity(), 34);
    }
    arena
        .edge_routes
        .get_mut(&7)
        .unwrap()
        .push(Point { x: -1.0, y: 0.0 });
    assert_eq!(arena.shortcut_admitted(view, Cancellation::None), Ok(false));
}
