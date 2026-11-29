// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gap_normalization_atomicity_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::RoutingCosts;
use crate::limits::CancelReason;

const SENTINEL: u64 = 0x6e6f726d67617073;
const PRIOR_COSTS: RoutingCosts = RoutingCosts {
    crossing: 3.0,
    turn: 5.0,
    non_center_port: 7.0,
};

fn cached(mut arena: GraphArena, count: usize) -> GraphArena {
    let view = arena.root();
    let graph = arena.view_mut(view);
    *graph.routing_costs_mut() = PRIOR_COSTS;
    for index in 0..count {
        graph
            .edge_length_cache
            .insert(SENTINEL + index as u64, 17.0 + index as f64);
    }
    arena
}

fn scored(count: usize) -> GraphArena {
    cached(
        positioned(
            &[[0.0, 0.0, 10.0, 10.0], [1000.0, 0.0, 10.0, 10.0]],
            &[[0, 1]],
        ),
        count,
    )
}

fn snapshot(arena: &GraphArena) -> GapGeometryImage {
    let mut image = GapGeometryImage::default();
    image.capture(arena, arena.root()).unwrap();
    image
}

fn run(
    arena: &mut GraphArena,
    work: &mut WorkGuard<'_>,
    cancellation: Cancellation<'_>,
) -> Result<bool, Error> {
    finish(work)?;
    arena.normalize_source_gaps_with_guard(arena.root(), cancellation, work, true)
}

fn restores(arena: &GraphArena, before: &GapGeometryImage, memo_count: usize) {
    assert!(snapshot(arena) == *before);
    let graph = arena.view(arena.root());
    assert_eq!(graph.cell_size.to_bits(), 0.0_f64.to_bits());
    assert_eq!(graph.routing_costs(), PRIOR_COSTS);
    assert_eq!(graph.edge_length_cache.len(), memo_count);
    for index in 0..memo_count {
        assert_eq!(
            graph
                .edge_length_cache
                .get(&(SENTINEL + index as u64))
                .unwrap(),
            17.0 + index as f64
        );
    }
}

fn cancel_matches_source(mut arena: GraphArena, exact_poll: usize, exact_work: i64) {
    let image = snapshot(&arena);
    let polls = Cell::new(0);
    let context = || {
        polls.set(polls.get() + 1);
        (polls.get() >= exact_poll).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&context);
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK).unwrap();
    assert_eq!(
        run(&mut arena, &mut work, cancellation),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), exact_poll);
    assert_eq!(work.used(), exact_work);
    restores(&arena, &image, 1);
}

#[test]
fn source_gap_cancellation_after_the_first_accepted_move_restores_stage() {
    // The live Go observer sees the accepted coordinates at the next outer
    // CloneGeometryContext, after both the reduction and its enclosing commit.
    cancel_matches_source(scored(1), 169, 64);
}

#[test]
fn source_gap_cancellation_after_initial_unscored_commit_restores_stage() {
    let arena = cached(
        positioned(
            &[[1000.0, 0.0, 10.0, 10.0], [0.0, 0.0, 10.0, 10.0]],
            &[[1, 0]],
        ),
        1,
    );
    cancel_matches_source(arena, 191, 77);
}

#[test]
fn source_gap_panic_after_the_first_accepted_move_restores_stage_and_resumes() {
    static PANIC: u64 = 200;
    let panic_payload = &PANIC;
    let mut arena = scored(1);
    let image = snapshot(&arena);
    let polls = Cell::new(0);
    let context = || {
        polls.set(polls.get() + 1);
        if polls.get() == 169 {
            std::panic::panic_any(panic_payload);
        }
        None
    };
    let cancellation = Cancellation::Poll(&context);
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK).unwrap();
    let payload = catch_unwind(AssertUnwindSafe(|| {
        run(&mut arena, &mut work, cancellation)
    }))
    .unwrap_err();
    assert!(std::ptr::eq(*payload.downcast::<&u64>().unwrap(), &PANIC));
    assert_eq!(polls.get(), 169);
    assert_eq!(work.used(), 64);
    restores(&arena, &image, 1);
}

#[test]
fn source_gap_final_poll_restores_unscored_routing_state() {
    // In an empty graph the Go final poll follows the first routing-cost write.
    cancel_matches_source(cached(positioned(&[], &[]), 1), 14, 1);
}

#[test]
fn source_gap_success_commits_geometry_without_replacing_the_position() {
    let mut arena = scored(1);
    let view = arena.root();
    arena.node_state[1].position_identity = 31;
    let mut work = WorkGuard::new(Cancellation::None, STAGE, MAX_TRANSACTION_WORK).unwrap();
    assert_eq!(run(&mut arena, &mut work, Cancellation::None), Ok(true));
    assert_eq!(arena.node_state[1].position_identity, 31);
    assert_eq!(
        body(&arena, 1).unwrap().x,
        body(&arena, 0).unwrap().right() + 150.0
    );
    assert_eq!(arena.view(view).cell_size, 10.0);
}

#[test]
fn source_gap_placement_cost_snapshot_charges_once_and_restores_at_the_limit() {
    let units = |mut arena: GraphArena, changed: bool| {
        let mut work = WorkGuard::new(Cancellation::None, STAGE, MAX_TRANSACTION_WORK).unwrap();
        assert_eq!(run(&mut arena, &mut work, Cancellation::None), Ok(changed));
        work.used()
    };
    assert_eq!(
        units(cached(positioned(&[], &[]), 0), false),
        units(cached(positioned(&[], &[]), 8), false)
    );
    let base = units(scored(1), true);
    let extra = units(scored(9), true);
    assert_eq!(extra - base, 8);

    let mut arena = scored(9);
    let image = snapshot(&arena);
    let mut work = WorkGuard::new(Cancellation::None, STAGE, extra - 1).unwrap();
    assert_eq!(
        run(&mut arena, &mut work, Cancellation::None),
        Err(Error::WorkLimit)
    );
    assert_eq!(work.used(), extra);
    restores(&arena, &image, 9);
}

#[test]
fn source_gap_preflight_handles_empty_graphs_and_checks_cancellation_before_graph_access() {
    let mut graph = positioned(&[], &[]);
    let root = graph.root();
    let mut work = WorkGuard::new(Cancellation::None, STAGE, MAX_TRANSACTION_WORK).unwrap();
    assert_eq!(
        graph.normalize_source_gaps_in_request(root, Cancellation::None, &mut work),
        Ok(false)
    );
    println!("FERRIGURA_GAP_PREFLIGHT empty false");

    let cancelled = Cell::new(false);
    let check = || cancelled.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Poll(&check);
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_TRANSACTION_WORK).unwrap();
    cancelled.set(true);
    assert_eq!(
        graph.normalize_source_gaps_in_request(ViewId(usize::MAX), cancellation, &mut work),
        Err(Error::Cancelled)
    );
    assert_eq!(work.used(), 0);
    println!("FERRIGURA_GAP_PREFLIGHT cancelled true");
}
