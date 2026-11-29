// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/walk_scratch_test.go.

use std::collections::HashSet;

use super::{GraphArena, ViewId, WorkGuard};
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::Cancellation;

fn source_walk_fixture(seed: i64) -> GraphArena {
    let mut random = GoRand::new(seed);
    let count = 5 + random.int31n(200);
    let mut graph = arena(count, &[]);
    let view = graph.root();
    let mut containers = Vec::new();
    graph.containers_mut(view).clear();
    for node in 0..count {
        let parent = if !containers.is_empty() && random.int31n(5) != 0 {
            Some(containers[random.int31n(containers.len())])
        } else {
            None
        };
        graph
            .containers_mut(view)
            .entry(parent)
            .or_default()
            .push(node);
        graph.ordered_graph.nodes[node].parent = parent;
        if let Some(parent) = parent {
            graph.ordered_graph.nodes[parent].children.push(node);
        }
        if random.int31n(4) == 0 {
            graph.node_state[node].is_container = true;
            containers.push(node);
        }
    }
    if !containers.is_empty() {
        for _ in 0..count / 10 {
            let parent = containers[random.int31n(containers.len())];
            let child = random.int31n(count);
            // The source fixture adds a second traversal edge without
            // overwriting the child's authored parent.
            graph
                .containers_mut(view)
                .entry(Some(parent))
                .or_default()
                .push(child);
        }
    }
    graph
}

fn reference_walk(
    graph: &GraphArena,
    view: ViewId,
    parent: Option<usize>,
    seen: &mut HashSet<usize>,
    output: &mut Vec<usize>,
) -> i64 {
    if parent.is_some_and(|parent| !graph.node_state[parent].is_container) {
        return 0;
    }
    let mut work = 0;
    for &child in graph.containers(view).get(&parent).into_iter().flatten() {
        work += 2;
        if seen.insert(child) {
            output.push(child);
            work += reference_walk(graph, view, Some(child), seen, output);
        }
    }
    work
}

#[test]
fn source_descendant_walk_matches_the_original_dag_order_and_work() {
    let mut expected = Vec::new();
    let mut seen = HashSet::new();
    for seed in 0..120 {
        let graph = source_walk_fixture(seed);
        let view = graph.root();
        for start in std::iter::once(None).chain((0..graph.node_state.len()).map(Some)) {
            seen.clear();
            seen.extend(start);
            expected.clear();
            let units = reference_walk(&graph, view, start, &mut seen, &mut expected);
            let mut guard = WorkGuard::new(Cancellation::None, "WalkScratchRun", i64::MAX).unwrap();
            let guarded = graph
                .all_descendants_with_work(view, start, true, &mut guard)
                .unwrap();
            assert_eq!(guarded, expected, "{seed}/{start:?}");
            assert_eq!(guard.used(), units, "{seed}/{start:?}");
            assert_eq!(graph.all_descendants(view, start, true), expected);
            if start.is_some() {
                // The placement transaction uses this counted descendant walk.
                let (transaction_nodes, transaction_units) = graph.descendants(view, start, true);
                assert_eq!(transaction_nodes, expected);
                assert_eq!(transaction_units, units);
            }
            let start_id = start.map_or(0, |node| graph.ordered_graph.nodes[node].id);
            let visits = guarded
                .iter()
                .map(|&node| graph.ordered_graph.nodes[node].id.to_string())
                .collect::<Vec<_>>()
                .join(",");
            println!("FERRIGURA_DESCENDANT_WALK {seed} {start_id} {units}:{visits}");
        }
    }
}
