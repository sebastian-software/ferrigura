// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, internal/routing/reorder_duplicates_test.go.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};
use std::sync::Arc;

use crate::limits::CancelReason;

use super::*;
use crate::layout_graph::Appearance;

fn edge(owners: [usize; 2]) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: Default::default(),
        appearance: Appearance::default(),
        invisible: false,
    }
}

fn path(x: f64) -> Vec<Point> {
    vec![Point { x, y: 40.0 }, Point { x, y: 200.0 }]
}

#[test]
fn reorders_a_middle_caption_in_both_original_endpoint_directions() {
    for reverse in [false, true] {
        let mut edges = [edge([0, 1]), edge([0, 1]), edge([0, 1])];
        let mut paths = [path(10.0), path(30.0), path(20.0)];
        let mut expected = [path(10.0), path(20.0), path(30.0)];
        if reverse {
            edges[1].owners.reverse();
            paths[1].reverse();
            expected[1].reverse();
        }
        let mut work = usize::MAX;
        reorder_duplicate_routes(&edges, &mut paths, &[false, false, true], &mut work).unwrap();
        assert_eq!(paths, expected);
        assert_eq!(usize::MAX - work, if reverse { 46 } else { 44 });
    }
}

#[test]
fn overlapping_duplicate_route_ends_require_matching_oriented_arrowheads() {
    let mut edges = [edge([0, 1]), edge([0, 1]), edge([0, 1]), edge([0, 2])];
    edges[1].arrowheads[1] = "triangle".into();
    let mut paths = [path(10.0), path(30.0), path(20.0), path(45.0)];
    paths[3][0] = paths[2][0];
    let before = paths.clone();
    let mut work = usize::MAX;
    reorder_duplicate_routes(&edges, &mut paths, &[false, false, true, false], &mut work).unwrap();
    assert_eq!(paths, before);
}

#[test]
fn exhaustion_after_a_swap_keeps_the_entire_route_inventory() {
    let edges = [edge([0, 1]), edge([0, 1]), edge([0, 1]), edge([1, 0])];
    let original = [path(10.0), path(30.0), path(20.0), path(70.0)];
    let mut paths = original.clone();
    let mut full = usize::MAX;
    reorder_duplicate_routes(&edges, &mut paths, &[false, false, true, false], &mut full).unwrap();
    assert_ne!(paths, original);
    let mut work = usize::MAX - full - 1;
    let mut paths = original.clone();
    assert_eq!(
        reorder_duplicate_routes(&edges, &mut paths, &[false, false, true, false], &mut work),
        Err(Error::WorkLimit)
    );
    assert_eq!(paths, original);
}

#[test]
fn duplicate_lane_sort_reproduces_the_pinned_go_tie_permutations() {
    use crate::go_rand::GoRand;

    const STEP: u64 = 1_099_511_628_211;
    let mut fingerprint = 14_695_981_039_346_656_037_u64;
    let mut rng = GoRand::new(37);
    for size in 0..=32 {
        for trial in 0..150 {
            let coords: Vec<_> = (0..size)
                .map(|position| match trial % 10 {
                    0 => position / 3,
                    1 => (size - position) / 3,
                    2 => position % 3,
                    3 => 0,
                    _ => rng.int31n(9),
                })
                .collect();
            let mut order: Vec<_> = (0..size).collect();
            go_sort::sort(&mut order, |a, b| coords[a] < coords[b]);
            assert!(
                order
                    .windows(2)
                    .all(|pair| coords[pair[0]] <= coords[pair[1]])
            );
            for index in order {
                fingerprint = (fingerprint ^ index as u64).wrapping_mul(STEP);
            }
        }
    }
    // Go 1.27.4 sort.Slice, 4,950 sorted arrays of route indices.
    assert_eq!(fingerprint, 0xd6f3_5949_fb81_32ff);
}

fn during_scan_fixture() -> ([OrdinaryEdge; 3], [Vec<Point>; 3], [bool; 3]) {
    (
        [edge([0, 1]), edge([0, 1]), edge([0, 1])],
        [path(10.0), path(20.0), path(30.0)],
        [false, true, false],
    )
}

fn assert_unchanged(
    paths: &[Vec<Point>; 3],
    points: &[Vec<Point>; 3],
    allocations: [*const Point; 3],
) {
    assert_eq!(paths, points);
    assert_eq!(paths.each_ref().map(|route| route.as_ptr()), allocations);
}

fn cancel_duplicate_fixture_at(poll_number: usize) -> usize {
    let (edges, mut paths, labeled) = during_scan_fixture();
    let before = paths.clone();
    let allocations = paths.each_ref().map(|route| route.as_ptr());
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() == poll_number).then_some(CancelReason::Cancelled)
    };
    let mut work = 100;
    assert_eq!(
        reorder_duplicate_routes_with_cancellation(
            &edges,
            &mut paths,
            &labeled,
            None,
            &mut work,
            Cancellation::Poll(&cancel),
        ),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), poll_number);
    assert_unchanged(&paths, &before, allocations);
    100 - work
}

#[test]
fn duplicate_reordering_observes_cancellation_before_work() {
    assert_eq!(cancel_duplicate_fixture_at(1), 0);
}

#[test]
fn duplicate_reordering_cancellation_during_scan_keeps_routes() {
    // Go permits four context polls and sees cancellation on the fifth.
    assert_eq!(cancel_duplicate_fixture_at(5), 4);
}

#[test]
fn duplicate_reordering_cancellation_after_swap_is_atomic() {
    // The pinned Go fixture first observes the new lane at poll 39.
    assert_eq!(cancel_duplicate_fixture_at(39), 44);
}

#[test]
fn duplicate_reordering_panic_after_swap_restores_both_directions() {
    for reverse in [false, true] {
        let mut edges = [edge([0, 1]), edge([0, 1]), edge([0, 1])];
        let mut paths = [path(10.0), path(30.0), path(20.0)];
        if reverse {
            edges[1].owners.reverse();
            paths[1].reverse();
        }
        let before = paths.clone();
        let allocations = paths.each_ref().map(|route| route.as_ptr());
        let marker = Arc::new("duplicate route mutation probe");
        let polls = Cell::new(0);
        let panic_after_swap = || {
            polls.set(polls.get() + 1);
            if polls.get() == 40 {
                panic_any(Arc::clone(&marker));
            }
            None
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            reorder_duplicate_routes_with_cancellation(
                &edges,
                &mut paths,
                &[false, false, true],
                None,
                &mut 100,
                Cancellation::Poll(&panic_after_swap),
            )
        }));
        let Err(payload) = outcome else {
            panic!("the callback panic did not propagate")
        };
        assert!(Arc::ptr_eq(
            payload.downcast_ref::<Arc<&str>>().unwrap(),
            &marker
        ));
        assert_unchanged(&paths, &before, allocations);
    }
}
