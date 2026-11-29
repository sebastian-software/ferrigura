// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/atomicity_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::CancelReason;
use serde_json::json;

type WalkObserver = fn(usize, &[Option<Point>]);

thread_local! {
    static BEFORE_WALK: Cell<Option<WalkObserver>> = const { Cell::new(None) };
    static SECOND_WALK: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn observe_walk(root: usize, positions: &[Option<Point>]) {
    if let Some(observe) = BEFORE_WALK.get() {
        observe(root, positions);
    }
}

struct ObserveWalk;

impl ObserveWalk {
    fn new(observe: WalkObserver) -> Self {
        assert!(BEFORE_WALK.replace(Some(observe)).is_none());
        SECOND_WALK.set(false);
        Self
    }
}

impl Drop for ObserveWalk {
    fn drop(&mut self) {
        BEFORE_WALK.set(None);
        SECOND_WALK.set(false);
    }
}

fn fixture() -> GraphArena {
    let mut records = vec![
        (1, [0.0, 0.0], true),
        (2, [20.0, 0.0], false),
        (100, [0.0, 100.0], true),
    ];
    records.extend((0..130).map(|index| (101 + index, [20.0 * f64::from(index), 100.0], false)));
    let nodes = records
        .into_iter()
        .map(|(id, position, fixed)| {
            json!({
                "id": id, "topLeft": position, "width": 10, "height": 10,
                "active": true, "ownsGraph": true, "fixed": fixed, "table": false,
            "isContainer": false, "forceHierarchy": false, "nears": []
            })
        })
        .collect::<Vec<_>>();
    let edges = std::iter::once((1, 2))
        .chain((100..230).map(|from| (from, from + 1)))
        .enumerate()
        .map(|(index, (from, to))| {
            json!({
                "id": index + 300, "from": from, "to": to, "arrows": ["", ""]
            })
        })
        .collect::<Vec<_>>();
    let source: TreePreprocessInput = serde_json::from_value(json!({
        "nodes": nodes, "edges": edges, "containers": [], "sequences": [],
        "extractOnly": false, "rootHierarchy": false
    }))
    .unwrap();
    let mut arena = source_fixture(&source).unwrap();
    let view = arena.root();
    arena.view_mut(view).cell_size = 10.0;
    arena
}

#[test]
fn source_initialization_cancels_during_second_component_and_keeps_positions() {
    let mut arena = fixture();
    let view = arena.root();
    let scope = PreparedPlacementScope::from_view(&arena, view, None, None).unwrap();
    let positions = |arena: &GraphArena| {
        arena
            .node_state
            .iter()
            .map(|state| {
                let point = state.top_left.as_ref().unwrap();
                (*point, std::ptr::from_ref(point), state.position_identity)
            })
            .collect::<Vec<_>>()
    };
    let before = positions(&arena);
    let observe = ObserveWalk::new(|root, positions| {
        if root == 2 {
            assert!(positions[1].is_none());
            println!("FERRIGURA_INITIALIZATION_REACHABILITY pending 2");
            SECOND_WALK.set(true);
        }
    });
    let polls = Cell::new(0);
    let cancellation = || {
        SECOND_WALK.get().then(|| {
            polls.set(polls.get() + 1);
            CancelReason::Cancelled
        })
    };
    let outcome = scope.initialize_arena(&mut arena, view, 1, Cancellation::Poll(&cancellation));
    assert!(matches!(outcome, Err(Error::Cancelled)));
    assert!(SECOND_WALK.get());
    assert_eq!(polls.get(), 1);
    assert_eq!(positions(&arena), before);
    drop(observe);
    for (&slot, (point, _, _)) in arena.view(view).nodes.iter().zip(before) {
        println!(
            "FERRIGURA_INITIALIZATION_REACHABILITY restored {} {:016x} {:016x}",
            arena.ordered_graph.nodes[slot].id,
            point.x.to_bits(),
            point.y.to_bits(),
        );
    }
}
