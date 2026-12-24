// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{overlap_scratch,spacing_fast_path}_test.go.

use std::cell::Cell;

use super::super::tests::arena;
use super::*;
use crate::fast_hash::FastHashSet;
use crate::{
    go_rand::fixture_legacy::LegacyRand,
    limits::{CancelReason, Cancellation},
};

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "overlap", limit).unwrap()
}

#[test]
fn repeated_overlap_exceptions_begin_empty_after_success_and_failed_charge() {
    let mut arena = arena(33, &[]);
    let root = arena.root();
    let origin = Point { x: 0.0, y: 0.0 };
    for record in &mut arena.node_state {
        record.top_left = Some(origin);
    }
    let exceptions: Vec<_> = (1..33).collect();
    let unrelated: Vec<_> = (98..107).collect();
    for _ in 0..20 {
        let mut guard = work(100);
        assert!(
            !arena
                .would_overlap_with_work_guard(root, 0, origin, &exceptions, &mut guard)
                .unwrap()
        );
        assert_eq!(guard.used(), 65);

        let mut guard = work(12);
        assert!(matches!(
            arena.would_overlap_with_work_guard(root, 0, origin, &exceptions, &mut guard),
            Err(Error::WorkLimit)
        ));
        assert_eq!(guard.used(), 13);

        let mut guard = work(100);
        assert!(
            arena
                .would_overlap_with_work_guard(root, 0, origin, &unrelated, &mut guard)
                .unwrap()
        );
        assert_eq!(guard.used(), 11);
    }
}

#[test]
fn isotropic_spacing_matches_the_directional_path_on_raw_boxes() {
    let mut rng = LegacyRand::new(518);
    let special = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0,
        -0.0,
        10.0,
        -10.0,
    ];
    let mut arena = arena(2, &[[0, 1]]);
    for _ in 0..10_000 {
        arena.node_state[1].top_left = Some(Point {
            x: rng.float64() * 100.0 - 50.0,
            y: rng.float64() * 100.0 - 50.0,
        });
        let mut random_coordinate = || special[usize::try_from(rng.intn(7)).unwrap()];
        for node in &mut arena.ordered_graph.nodes {
            node.width = random_coordinate();
            node.height = random_coordinate();
        }
        let point = Point {
            x: random_coordinate(),
            y: random_coordinate(),
        };
        let edges = &mut arena.ordered_graph.nodes[0].incident_edges;
        edges.clear();
        if rng.intn(2) == 0 {
            edges.push(0);
            let gap = f64::from(u32::try_from(rng.intn(200)).unwrap());
            arena.ordered_graph.edges[0].min_width = gap;
            arena.ordered_graph.edges[0].min_height = gap;
        }
        arena.node_state[0].loop_offsets = None;
        let mut fast_units = 0;
        let fast = arena
            .node_gap_counted(0, 1, point, &mut fast_units)
            .unwrap();
        arena.node_state[0].loop_offsets = Some([0.0; 4]);
        let mut directional_units = 0;
        let reference = arena
            .node_gap_counted(0, 1, point, &mut directional_units)
            .unwrap();
        assert_eq!((fast, fast_units), (reference, directional_units));
    }
}

#[test]
fn oriented_spacing_and_view_exemptions_match_the_positioned_go_scan() {
    let mut arena = arena(6, &[[0, 2], [0, 2], [4, 0], [0, 0]]);
    let root = arena.root();
    arena.view_mut(root).edges = vec![0, 3];
    arena.view_mut(root).nodes = vec![0, 1, 2, 3, 4, 5];
    arena.ordered_graph.nodes[0].parent = Some(1);
    arena.node_state[1].is_container = true;
    arena.ordered_graph.nodes[1].width = 240.0;
    arena.ordered_graph.nodes[1].height = 240.0;
    arena.ordered_graph.nodes[2].width = 40.0;
    arena.ordered_graph.nodes[2].height = 30.0;
    arena.node_state[2].source_shape = Some(D2ShapeKind::Table);
    for (node, xy) in [
        Some([0.0, 0.0]),
        Some([-10.0, -10.0]),
        Some([180.0, 0.0]),
        None,
        Some([0.0, 780.0]),
        Some([-500.0, 0.0]),
    ]
    .into_iter()
    .enumerate()
    {
        arena.node_state[node].top_left = xy.map(|[x, y]| Point { x, y });
    }
    arena.node_state[0].margin = [73.0, 31.0, 81.0, 43.0];
    arena.node_state[2].margin = [69.0, 66.0, 39.0, 62.0];
    arena.node_state[0].loop_offsets = Some([29.0, 53.0, 17.0, 11.0]);
    arena.node_state[2].loop_offsets = Some([28.0, 17.0, 0.0, 6.0]);
    for (edge, [width, height]) in arena.ordered_graph.edges.iter_mut().zip([
        [135.0, 30.0],
        [96.0, 100.0],
        [30.0, 800.0],
        [0.0, 0.0],
    ]) {
        edge.min_width = width;
        edge.min_height = height;
    }

    for (point, exceptions, pairwise_exceptions, size, gap, overlap, units) in [
        ([0.0, 0.0], &[][..], false, [10.0, 10.0], 150, true, 6),
        ([0.0, 0.0], &[1][..], false, [10.0, 10.0], 150, false, 15),
        ([21.0, 0.0], &[1][..], false, [10.0, 10.0], 150, true, 8),
        ([21.0, 0.0], &[1][..], true, [10.0, 10.0], 150, false, 7),
        ([20.0, 0.0], &[1][..], false, [10.0, 10.0], 150, false, 11),
        ([0.0, 0.0], &[1][..], false, [31.0, 10.0], 150, true, 8),
        ([165.0, -109.0], &[1][..], false, [10.0, 10.0], 109, true, 8),
        ([220.0, 30.0], &[1][..], false, [10.0, 10.0], 100, true, 8),
    ] {
        let [x, y] = point;
        let [width, height] = size;
        let pair = FastHashSet::from_iter([2]);
        let mut clearance_units = 0;
        assert_eq!(
            arena
                .node_gap_counted(0, 2, Point { x, y }, &mut clearance_units)
                .unwrap(),
            gap,
            "{point:?}"
        );
        assert_eq!(clearance_units, 4);
        let mut guard = work(1_000);
        let result = arena
            .overlaps_with_dimensions(
                root,
                0,
                Box {
                    x,
                    y,
                    width,
                    height,
                },
                exceptions,
                |other| pairwise_exceptions && pair.contains(&other),
                &mut guard,
            )
            .unwrap();
        assert_eq!(
            (result, guard.used()),
            (overlap, units),
            "{point:?} {exceptions:?} {size:?}"
        );
    }
    assert!(arena.nodes_overlap(0, 4).unwrap());
    let mut guard = work(100);
    assert!(
        !arena
            .would_overlap_with_work_guard(
                root,
                0,
                Point {
                    x: 200.0,
                    y: -800.0
                },
                &[1],
                &mut guard
            )
            .unwrap()
    );
}

#[test]
fn scan_charges_only_through_the_first_invalid_edge_and_finishes_only_on_a_miss() {
    let mut arena = arena(3, &[[0, 1]]);
    let root = arena.root();
    let point = Point { x: 0.0, y: 0.0 };
    arena.ordered_graph.nodes[0].incident_edges.extend([99, 0]);
    let mut guard = work(3);
    assert!(matches!(
        arena.would_overlap_with_work_guard(root, 0, point, &[], &mut guard),
        Err(Error::WorkLimit)
    ));
    assert_eq!(guard.used(), 4);
    let mut guard = work(4);
    assert!(matches!(
        arena.would_overlap_with_work_guard(root, 0, point, &[], &mut guard),
        Err(Error::InvalidGraph)
    ));
    assert_eq!(guard.used(), 4);

    arena.ordered_graph.nodes[0].incident_edges.truncate(1);
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        (polls.get() >= 2).then_some(CancelReason::Cancelled)
    };
    let mut guard = WorkGuard::new(Cancellation::Poll(&check), "overlap", 20).unwrap();
    assert!(
        arena
            .would_overlap_with_work_guard(root, 0, point, &[], &mut guard)
            .unwrap()
    );
    assert_eq!((polls.get(), guard.used()), (1, 3));
    assert!(matches!(
        arena.would_overlap_with_work_guard(root, 0, point, &[1, 2], &mut guard),
        Err(Error::Cancelled)
    ));
    assert_eq!((polls.get(), guard.used()), (2, 8));
}

#[test]
fn source_overlap_exception_scratch_releases_graph_slots() {
    for count in [10, MAX_RETAINED_ENTRIES + 1] {
        drop(OVERLAP_EXCEPTIONS.with(Cell::take));
        let mut scratch = ScratchLease::<OverlapExceptions>::new();
        scratch.nodes.extend(0..count);
        assert_eq!(scratch.nodes.len(), count);
        drop(scratch);
        let retained = OVERLAP_EXCEPTIONS.with(Cell::take);
        assert!(
            retained
                .as_ref()
                .is_none_or(|scratch| scratch.nodes.is_empty())
        );
        assert_eq!(retained.is_some(), count <= MAX_RETAINED_ENTRIES);
        println!(
            "TALA_SOURCE_LAYOUT_SCRATCH overlap release {count} {}",
            retained.is_some()
        );
        if count > MAX_RETAINED_ENTRIES {
            println!("TALA_SOURCE_LAYOUT_SCRATCH bounded overlap dropped");
        }
    }
}
