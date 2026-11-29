// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{graph,edge_length,axis}.go.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use super::super::prepare::tests::setup;
use super::*;
use crate::layout_graph::Direction;
use crate::limits::{CancelReason, WorkErrorKind};

pub(in crate::layout_graph::source_views::scoring) fn sized_input(
    case: usize,
) -> (GraphArena, SourceEdgeLengthOptions<'static>) {
    let (mut arena, _, mut options) = setup(case);
    options.include_node_sizes = false;
    let root = arena.root();
    arena.compute_cell_size(root);
    for (i, body) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        let float = |n| f64::from(u32::try_from(n).unwrap());
        arena.node_state[i].top_left = Some(Point {
            x: source_mul_add(float(i % 7), 17.27, -14.623),
            y: source_mul_add(float((i * 3) % 5), 28.34, -67.812),
        });
        body.width = float(i + 7) * 2.033;
        body.height = float(i % 4 + 3) * 2.607;
    }
    if case.is_multiple_of(2) {
        arena.node_state[0].nears.extend([1, 2]);
        arena.node_state[1].nears.insert(0);
        arena.node_state[2].nears.insert(0);
    }
    if (3..=8).contains(&case) {
        let table = HashMap::from([
            (0, Arc::new(vec![0, 3, 5].into())),
            (4, Arc::new(vec![4, 8].into())),
        ]);
        let id = arena.tables.common_uncle_siblings.insert(table);
        arena.view_mut(root).entities.common_uncle_siblings = Some(id);
    }
    if case == 4 {
        arena.node_state[1].top_left = None;
        arena.node_state[1].nears.remove(&0);
    }
    if case == 6 {
        arena.node_state[8].cluster = Some(arena.clusters(root)[&0]);
    }
    if case == 7 {
        arena.node_state[2].cluster = Some(arena.clusters(root)[&0]);
    }
    if case == 1 {
        arena.node_state[2].top_left = arena.node_state[0].top_left;
    }
    if case == 8 {
        arena.directions_mut(root).insert(None, Direction::Bottom);
        for (i, slot) in [0, 3, 5].into_iter().enumerate() {
            let i = f64::from(u32::try_from(i).unwrap());
            arena.node_state[slot].top_left = Some(Point {
                x: i * 180.0,
                y: source_mul_add(i, 0.37, 12.25),
            });
        }
    }
    (arena, options)
}

#[test]
fn source_sizeless_scores_match_pinned_scores_cache_and_cancellation() {
    type Row = (
        usize,
        String,
        String,
        String,
        String,
        usize,
        usize,
        usize,
        usize,
    );
    let rows: Vec<Row> = serde_json::from_str(if cfg!(target_arch = "aarch64") {
        include_str!("arm64.json")
    } else {
        include_str!("amd64.json")
    })
    .unwrap();
    for (
        case,
        subset,
        initial,
        second,
        crossing,
        subset_checks,
        initial_checks,
        second_checks,
        warm_checks,
    ) in rows
    {
        let score = |value: f64| format!("{:016x}", value.to_bits());
        let (arena, options) = sized_input(case);
        let root = arena.root();
        let count = Cell::new(0);
        let measure = || {
            count.set(count.get() + 1);
            None
        };
        let subset_nodes = [3, 0, 4, 0];
        let actual = arena
            .source_sizeless_nodes_edge_length(&subset_nodes, options, Cancellation::Poll(&measure))
            .unwrap();
        assert_eq!(score(actual), subset, "case {case}, subset");
        assert_eq!(count.get(), subset_checks, "case {case}, subset");
        for stop in 1..=subset_checks {
            count.set(0);
            let cancel = || {
                count.set(count.get() + 1);
                (count.get() >= stop).then_some(CancelReason::Cancelled)
            };
            let error = arena
                .source_sizeless_nodes_edge_length(
                    &subset_nodes,
                    options,
                    Cancellation::Poll(&cancel),
                )
                .unwrap_err();
            assert_eq!(
                error.kind,
                WorkErrorKind::Cancelled(CancelReason::Cancelled)
            );
            assert_eq!(count.get(), stop);
        }

        let key = arena.source_edge_length_state(root, options);
        count.set(0);
        let actual = arena
            .source_sizeless_edge_length(root, options, Cancellation::Poll(&measure))
            .unwrap();
        assert_eq!(score(actual), initial, "case {case}, cold");
        assert_eq!(count.get(), initial_checks, "case {case}, cold");
        assert_eq!(
            score(arena.view(root).routing_costs().crossing),
            crossing,
            "case {case}, crossing cost"
        );
        if key != 0 {
            assert_eq!(
                arena
                    .view(root)
                    .edge_length_cache
                    .get(&key)
                    .unwrap()
                    .to_bits(),
                actual.to_bits()
            );
        }
        count.set(0);
        let actual = arena
            .source_sizeless_edge_length(root, options, Cancellation::Poll(&measure))
            .unwrap();
        assert_eq!(score(actual), second, "case {case}, second");
        assert_eq!(count.get(), second_checks, "case {case}, second");
        count.set(0);
        let actual = arena
            .source_sizeless_edge_length(root, options, Cancellation::Poll(&measure))
            .unwrap();
        assert_eq!(score(actual), second, "case {case}, warm");
        assert_eq!(count.get(), warm_checks, "case {case}, warm");

        let (arena, options) = sized_input(case);
        count.set(0);
        let cancel = || {
            count.set(count.get() + 1);
            (count.get() >= initial_checks).then_some(CancelReason::Cancelled)
        };
        let error = arena
            .source_sizeless_edge_length(root, options, Cancellation::Poll(&cancel))
            .unwrap_err();
        assert_eq!(
            error.kind,
            WorkErrorKind::Cancelled(CancelReason::Cancelled)
        );
        assert_eq!(count.get(), initial_checks);
        assert!(arena.view(root).edge_length_cache.is_empty());
        assert_eq!(score(arena.view(root).routing_costs().crossing), crossing);
    }
}
