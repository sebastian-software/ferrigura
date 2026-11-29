// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{placement,placement_correctness,direction_order}_test.go.

use serde_json::json;

use super::*;
use crate::layout_graph::source_trees::{GraphArena, preprocess_trees, source_fixture};
use crate::limits::{Cancellation, MAX_PLACE_TREES_WORK_UNITS, WorkGuard};

type Link<'a> = (usize, usize, [&'a str; 2]);

const TRIANGLE: [&str; 2] = ["", "triangle"];
const UNDIRECTED: [&str; 2] = ["", ""];
const MIXED: [Link<'_>; 12] = [
    (0, 1, TRIANGLE),
    (2, 1, TRIANGLE),
    (3, 1, TRIANGLE),
    (4, 0, TRIANGLE),
    (4, 5, TRIANGLE),
    (4, 6, TRIANGLE),
    (0, 8, TRIANGLE),
    (8, 9, TRIANGLE),
    (8, 10, TRIANGLE),
    (0, 7, UNDIRECTED),
    (7, 11, TRIANGLE),
    (7, 12, TRIANGLE),
];
const DIRECTIONS: [Link<'_>; 6] = [
    (1, 0, TRIANGLE),
    (2, 0, TRIANGLE),
    (3, 0, TRIANGLE),
    (0, 4, TRIANGLE),
    (0, 5, TRIANGLE),
    (0, 6, TRIANGLE),
];
const DISCONNECTED: [Link<'_>; 6] = [
    (0, 1, TRIANGLE),
    (0, 2, TRIANGLE),
    (0, 3, TRIANGLE),
    (4, 5, UNDIRECTED),
    (4, 6, UNDIRECTED),
    (4, 7, UNDIRECTED),
];
const ATTACHED: [Link<'_>; 9] = [
    (0, 1, TRIANGLE),
    (1, 2, TRIANGLE),
    (2, 0, TRIANGLE),
    (0, 3, TRIANGLE),
    (3, 4, TRIANGLE),
    (3, 5, TRIANGLE),
    (1, 6, TRIANGLE),
    (6, 7, TRIANGLE),
    (6, 8, TRIANGLE),
];

fn fixture(count: usize, links: &[Link<'_>], extract_only: bool) -> GraphArena {
    let ids: Vec<_> = (1..=count).collect();
    let nodes: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(slot, &id)| {
            json!({
                "id": id, "parent": null,
                "topLeft": {"x": slot * 200, "y": (slot % 3) * 50},
                "width": 10.0, "height": 10.0, "fixed": false,
                "table": false, "isContainer": false, "forceHierarchy": false,
                "nears": [], "active": true, "ownsGraph": true,
            })
        })
        .collect();
    let edges: Vec<_> = links
        .iter()
        .enumerate()
        .map(|(index, &(from, to, arrows))| {
            json!({"id": 100 + index, "from": from + 1, "to": to + 1, "arrows": arrows})
        })
        .collect();
    let input = serde_json::from_value(json!({
        "nodes": nodes, "edges": edges,
        "containers": if ids.is_empty() { json!([]) } else { json!([[null, ids]]) },
        "sequences": [], "rootHierarchy": false, "extractOnly": extract_only,
    }))
    .unwrap();
    let mut arena = source_fixture(&input).unwrap();
    let view = arena.root();
    if extract_only {
        let mut guard = work();
        let trees = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        }
        .extract_trees()
        .unwrap();
        arena.replace_trees(view, trees);
    } else {
        preprocess_trees(&mut arena, view, Cancellation::None).unwrap();
    }
    arena
}

fn work() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "PlaceTrees", MAX_PLACE_TREES_WORK_UNITS).unwrap()
}

fn run(
    count: usize,
    links: &[Link<'_>],
    extract_only: bool,
    ordered: bool,
) -> (i64, Vec<Vec<i64>>) {
    let mut arena = fixture(count, links, extract_only);
    let view = arena.root();
    let mut work = work();
    let mut stage = Preprocessing {
        arena: &mut arena,
        view,
        work: &mut work,
    };
    let placements = if ordered {
        stage.ordered_placement_trees()
    } else {
        stage.build_placement_trees()
    }
    .unwrap();
    let rows = placements
        .into_iter()
        .map(|id| {
            let tree = &arena.tree_records[id.0];
            std::iter::once(tree.node)
                .chain(tree.children.iter().map(|child| {
                    let child = &arena.tree_records[child.0];
                    assert_eq!(child.parent, Some(id));
                    let edge = &arena.ordered_graph.edges[child.sentinel_edge.unwrap()];
                    assert!(edge.from == tree.node || edge.to == tree.node);
                    assert!(edge.from == child.node || edge.to == child.node);
                    child.node
                }))
                .map(|slot| arena.ordered_graph.nodes[slot].id)
                .collect()
        })
        .collect();
    (work.used(), rows)
}

#[test]
fn arena_builds_and_orders_isolated_placement_trees() {
    assert_eq!(
        run(13, &MIXED, true, false),
        (25, vec![vec![1, 2], vec![1, 5], vec![1, 8, 9]])
    );
    assert_eq!(
        run(13, &MIXED, true, true),
        (58, vec![vec![1, 8, 9], vec![1, 2], vec![1, 5]])
    );
}

#[test]
fn arena_keeps_disconnected_placement_sentinels_separate() {
    assert_eq!(
        run(8, &DISCONNECTED, false, false),
        (17, vec![vec![1, 2, 3, 4], vec![6, 5]])
    );
    assert_eq!(
        run(8, &DISCONNECTED, false, true),
        (33, vec![vec![1, 2, 3, 4], vec![6, 5]])
    );
}

#[test]
fn arena_retains_direction_order_across_independent_graphs() {
    for _ in 0..40 {
        assert_eq!(
            run(7, &DIRECTIONS, true, false),
            (19, vec![vec![1, 2, 3, 4], vec![1, 5, 6, 7]])
        );
    }
    assert_eq!(
        run(7, &DIRECTIONS, true, true),
        (35, vec![vec![1, 2, 3, 4], vec![1, 5, 6, 7]])
    );
    let mut names = ["Bidirectional", "Inwards", "Outwards", "Other"];
    names.sort_unstable_by_key(|name| direction_order(name));
    assert_eq!(names, ["Outwards", "Inwards", "Bidirectional", "Other"]);
}

#[test]
fn arena_distinguishes_raw_arrowheads_and_attached_roots() {
    let links = [
        (1, 0, TRIANGLE),
        (2, 0, ["", "diamond"]),
        (3, 0, ["", "diamond"]),
        (4, 0, ["triangle", "triangle"]),
        (0, 5, TRIANGLE),
        (0, 6, TRIANGLE),
        (0, 7, UNDIRECTED),
        (0, 8, UNDIRECTED),
    ];
    assert_eq!(
        run(9, &links, true, false),
        (
            27,
            vec![vec![1, 2], vec![1, 3, 4], vec![1, 6, 7, 8, 9], vec![1, 5]]
        )
    );
    assert_eq!(
        run(9, &links, true, true),
        (
            55,
            vec![vec![1, 6, 7, 8, 9], vec![1, 3, 4], vec![1, 2], vec![1, 5]]
        )
    );
    assert_eq!(
        run(9, &ATTACHED, false, false),
        (11, vec![vec![1, 4], vec![2, 7]])
    );
    assert_eq!(
        run(9, &ATTACHED, false, true),
        (27, vec![vec![1, 4], vec![2, 7]])
    );
}

#[test]
fn arena_reconnects_the_first_selected_tree_in_source_node_and_edge_order() {
    for (case, count, links, extract_only, units, nodes, edges) in [
        (
            "isolated",
            13,
            &MIXED[..],
            true,
            38,
            &[1, 8, 12, 13, 9, 10, 11][..],
            &[[1, 8], [8, 12], [8, 13], [1, 9], [9, 10], [9, 11]][..],
        ),
        (
            "attached",
            9,
            &ATTACHED[..],
            false,
            20,
            &[1, 2, 3, 4, 5, 6][..],
            &[[1, 2], [2, 3], [3, 1], [1, 4], [4, 5], [4, 6]][..],
        ),
    ] {
        let mut arena = fixture(count, links, extract_only);
        let view = arena.root();
        let mut guard = work();
        let mut phase = Preprocessing {
            arena: &mut arena,
            view,
            work: &mut guard,
        };
        let trees = phase.ordered_placement_trees().unwrap();
        let before = phase.work.used();
        let placed = phase.initialize_placement_tree(trees[0], None);
        placed.unwrap();
        let added_units = guard.used() - before;
        let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
        let graph = arena.view(view);
        assert_eq!(added_units, units, "{case}");
        assert_eq!(
            graph.nodes.iter().copied().map(id).collect::<Vec<_>>(),
            nodes,
            "{case}"
        );
        assert_eq!(
            graph
                .edges
                .iter()
                .map(|&slot| {
                    let edge = &arena.ordered_graph.edges[slot];
                    [id(edge.from), id(edge.to)]
                })
                .collect::<Vec<_>>(),
            edges,
            "{case}"
        );
        for &node in &graph.nodes[if extract_only { 1 } else { 3 }..] {
            assert_eq!(arena.node_state[node].graph, Some(view));
            assert_eq!(
                arena.node_state[node].top_left,
                Some(Point { x: 0.0, y: 0.0 })
            );
        }
    }
}

#[test]
fn place_without_tree_sentinels_matches_source_budget_and_container_probe() {
    for (count, limit) in [(0, 1), (1, 14), (2, 25), (8, 91)] {
        let mut arena = fixture(count, &[], false);
        let view = arena.root();
        let mut run = |container, limit| {
            place_trees_with_work_limit(
                &mut arena,
                view,
                container,
                Cancellation::None,
                limit,
                |_, _, _, _| panic!("tree-free view reached geometry"),
            )
        };
        assert!(matches!(run(None, limit - 1), Err(Error::WorkLimit)));
        assert_eq!(
            run(None, MAX_PLACE_TREES_WORK_UNITS).unwrap(),
            limit,
            "bodies={count}"
        );
        assert_eq!(run(None, limit).unwrap(), limit, "bodies={count}");
        if count != 0 {
            assert_eq!(run(Some(0), limit).unwrap(), limit);
        }
        assert!(matches!(run(Some(count), limit), Err(Error::InvalidGraph)));
    }
}

#[test]
fn failed_placement_after_reconnect_keeps_original_forest_and_order() {
    let mut arena = fixture(9, &ATTACHED, false);
    let view = arena.root();
    let before = super::super::proof::capture(&arena, view, 0);
    let points = |arena: &GraphArena| {
        arena
            .node_state
            .iter()
            .map(|node| node.top_left)
            .collect::<Vec<_>>()
    };
    let old_positions = points(&arena);
    let old_tree_count = arena.tree_records.len();
    let mut reached = false;
    let result = place_trees_with_work_limit(
        &mut arena,
        view,
        None,
        Cancellation::None,
        MAX_PLACE_TREES_WORK_UNITS,
        |state, root, _, prior| {
            assert_eq!(state.arena.view(view).nodes, [0, 1, 2, 3, 4, 5]);
            assert_eq!(state.tree(root).node, 0);
            assert!(prior.is_empty());
            reached = true;
            Err(Error::InvalidGraph)
        },
    );
    assert!(reached);
    assert!(matches!(result, Err(Error::InvalidGraph)));
    assert_eq!(super::super::proof::capture(&arena, view, 0), before);
    assert_eq!(points(&arena), old_positions);
    assert_eq!(arena.tree_records.len(), old_tree_count);
}
