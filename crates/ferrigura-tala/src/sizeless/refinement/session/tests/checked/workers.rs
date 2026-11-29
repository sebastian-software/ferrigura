// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length_fanout,edge_length_runtime}_test.go.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::{
    Cancellation, Compound, NodeScoreOptions, PlacementOrder, Refinement, TreePreprocess, Work,
    cell_size, graph_with_bodies, large_edge_length_graph,
};
use crate::Error;
use crate::context::CancelReason;
use crate::placement_cost::poll::ScoringPoll;
use crate::sizeless::refinement::GraphScoreOptions;
use crate::sizeless::refinement::session::workers::{WORKER_INVARIANT_FAILURE, helper_count};
use crate::sizeless::sized_cost::ScoringChecks;

#[test]
fn small_graph_scoring_matches_inline_at_the_source_processor_counts() {
    let (positions, edges) = runtime_graph_geometry();
    let (graph, bodies, order) = graph_with_bodies(&positions, &edges);
    let score = |workers| {
        let refinement = Refinement::new(&graph, &bodies, order_from(&order)).unwrap();
        refinement
            .score_with_worker_context(
                &mut Work::new(u64::MAX),
                NodeScoreOptions::sized(true),
                workers,
                || Cancellation::None,
            )
            .unwrap()
    };
    assert_eq!(helper_count(12, edges.len(), 4), 0);
    let sequential = score(1);
    let parallel_policy = score(4);
    assert_eq!(sequential.to_bits(), 0x40ad_efe8_bcde_4d22);
    assert_eq!(sequential.to_bits(), parallel_policy.to_bits());
}

#[test]
fn shared_graph_scoring_reports_cancellation_without_caching_partials() {
    with_large_refinement(|refinement| {
        let options = NodeScoreOptions::sized(true);
        let key = refinement.edge_length_cache.key(
            refinement.edge_length_options_header(options),
            &refinement.nodes,
        );
        for checks in [1_usize, 5, 50, 500, 2000] {
            let seen = AtomicUsize::new(0);
            let poll = || {
                (seen.fetch_add(1, Ordering::Relaxed) >= checks).then_some(CancelReason::Cancelled)
            };
            let result =
                refinement.score_with_worker_context(&mut Work::new(u64::MAX), options, 8, || {
                    Cancellation::Poll(&poll)
                });
            assert_eq!(result, Err(Error::Cancelled), "after {checks} checks");
            assert!(refinement.edge_length_cache.get(key).is_none());
        }
        let signal = || Some(CancelReason::Cancelled);
        let result =
            refinement.score_with_worker_context(&mut Work::new(u64::MAX), options, 8, || {
                Cancellation::Signal(&signal)
            });
        assert_eq!(result, Err(Error::Cancelled));
        assert!(refinement.edge_length_cache.get(key).is_none());
    });
}

#[test]
fn shared_worker_panics_preserve_only_the_source_invariant_marker() {
    with_large_refinement(|refinement| {
        assert!(helper_count(refinement.order.len(), refinement.edges.len(), 8) > 0);
        assert_sanitized_panic(refinement, NodeScoreOptions::sized(true), 8);
    });
}

#[test]
fn eligible_inline_worker_panics_preserve_only_the_source_invariant_marker() {
    let positions: Vec<_> = (0..12_u32)
        .map(|i| (f64::from(i * 20), 0.0, 10.0, 10.0))
        .collect();
    let (graph, bodies, order) = graph_with_bodies(&positions, &[]);
    let refinement = Refinement::new(&graph, &bodies, order_from(&order)).unwrap();
    assert_sanitized_panic(
        &refinement,
        NodeScoreOptions {
            include_sizes: false,
            penalize_direction: false,
            enforce_gap: false,
        },
        4,
    );
}

#[test]
fn shared_graph_rounds_match_inline_in_all_source_scoring_modes() {
    with_large_refinement(|refinement| {
        assert!(helper_count(refinement.order.len(), refinement.edges.len(), 8) > 0);
    });
    for (options, [arm, x86]) in [
        (
            NodeScoreOptions::sized(true).into(),
            [0x4161_2dce_9ac4_1da5, 0x4161_2dce_9ac4_1da5],
        ),
        (
            NodeScoreOptions {
                include_sizes: false,
                enforce_gap: false,
                penalize_direction: true,
            }
            .into(),
            [0x4138_c1fb_2745_738c, 0x4138_c1fb_2745_738d],
        ),
        (
            GraphScoreOptions {
                node: NodeScoreOptions::sized(false),
                restore_symmetry_children: false,
            },
            [0x4161_2dce_aa01_1174, 0x4161_2dce_aa01_1174],
        ),
    ] {
        let score = |workers| {
            with_large_refinement(|refinement| {
                refinement
                    .score_with_worker_context(&mut Work::new(u64::MAX), options, workers, || {
                        Cancellation::None
                    })
                    .unwrap()
                    .to_bits()
            })
        };
        let inline = score(1);
        if cfg!(target_arch = "aarch64") {
            assert_eq!(inline, arm);
        } else if cfg!(target_arch = "x86_64") {
            assert_eq!(inline, x86);
        }
        for _ in 0..20 {
            assert_eq!(score(8), inline);
        }
    }
}

#[test]
fn graph_cache_keeps_the_entry_key_captured_before_lazy_routing_costs() {
    let (positions, edges) = runtime_graph_geometry();
    let (graph, bodies, order) = graph_with_bodies(&positions, &edges);
    let refinement = Refinement::new(&graph, &bodies, order_from(&order)).unwrap();
    let options = NodeScoreOptions::sized(true);
    let state = || {
        refinement.edge_length_cache.key(
            refinement.edge_length_options_header(options),
            &refinement.nodes,
        )
    };
    assert_eq!(refinement.scorer.cached_turn_cost(), 0.0);
    assert_eq!(refinement.cached_crossing_cost(), 0.0);
    let cold = state();
    assert!(refinement.edge_length_cache.get(cold).is_none());
    let run = || {
        refinement
            .score_with_worker_context(&mut Work::new(u64::MAX), options, 4, || Cancellation::None)
            .unwrap()
    };

    let first = run();
    assert_eq!(first.to_bits(), 0x40ad_efe8_bcde_4d22);
    assert_eq!(refinement.scorer.cached_turn_cost(), 111.111_571_179_603_08);
    assert_eq!(refinement.cached_crossing_cost(), 98.304_407_039_157_31);
    let warm = state();
    assert_ne!(cold, warm);
    assert!(refinement.edge_length_cache.get(warm).is_none());

    let second = run();
    assert_eq!(second.to_bits(), first.to_bits());
    for cache_key in [cold, warm] {
        assert_eq!(
            refinement.edge_length_cache.get(cache_key).unwrap().value,
            first
        );
    }

    let checks = AtomicUsize::new(0);
    let poll = || {
        checks.fetch_add(1, Ordering::Relaxed);
        None
    };
    let third = refinement
        .score_with_worker_context(&mut Work::new(u64::MAX), options, 4, || {
            Cancellation::Poll(&poll)
        })
        .unwrap();
    assert_eq!(third.to_bits(), first.to_bits());
    assert_eq!(checks.load(Ordering::Relaxed), 1);
}

#[test]
fn graph_session_prepares_terms_only_after_routing_costs_are_live() {
    use crate::sizeless::refinement::session::EdgeLengthSession;

    let (positions, edges) = runtime_graph_geometry();
    let (graph, bodies, order) = graph_with_bodies(&positions, &edges);
    let refinement = Refinement::new(&graph, &bodies, order_from(&order)).unwrap();
    let mut session = EdgeLengthSession::new(&refinement);
    let mut work = Work::new(u64::MAX);
    let cold = session.score_base(&refinement, &mut work).unwrap();
    assert!(session.base.is_none());
    assert!(session.topology.is_none());
    let warm = session.score_base(&refinement, &mut work).unwrap();
    assert_eq!(cold.to_bits(), warm.to_bits());
    assert!(session.base.is_some());
    assert!(session.topology.is_some());
}

struct InvariantPayload(Arc<AtomicBool>);

impl fmt::Display for InvariantPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.store(true, Ordering::Relaxed);
        f.write_str("worker payload")
    }
}

fn assert_sanitized_panic(refinement: &Refinement<'_>, options: NodeScoreOptions, workers: usize) {
    let formatted = Arc::new(AtomicBool::new(false));
    let seen = AtomicUsize::new(0);
    let poll = || {
        // The graph's entry check succeeds. The next check is the first
        // NodeEdgeLength entry, in the caller or a real worker.
        if seen.fetch_add(1, Ordering::Relaxed) == 1 {
            panic_any(InvariantPayload(Arc::clone(&formatted)));
        }
        None
    };
    let recovered = catch_unwind(AssertUnwindSafe(|| {
        refinement.score_with_worker_context(&mut Work::new(u64::MAX), options, workers, || {
            Cancellation::Poll(&poll)
        })
    }))
    .expect_err("invariant failure returns only when every worker has joined");
    assert_eq!(
        recovered.downcast_ref::<&str>(),
        Some(&WORKER_INVARIANT_FAILURE)
    );
    assert!(!formatted.load(Ordering::Relaxed));
    let key = refinement.edge_length_cache.key(
        refinement.edge_length_options_header(options),
        &refinement.nodes,
    );
    assert!(refinement.edge_length_cache.get(key).is_none());
}

fn with_large_refinement<R>(run: impl FnOnce(&Refinement<'_>) -> R) -> R {
    let (graph, bodies, order, layout_graph) = large_edge_length_graph();
    let topology = TreePreprocess::from_authored(&layout_graph);
    let mut refinement =
        Refinement::for_positioned_graph(&graph, &bodies, order_from(&order), cell_size(&bodies))
            .unwrap();
    refinement.compound = Some(Compound::new(
        &layout_graph,
        &topology,
        Vec::new(),
        Vec::new(),
    ));
    refinement.configure_compound_scorer().unwrap();
    run(&refinement)
}

#[test]
fn graph_scoring_parts_are_identical_under_polled_and_signalled_contexts() {
    let (mut positions, mut edges) = runtime_graph_geometry();
    positions.push((200.0, 200.0, 30.0, 30.0));
    edges.extend([(12, 0), (3, 7)]);
    let (graph, bodies, order) = graph_with_bodies(&positions, &edges);
    let refinement = Refinement::new(&graph, &bodies, order_from(&order)).unwrap();
    let run = |cancellation| {
        let mut work = Work::new(u64::MAX);
        let mut result = Vec::new();
        let options = NodeScoreOptions::sized(true);
        for &node in &order {
            let length_poll = ScoringPoll::new(cancellation).unwrap();
            let length_check = || length_poll.check().map_err(|_| Error::Cancelled);
            let length = refinement
                .scorer
                .score_with_checks(
                    node,
                    &bodies,
                    &mut work,
                    options,
                    ScoringChecks(Some(&length_check)),
                )
                .unwrap();
            let symmetry_poll = ScoringPoll::new(cancellation).unwrap();
            let symmetry_check = || symmetry_poll.check().map_err(|_| Error::Cancelled);
            let symmetry = refinement
                .scorer
                .symmetry_with_checks(
                    node,
                    &bodies,
                    &mut work,
                    ScoringChecks(Some(&symmetry_check)),
                )
                .unwrap();
            result.extend([length, symmetry]);
        }
        result.push(f64::from(
            refinement
                .crossings_with_cancellation(&mut work, cancellation)
                .unwrap(),
        ));
        result
    };
    let active = || None;
    let polled = run(Cancellation::Poll(&active));
    let signalled = run(Cancellation::Signal(&active));
    assert_eq!(polled, signalled);
    assert_eq!(polled.len(), 27);
    let digest = polled
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |digest, value| {
            (digest ^ value.to_bits()).wrapping_mul(0x0100_0000_01b3)
        });
    assert_eq!(digest, 0xfb18_4af4_962a_dfd6);
}

type RuntimeGeometry = (Vec<(f64, f64, f64, f64)>, Vec<(usize, usize)>);

fn runtime_graph_geometry() -> RuntimeGeometry {
    let positions: Vec<_> = (0..12_u32)
        .map(|i| {
            (
                f64::from(i * 40),
                f64::from((i % 4) * 30),
                f64::from(20 + i),
                f64::from(10 + (i % 3)),
            )
        })
        .collect();
    let edges: Vec<_> = (1..12).map(|i| (i - 1, i)).collect();
    (positions, edges)
}

fn order_from(order: &[usize]) -> PlacementOrder<'_> {
    PlacementOrder {
        obstacles: order,
        entities: order,
    }
}
