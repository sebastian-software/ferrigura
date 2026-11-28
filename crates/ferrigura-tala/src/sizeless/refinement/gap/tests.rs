// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gap_normalization_atomicity_test.go.

use std::{cell::Cell, sync::Arc};

use super::super::tests::graph_with_bodies;
use super::*;
use crate::limits::{CancelReason, Cancellation};
use crate::sizeless::{MAX_OPTIMIZATION_WORK, PlacementOrder};

const LONG_GAP: [(f64, f64, f64, f64); 2] = [(0.0, 0.0, 10.0, 10.0), (1000.0, 0.0, 10.0, 10.0)];
const CACHE_SENTINEL: u64 = 0x6e6f726d67617073;

fn gap_work(cancellation: Cancellation<'_>) -> Work<'_> {
    Work::start(
        cancellation,
        "GapNormalizationTransactions",
        MAX_OPTIMIZATION_WORK,
    )
    .unwrap()
}

fn positioned_gap<'a>(
    graph: &crate::Graph,
    bodies: &[NodeGeometry],
    order: &'a [usize],
) -> Refinement<'a> {
    let mut pass = Refinement::for_positioned_graph(
        graph,
        bodies,
        PlacementOrder {
            obstacles: order,
            entities: order,
        },
        cell_size(bodies),
    )
    .unwrap();
    pass.edge_length_cache.store(CACHE_SENTINEL, 17.0, 0);
    pass.crossing_cost = 3.0;
    pass.crossing_cost_used.set(true);
    pass.non_center_port_cost.set(7.0);
    let mut turn = pass.scorer.pass_state();
    turn.turn_cost = 5.0;
    turn.turn_cost_used = true;
    pass.scorer.restore_pass_state(turn);
    pass
}

fn assert_stage_restored(
    pass: &Refinement<'_>,
    position: *const NodeGeometry,
    bodies: &[NodeGeometry],
) {
    assert_eq!(pass.nodes.as_ptr(), position);
    assert_eq!(pass.nodes, bodies);
    assert_eq!(pass.scorer.scoring_cell_size(), 10.0);
    assert!(pass.crossing_cost_used.get());
    assert_eq!(pass.crossing_cost, 3.0);
    assert_eq!(pass.scorer.cached_turn_cost(), 5.0);
    assert_eq!(pass.non_center_port_cost.get(), 7.0);
    assert_eq!(pass.edge_length_cache.entries(), 1);
    assert_eq!(
        pass.edge_length_cache.get(CACHE_SENTINEL).unwrap().value,
        17.0
    );
}

#[test]
fn gap_normalization_commits_its_accepted_move_without_replacing_bodies() {
    let (graph, bodies, order) = graph_with_bodies(&LONG_GAP, &[(0, 1)]);
    let mut pass = positioned_gap(&graph, &bodies, &order);
    let address = pass.nodes.as_ptr();

    let mut work = Work::new(MAX_OPTIMIZATION_WORK);
    assert_eq!(pass.normalize_gaps(&mut work), Ok(true));
    assert_eq!(pass.nodes.as_ptr(), address);
    assert_eq!(pass.nodes[1].x, 0.0 + 10.0 + IDEAL_GAP_SIZE);
    assert_eq!(cell_size(&pass.nodes), 10.0);
    assert_eq!(pass.scorer.cached_turn_cost(), 0.0);
    assert_eq!(pass.edge_length_cache.entries(), 3);
}

#[test]
fn gap_normalization_cancellation_after_commit_restores_the_stage() {
    let (graph, bodies, order) = graph_with_bodies(&LONG_GAP, &[(0, 1)]);
    let mut pass = positioned_gap(&graph, &bodies, &order);
    let address = pass.nodes.as_ptr();
    let observed = Cell::new(false);
    let cancellation = || observed.get().then_some(CancelReason::Cancelled);
    let mut work = gap_work(Cancellation::Poll(&cancellation));
    assert_eq!(
        pass.normalize_gaps_with_checkpoint(&mut work, |stage, pass| {
            if stage == GapCheckpoint::CloneGeometry && pass.nodes[1].x != bodies[1].x {
                assert!(pass.edge_length_cache.entries() > 1);
                observed.set(true);
            }
        }),
        Err(Error::Cancelled)
    );
    assert!(observed.get());
    assert_stage_restored(&pass, address, &bodies);
}

#[test]
fn gap_normalization_cancellation_after_no_score_commit_restores_the_stage() {
    let reversed = [LONG_GAP[1], LONG_GAP[0]];
    let (graph, bodies, order) = graph_with_bodies(&reversed, &[(1, 0)]);
    let mut pass = positioned_gap(&graph, &bodies, &order);
    let address = pass.nodes.as_ptr();
    let mut checks = 0;
    let mut no_score_commit = false;
    let observed = Cell::new(false);
    let cancellation = || observed.get().then_some(CancelReason::Cancelled);
    let mut work = gap_work(Cancellation::Poll(&cancellation));
    assert_eq!(
        pass.normalize_gaps_with_checkpoint(&mut work, |stage, pass| {
            if stage == GapCheckpoint::CloneGeometry {
                checks += 1;
                if checks == 2 {
                    assert_eq!(pass.nodes, bodies);
                    assert_eq!(pass.edge_length_cache.entries(), 1);
                    no_score_commit = true;
                }
                if pass.nodes[0].x != bodies[0].x {
                    assert!(pass.edge_length_cache.entries() > 1);
                    observed.set(true);
                }
            }
        }),
        Err(Error::Cancelled)
    );
    assert!(no_score_commit && observed.get());
    assert_stage_restored(&pass, address, &bodies);
}

#[test]
fn gap_normalization_panic_after_commit_restores_the_stage() {
    let (graph, bodies, order) = graph_with_bodies(&LONG_GAP, &[(0, 1)]);
    let mut pass = positioned_gap(&graph, &bodies, &order);
    let address = pass.nodes.as_ptr();
    let sentinel = Arc::new("NormalizeGaps panic");
    let observed = Cell::new(false);
    let cancellation = || {
        if observed.get() {
            std::panic::panic_any(Arc::clone(&sentinel));
        }
        None
    };
    let mut work = gap_work(Cancellation::Poll(&cancellation));
    let recovered = catch_unwind(AssertUnwindSafe(|| {
        pass.normalize_gaps_with_checkpoint(&mut work, |stage, pass| {
            if stage == GapCheckpoint::CloneGeometry && pass.nodes[1].x != bodies[1].x {
                assert!(pass.edge_length_cache.entries() > 1);
                observed.set(true);
            }
        })
    }))
    .unwrap_err()
    .downcast::<Arc<&str>>()
    .unwrap();
    assert!(Arc::ptr_eq(&sentinel, &recovered));
    assert!(observed.get());
    assert_stage_restored(&pass, address, &bodies);
}

#[test]
fn gap_normalization_final_poll_restores_no_score_state() {
    let (graph, bodies, order) = graph_with_bodies(&[], &[]);
    let mut pass = positioned_gap(&graph, &bodies, &order);
    let address = pass.nodes.as_ptr();
    let observed = Cell::new(false);
    let cancellation = || observed.get().then_some(CancelReason::Cancelled);
    let mut work = gap_work(Cancellation::Poll(&cancellation));
    assert_eq!(
        pass.normalize_gaps_with_checkpoint(&mut work, |stage, pass| {
            if stage == GapCheckpoint::Finish && pass.scorer.cached_turn_cost() != 5.0 {
                assert_eq!(pass.scorer.cached_turn_cost(), 0.0);
                assert_eq!(pass.edge_length_cache.entries(), 1);
                observed.set(true);
            }
        }),
        Err(Error::Cancelled)
    );
    assert!(observed.get());
    assert_stage_restored(&pass, address, &bodies);
}

#[test]
fn gap_score_snapshot_charges_existing_cache_entries_once_and_only_when_scoring() {
    let used = |fixture: &[(f64, f64, f64, f64)], edges: &[(usize, usize)], extra| {
        let (graph, bodies, order) = graph_with_bodies(fixture, edges);
        let mut pass = positioned_gap(&graph, &bodies, &order);
        for entry in 1..=extra {
            pass.edge_length_cache
                .store(CACHE_SENTINEL + entry, 80.0, 0);
        }
        let mut work = Work::new(MAX_OPTIMIZATION_WORK);
        assert_eq!(pass.normalize_gaps(&mut work), Ok(!fixture.is_empty()));
        work.0.used()
    };
    assert_eq!(used(&[], &[], 0), used(&[], &[], 8));
    assert_eq!(
        used(&LONG_GAP, &[(0, 1)], 0) + 8,
        used(&LONG_GAP, &[(0, 1)], 8)
    );
}
