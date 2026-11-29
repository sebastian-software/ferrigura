// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/discovery_test.go.

use super::*;
use crate::layout_graph::source_hierarchy::{candidates, tests::authored_hierarchy_fixture};
use crate::layout_graph::source_views::{ClusterId, ClusterView};

const CLASSIC: [[i64; 2]; 10] = [
    [1, 6],
    [1, 4],
    [5, 4],
    [5, 3],
    [4, 2],
    [3, 2],
    [5, 2],
    [2, 6],
    [7, 8],
    [8, 6],
];
const NESTED: [[i64; 2]; 5] = [[0, 4], [0, 5], [1, 6], [6, 7], [3, 7]];

fn sizes(first: i64, count: i64, dimension: f64) -> Vec<(i64, f64, f64)> {
    (first..first + count)
        .map(|id| (id, dimension, dimension))
        .collect()
}

fn graph(count: i64, edges: &[[i64; 2]]) -> GraphArena {
    authored_hierarchy_fixture(&sizes(0, count, 50.0), edges, &[])
}

fn set_containers(arena: &mut GraphArena, rows: &[(Option<usize>, &[usize])]) {
    let root = arena.root();
    arena.containers_mut(root).clear();
    for &(parent, children) in rows {
        arena.containers_mut(root).insert(parent, children.to_vec());
        if let Some(parent) = parent {
            arena.node_state[parent].is_container = true;
            arena.ordered_graph.nodes[parent].children = children.to_vec();
        } else {
            arena.ordered_graph.roots = children.to_vec();
        }
        for &child in children {
            arena.ordered_graph.nodes[child].parent = parent;
        }
    }
}

fn assign(arena: &mut GraphArena) -> Vec<Option<usize>> {
    let root = arena.root();
    let input = candidates(arena, root);
    let before: Vec<_> = arena
        .ordered_graph
        .edges
        .iter()
        .map(|edge| [edge.from, edge.to])
        .collect();
    Discovery::default()
        .assign(arena, root, None, &input, Cancellation::None)
        .unwrap();
    let restored: Vec<_> = arena
        .ordered_graph
        .edges
        .iter()
        .map(|edge| [edge.from, edge.to])
        .collect();
    assert_eq!(restored, before);
    arena
        .node_state
        .iter()
        .enumerate()
        .map(|(slot, state)| {
            state
                .hierarchy
                .map(|group| arena.hierarchy_records[group.0].levels[&slot])
        })
        .collect()
}

#[test]
fn build_propagates_rank_errors() {
    let mut arena = authored_hierarchy_fixture(&sizes(1, 2, 10.0), &[[1, 2]], &[]);
    arena.ordered_graph.nodes[1].id = 1;
    let root = arena.root();
    let candidate = candidates(&arena, root);
    let prepared = dag::prepare(&arena, root, &mut dag::DagWork::new(Cancellation::None)).unwrap();
    assert!(matches!(
        rank::with_limit(
            &prepared.into_rank_graph(),
            Cancellation::None,
            MAX_OPTIMIZATION_WORK_UNITS
        ),
        Err(rank::RankError::Invalid)
    ));
    assert!(matches!(
        Discovery::default().build(&arena, root, true, &candidate, &[], Cancellation::None),
        Err(Error::InvalidGraph)
    ));
    assert!(arena.node_state.iter().all(|node| node.hierarchy.is_none()));
}

#[test]
fn complete_and_incomplete_single_split_join_hierarchies() {
    for complete in [true, false] {
        let edges: Vec<_> = (1..7)
            .flat_map(|node| {
                [[0, node]]
                    .into_iter()
                    .chain((complete || node % 2 == 0).then_some([node, 7]))
            })
            .collect();
        let mut arena = graph(8, &edges);
        let levels = assign(&mut arena);
        assert!(levels.into_iter().all(|level| level.is_some() != complete));
    }
}

#[test]
fn count_hierarchy_edge_directions() {
    let mut arena = authored_hierarchy_fixture(&sizes(1, 8, 1.0), &CLASSIC, &[]);
    let view = arena.root();
    let hierarchy = Discovery::default()
        .build(
            &arena,
            view,
            false,
            &candidates(&arena, view),
            &[],
            Cancellation::None,
        )
        .unwrap()
        .unwrap();
    assert_eq!(edge_directions(&arena, view, &hierarchy), (10, 0));
    arena.ordered_graph.edges[3].target_arrow = false;
    arena.ordered_graph.edges[4].source_arrow = true;
    assert_eq!(edge_directions(&arena, view, &hierarchy), (8, 2));
}

#[test]
fn is_valid_hierarchy() {
    let edges = [
        [1, 2],
        [1, 3],
        [3, 4],
        [3, 5],
        [2, 5],
        [5, 6],
        [5, 7],
        [4, 7],
        [4, 6],
    ];
    let mut arena = authored_hierarchy_fixture(&sizes(1, 7, 1.0), &edges, &[]);
    // The source case uses distinct graph records with the same external ID.
    arena.ordered_graph.nodes[6].id = 6;
    for (directed, count, levels, sources, sinks, valid) in [
        (false, 4, [0, 1, 1, 2, 2, 3, 3], 0, 0, false),
        (false, 3, [0, 1, 1, 2, 1, 1, 1], 0, 0, false),
        (false, 6, [0, 1, 2, 3, 3, 4, 5], 0, 0, false),
        (true, 3, [0, 1, 1, 1, 2, 2, 2], 1, 2, true),
        (true, 2, [0, 1, 1, 0, 0, 1, 1], 1, 2, false),
    ] {
        for edge in &mut arena.ordered_graph.edges {
            edge.target_arrow = directed;
        }
        let graph = Component {
            arena: &arena,
            view: arena.root(),
            edges: &[],
        };
        let hierarchy = HierarchyView {
            level_count: count,
            levels: levels.into_iter().enumerate().collect(),
        };
        assert_eq!(
            Discovery::default().is_valid(&graph, &hierarchy, sources, sinks),
            valid,
            "{levels:?}"
        );
    }
}

#[test]
fn assign_node_hierarchy_inside_containers() {
    let bodies = [
        (1, 100.0, 100.0),
        (2, 30.0, 30.0),
        (3, 30.0, 30.0),
        (4, 50.0, 50.0),
        (5, 50.0, 50.0),
        (6, 50.0, 50.0),
    ];
    let mut arena =
        authored_hierarchy_fixture(&bodies, &[[2, 4], [3, 4], [3, 5], [4, 6], [5, 6]], &[]);
    set_containers(&mut arena, &[(None, &[0]), (Some(0), &[1, 2, 3, 4, 5])]);
    assert_eq!(
        assign(&mut arena),
        [None, Some(0), Some(0), Some(1), Some(1), Some(2)]
    );
}

fn nested_graph(edges: &[[i64; 2]]) -> GraphArena {
    let mut arena = graph(8, edges);
    set_containers(
        &mut arena,
        &[
            (None, &[0, 1, 2, 7]),
            (Some(2), &[3, 5, 6]),
            (Some(3), &[4]),
        ],
    );
    arena
}

#[test]
fn assign_node_hierarchy_with_containers() {
    assert_eq!(
        assign(&mut nested_graph(&NESTED)),
        [0, 0, 1, 1, 1, 1, 1, 2].map(Some)
    );
}

#[test]
fn assign_node_hierarchy_with_containers_and_no_edges_to_descendants() {
    let mut arena = nested_graph(&[[0, 2], [0, 2], [1, 2], [2, 7], [2, 7]]);
    assert_eq!(assign(&mut arena), [0, 0, 1, 1, 1, 1, 1, 2].map(Some));
}

#[test]
fn assign_node_hierarchy_with_containers_and_internal_edges() {
    let mut edges = NESTED.to_vec();
    edges.push([4, 5]);
    assert_eq!(assign(&mut nested_graph(&edges)), [None; 8]);
}

#[test]
fn ignore_abductions_for_node_density_in_hierarchies() {
    let mut arena = graph(
        12,
        &[
            [0, 3],
            [1, 3],
            [1, 4],
            [1, 5],
            [4, 6],
            [4, 7],
            [4, 8],
            [5, 9],
            [5, 10],
            [5, 11],
        ],
    );
    set_containers(
        &mut arena,
        &[
            (None, &[0, 1, 2, 6, 7, 8, 9, 10, 11]),
            (Some(2), &[3, 4, 5]),
        ],
    );
    assert_eq!(
        assign(&mut arena),
        [0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2].map(Some)
    );
}

#[test]
fn workflow_extent_reads_effective_container_direction() {
    let bodies: Vec<_> = (0..83).map(|id| (id, 80.0, 300.0)).collect();
    let mut arena = authored_hierarchy_fixture(&bodies, &[], &[]);
    let view = arena.root();
    arena.view_mut(view).nodes.truncate(80);
    arena.ordered_graph.nodes[0].parent = Some(80);
    arena.ordered_graph.nodes[82].parent = Some(81);
    let mut membership = HierarchyView::default();
    membership.level_count = 80;
    membership.levels.extend((0..80).map(|slot| (slot, slot)));
    arena.node_state[0].cluster = Some(ClusterId(0));
    arena.cluster_records.push(ClusterView {
        vessel: Some(82),
        nodes: vec![0],
        ..Default::default()
    });
    arena
        .directions_mut(view)
        .insert(Some(80), Direction::Bottom);
    arena
        .directions_mut(view)
        .insert(Some(81), Direction::Right);
    let graph = Component {
        arena: &arena,
        view,
        edges: &[],
    };
    assert!(graph.explicit_direction_is_defined());
    assert!(graph.minimum_extent_fits(&membership));
    arena.node_state[82].graph = None;
    let graph = Component {
        arena: &arena,
        view,
        edges: &[],
    };
    assert!(!graph.minimum_extent_fits(&membership));
}

#[test]
fn explicit_neutral_workflow_direction_remains_defined_across_views() {
    let mut arena = graph(4, &[[0, 1], [0, 2], [1, 3], [2, 3]]);
    let root = arena.root();
    let scope = arena.new_view();
    arena.copy_entities_from(scope, root);
    arena.view_mut(scope).nodes = arena.view(root).nodes.clone();
    arena.view_mut(scope).edges = arena.view(root).edges.clone();
    let admit = candidates(&arena, scope);
    let build = |arena: &GraphArena| {
        Discovery::default()
            .build(arena, scope, false, &admit, &[], Cancellation::None)
            .unwrap()
    };
    assert!(build(&arena).is_none());
    arena.record_unset_source_direction(root, None);
    assert!(arena.source_direction_is_defined(scope, None));
    assert!(build(&arena).is_some());
}
