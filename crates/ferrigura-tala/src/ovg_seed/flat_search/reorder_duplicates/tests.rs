// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, internal/routing/reorder_duplicates_test.go.

use super::super::Appearance;
use super::*;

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
