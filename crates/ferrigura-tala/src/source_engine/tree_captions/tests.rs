// SPDX-License-Identifier: MPL-2.0
// Witnesses: D2 b463ea5, TestTreeFaceSeparatesWideCaptionsWithoutMovingChildren
// and TestPackedTileClearsTreeEndpointCaptions. The checkpoint observer captures
// their actual selected layouts before the optional branch runs.

use std::cell::Cell;

use serde_json::Value;

use super::{proof, refine_competing_captions};
use crate::Error;
use crate::limits::{CancelReason, Cancellation};

fn fixture(index: usize) -> Value {
    let mut cases: Vec<Value> = serde_json::from_str(include_str!("pinned-layouts.json")).unwrap();
    cases.swap_remove(index)
}

fn observe(record: &Value) -> Value {
    let replay = serde_json::from_value(record["replay"].clone()).unwrap();
    let observation =
        proof::observe(proof::SourceTreeCaptionScenario::Replay(Box::new(replay))).unwrap();
    serde_json::to_value(observation).unwrap()
}

#[test]
fn source_tree_face_separates_wide_captions_without_moving_children() {
    let record = fixture(2);
    let actual = observe(&record);
    assert_eq!(actual, record["expected"]);
    assert_eq!(actual["entry"]["nodes"], actual["face"]["nodes"]);
    assert_eq!(actual["face"], actual["tile"]);

    let before = actual["entry"]["edges"].as_array().unwrap();
    let after = actual["face"]["edges"].as_array().unwrap();
    let changed: Vec<_> = before.iter().zip(after).filter(|(a, b)| a != b).collect();
    let [(old, new)] = changed.as_slice() else {
        panic!("one tree route should change")
    };
    assert_eq!(old[0], new[0]);
    assert_eq!(
        old[1].as_array().unwrap().last(),
        new[1].as_array().unwrap().last()
    );

    for whitespace in [true, false] {
        let mut control = fixture(2);
        if whitespace {
            let edges = control["replay"]["authored"]["edges"]
                .as_array_mut()
                .unwrap();
            let endpoint = edges
                .iter_mut()
                .flat_map(|edge| edge["ends"].as_array_mut().unwrap().iter_mut())
                .find(|attr| !attr.is_null())
                .unwrap();
            endpoint["description"] = Value::from("A                     B");
        } else {
            control["replay"]["authored"]["nodes"][0]["attrs"]["paint"] = Value::Bool(true);
        }
        let denied = observe(&control);
        assert!(denied["competing"].as_bool().unwrap());
        assert!(!denied["supports"].as_bool().unwrap());
        assert_eq!(denied["entry"], denied["tile"]);
    }
}

#[test]
fn source_packed_tile_clears_endpoint_captions_without_altering_routes() {
    for index in 0..2 {
        let record = fixture(index);
        let actual = observe(&record);
        assert_eq!(actual, record["expected"]);
        assert_eq!(actual["entry"], actual["face"]);
        assert_eq!(actual["face"]["edges"], actual["tile"]["edges"]);
        let before = actual["face"]["nodes"].as_array().unwrap();
        let after = actual["tile"]["nodes"].as_array().unwrap();
        let changed: Vec<_> = before.iter().zip(after).filter(|(a, b)| a != b).collect();
        let [(old, new)] = changed.as_slice() else {
            panic!("one detached tile should move")
        };
        assert_eq!(old[0], new[0]);

        let mut control = fixture(index);
        control["replay"]["authored"]["nodes"][0]["near"] = Value::Bool(true);
        let denied = observe(&control);
        assert!(denied["supports"].as_bool().unwrap());
        assert_eq!(denied["face"], denied["tile"]);
    }
}

#[test]
fn source_crowded_tree_face_restores_route_backings_on_final_inspection_cancellation() {
    let prepare = || {
        let scenario: proof::Replay = serde_json::from_value(fixture(2)["replay"].clone()).unwrap();
        scenario.prepare().unwrap()
    };
    let run = |stop| {
        let (mut arena, source, _) = prepare();
        let original = arena.edge_routes.clone();
        let backings: Vec<_> = arena
            .edge_routes
            .iter()
            .map(|(edge, path)| (*edge, path.as_ptr()))
            .collect();
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            (polls.get() >= stop).then_some(CancelReason::Cancelled)
        };
        let result = refine_competing_captions(&mut arena, &source, Cancellation::Poll(&poll));
        if stop == usize::MAX {
            assert!(result.is_ok());
            assert_ne!(arena.edge_routes, original);
        } else {
            assert_eq!(result, Err(Error::Cancelled));
            assert_eq!(arena.edge_routes, original);
            for (edge, pointer) in backings {
                assert_eq!(arena.edge_routes[&edge].as_ptr(), pointer);
            }
        }
        polls.get()
    };
    let polls = run(usize::MAX);
    run(polls);
}
