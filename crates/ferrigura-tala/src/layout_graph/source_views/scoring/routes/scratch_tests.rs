// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placementcost/pool_bounds_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::scoring::{
    prepare::EdgeScratch,
    scratch::{Scratch, ScratchLease},
};

#[test]
fn source_scoring_pool_counts_all_obstacle_rows_and_keys() {
    let pool = EdgeScratch::pool();
    drop(pool.with(Cell::take));
    let mut small = ScratchLease::<EdgeScratch>::new();
    small.obstructions.edges.reserve_exact(8);
    small.obstructions.edges.resize_with(2, SweepEntry::default);
    let first = &mut small.obstructions.edges[0];
    first.built = true;
    first.obstacles.reserve_exact(100);
    first.obstacles.push(SweepObstacle::Moving(19));
    let backing = first.obstacles.as_ptr();
    drop(small);
    let retained = ScratchLease::<EdgeScratch>::new();
    assert_eq!(retained.obstructions.edges[0].obstacles.as_ptr(), backing);
    assert!(retained.obstructions.edges[0].obstacles.is_empty());
    assert!(!retained.obstructions.edges[0].built);
    drop(retained);
    println!("TALA_SOURCE_SCORING_POOL small edge scratch: retained");

    for (name, active) in [
        ("sweep obstacles of all edges", 3),
        ("sweep obstacles beyond the length", 1),
    ] {
        drop(pool.with(Cell::take));
        let mut large = ScratchLease::<EdgeScratch>::new();
        large.obstructions.edges.resize_with(3, SweepEntry::default);
        for (index, entry) in large.obstructions.edges.iter_mut().enumerate() {
            entry.obstacles.reserve_exact(MAX_RETAINED_ENTRIES / 2);
            entry.built = index < active;
        }
        drop(large);
        assert!(pool.with(Cell::take).is_none(), "{name}");
        for _ in 0..4 {
            let next = ScratchLease::<EdgeScratch>::new();
            assert!(next.obstructions.edges.is_empty());
        }
        println!("TALA_SOURCE_SCORING_POOL {name}: dropped");
    }

    drop(pool.with(Cell::take));
    let mut large = ScratchLease::<EdgeScratch>::new();
    large
        .obstructions
        .keys
        .reserve_exact(MAX_RETAINED_ENTRIES + 1);
    drop(large);
    assert!(pool.with(Cell::take).is_none());
    for _ in 0..4 {
        let next = ScratchLease::<EdgeScratch>::new();
        assert!(next.obstructions.keys.capacity() <= MAX_RETAINED_ENTRIES);
    }
    println!("TALA_SOURCE_SCORING_POOL obstruction keys: dropped");
}

#[test]
fn source_scoring_pool_reuses_initialized_rows_from_live_sweeps() {
    use crate::layout_graph::source_views::{
        scoring::{PositionedScoreSweep, SourceEdgeLengthOptions},
        tests::arena,
    };
    use crate::limits::Cancellation;

    let pool = EdgeScratch::pool();
    drop(pool.with(Cell::take));
    let mut graph = arena(5, &[[0, 2], [0, 3]]);
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut sweep = PositionedScoreSweep::new(0, SourceEdgeLengthOptions::POSITIONED);
    let previous = sweep.score(&mut graph, cancellation, None).unwrap();
    drop(sweep);
    let retained = ScratchLease::<EdgeScratch>::new();
    assert_eq!(retained.obstructions.edges.len(), 2);
    let backings: Vec<_> = retained
        .obstructions
        .edges
        .iter()
        .map(|edge| {
            assert!(edge.obstacles.is_empty());
            assert!(edge.obstacles.capacity() > 0);
            assert!(!edge.built);
            edge.obstacles.as_ptr()
        })
        .collect();
    drop(retained);

    let mut sweep = PositionedScoreSweep::new(0, SourceEdgeLengthOptions::POSITIONED);
    assert_eq!(
        sweep
            .score(&mut graph, cancellation, None)
            .unwrap()
            .to_bits(),
        previous.to_bits()
    );
    drop(sweep);
    let retained = ScratchLease::<EdgeScratch>::new();
    assert!(
        retained
            .obstructions
            .edges
            .iter()
            .map(|edge| edge.obstacles.as_ptr())
            .eq(backings)
    );
}
