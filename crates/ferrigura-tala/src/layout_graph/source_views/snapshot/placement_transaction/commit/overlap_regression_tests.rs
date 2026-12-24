// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{existing_overlaps,budget_order}_test.go.

use serde_json::json;

use super::super::semantics_tests::{begin, point, record};
use super::*;
use crate::fast_hash::FastHashSet;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::MAX_ENGINE_WORK_UNITS;

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

#[test]
fn source_existing_overlaps_batched_scan_matches_stepped_verdict_and_work() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut regressions = 0;
    for seed in 0..300 {
        let mut rng = GoRand::new(seed);
        let count = 3 + rng.int31n(24);
        let mut graph = arena(count, &[]);
        let root = graph.root();
        graph.containers_mut(root).clear();
        for (record, state) in graph
            .ordered_graph
            .nodes
            .iter_mut()
            .zip(&mut graph.node_state)
        {
            record.width = 10. + draw(&mut rng, 80);
            record.height = 10. + draw(&mut rng, 80);
            state.top_left = Some(point(draw(&mut rng, 300), draw(&mut rng, 300)));
        }
        if rng.int31n(4) == 0 {
            graph.view_mut(root).nodes.push(rng.int31n(count));
        }
        let (transaction, mut guard) = begin(&graph, Default::default(), cancellation);
        let nodes = graph.view(root).nodes.clone();
        for &node in &nodes {
            if rng.int31n(3) == 0 {
                graph
                    .translate_node_position(
                        node,
                        point(draw(&mut rng, 61) - 30., draw(&mut rng, 61) - 30.),
                    )
                    .unwrap();
            }
        }
        let flags = transaction
            .dirty_nodes(
                &graph,
                &nodes,
                &mut ContextPoll {
                    cancellation,
                    total: 0,
                },
                &mut guard,
            )
            .unwrap()
            .unwrap();
        let dirty = nodes
            .into_iter()
            .zip(flags)
            .filter_map(|(node, changed)| changed.then_some(node))
            .collect::<FastHashSet<_>>();
        for affected in [Some(&dirty), None] {
            let run = |legacy| {
                let mut guard =
                    WorkGuard::new(cancellation, "RegressionCheckRun", MAX_ENGINE_WORK_UNITS)
                        .unwrap();
                let mut batch = Batch::new(&mut guard);
                let mut poll = ContextPoll {
                    cancellation,
                    total: 0,
                };
                let result = if legacy {
                    transaction
                        .existing
                        .regressed_stepped(&graph, affected, &mut poll, &mut batch)
                } else {
                    transaction
                        .existing
                        .regressed(&graph, affected, &mut poll, &mut batch)
                };
                (batch.flush_result(result).unwrap(), guard.used())
            };
            let (fast, fast_work) = run(false);
            let (stepped, stepped_work) = run(true);
            assert_eq!(fast, stepped, "seed {seed}");
            if fast {
                regressions += 1;
            } else {
                assert_eq!(fast_work, stepped_work, "seed {seed}");
            }
            record(
                &format!("regression {seed} {}", affected.is_some()),
                json!([fast, stepped, fast_work, stepped_work]),
            );
        }
        transaction.rollback(&mut graph);
    }
    assert!(regressions > 0);
}

#[test]
fn source_existing_overlap_regression_uses_deterministic_commit_work() {
    let signal = || None;
    let mut want = None;
    for run in 0..12 {
        let mut used = Vec::new();
        for cancellation in [Cancellation::Signal(&signal), Cancellation::None] {
            let mut graph = arena(24, &[]);
            for (slot, (record, state)) in graph
                .ordered_graph
                .nodes
                .iter_mut()
                .zip(&mut graph.node_state)
                .enumerate()
            {
                record.width = 40.;
                record.height = 40.;
                let pair = f64::from(u32::try_from(slot / 2).unwrap());
                state.top_left = Some(point(
                    pair * 300. + if slot % 2 == 1 { 43. } else { 0. },
                    0.,
                ));
            }
            let (mut transaction, mut guard) = begin(&graph, Default::default(), cancellation);
            assert!(transaction.existing.near.iter().any(|row| !row.is_empty()));
            let result = transaction.commit(&mut graph, cancellation, &mut guard, |graph, _| {
                for node in (1..24).step_by(2) {
                    graph.translate_node_position(node, point(-1., 0.))?;
                }
                graph.translate_node_position(15, point(-10., 0.))?;
                Ok(PlacementCandidate::Accepted)
            });
            assert_eq!(result, Ok(PlacementCandidate::Rejected));
            used.push(guard.used());
        }
        assert_eq!(used[0], used[1], "run {run}");
        let expected = want.get_or_insert_with(|| used.clone());
        assert_eq!(&used, expected, "run {run}");
        record(&format!("commit regression {run}"), json!(used));
    }
}
