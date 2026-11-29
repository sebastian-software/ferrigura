// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{placement,self_loop_correctness}_test.go.

use super::*;
use crate::layout_graph::source_hierarchy::{
    Discovery, candidates, tests::authored_hierarchy_fixture,
};
use crate::limits::Cancellation;

#[test]
fn group_placement_nodes_by_level_preserves_authored_siblings() {
    let mut arena = authored_hierarchy_fixture(
        &[
            (1, 89.0, 100.0),
            (2, 43.0, 87.0),
            (3, 91.0, 67.0),
            (4, 101.0, 101.0),
            (5, 54.0, 43.0),
        ],
        &[[1, 2], [2, 3], [1, 4], [2, 5], [1, 5]],
        &[],
    );
    let view = arena.root();
    let candidates = candidates(&arena, view);
    Discovery::default()
        .assign(&mut arena, view, None, &candidates, Cancellation::None)
        .unwrap();

    let mut graph = PlacementGraph::default();
    let roots = graph
        .create_nodes(&arena, view, &arena.view(view).nodes, &mut None)
        .unwrap();
    graph.group_levels(&roots);
    let ids: Vec<Vec<i64>> = graph
        .levels
        .values()
        .map(|slots| {
            slots
                .iter()
                .map(|&slot| {
                    let Body::Node(node) = graph.items[slot].body else {
                        panic!("expected authored node")
                    };
                    arena.ordered_graph.nodes[node].id
                })
                .collect()
        })
        .collect();
    assert_eq!(ids, [vec![1], vec![2, 4], vec![3, 5]]);
}

#[test]
fn hierarchy_placement_degree_ignores_self_loops() {
    let arena =
        authored_hierarchy_fixture(&[(1, 10.0, 10.0), (2, 10.0, 10.0)], &[[1, 2], [1, 1]], &[]);
    assert_eq!(RankNode::new(Body::Node(0), 0).degree(&arena), 1);
}
