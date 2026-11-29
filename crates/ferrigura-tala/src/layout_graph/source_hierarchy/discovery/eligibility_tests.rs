// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{flow_rules,placement,self_loop_correctness}_test.go.

use super::*;
use crate::layout_graph::source_hierarchy::{
    candidates, is_eligible_container, tests::authored_hierarchy_fixture,
};

fn edge_arrows_test(sink: bool) {
    for edges in [
        vec![[1, 2]],
        vec![[1, 2], if sink { [3, 2] } else { [1, 3] }],
    ] {
        let count = edges.len();
        let mut arena = authored_hierarchy_fixture(
            &[(1, 1.0, 1.0), (2, 1.0, 1.0), (3, 1.0, 1.0)][..count + 1],
            &edges,
            &[],
        );
        for [source, target] in [[false, false], [true, true], [true, false], [false, true]] {
            let changing = &mut arena.ordered_graph.edges[count - 1];
            changing.source_arrow = source;
            changing.target_arrow = target;
            let observed = if sink {
                is_sink(&arena, 1)
            } else {
                is_source(&arena, 0)
            };
            assert_eq!(observed, !source && target);
        }
    }
}

#[test]
fn is_source_requires_all_structural_edges_directed_outward() {
    edge_arrows_test(false);
}

#[test]
fn is_sink_requires_all_structural_edges_directed_inward() {
    edge_arrows_test(true);
}

fn eligible_workflow(
    count: usize,
    descendants: usize,
    edges: &[[i64; 2]],
    level_count: usize,
    level_at: impl Fn(usize) -> usize,
    sinks: usize,
) -> bool {
    let ids = (1..=count).map(|id| (id as i64, 100.0, 60.0));
    let descendants_ids =
        (1..=descendants).map(|offset| ((count + edges.len() + offset) as i64, 30.0, 30.0));
    let sizes: Vec<_> = ids.chain(descendants_ids).collect();
    let mut arena = authored_hierarchy_fixture(&sizes, edges, &[]);
    let root = arena.root();
    arena.containers_mut(root).clear();
    arena.view_mut(root).nodes.truncate(count);
    for (index, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
        edge.id = (count + index + 1) as i64;
    }
    if descendants != 0 {
        arena
            .containers_mut(root)
            .insert(Some(3), (count..count + descendants).collect());
        arena.node_state[3].is_container = true;
        for child in count..count + descendants {
            arena.ordered_graph.nodes[child].parent = Some(3);
            arena.node_state[child].graph = None;
        }
    }
    let component = Component {
        arena: &arena,
        view: root,
        edges: &[],
    };
    let hierarchy = HierarchyView {
        level_count,
        levels: (0..count).map(|slot| (slot, level_at(slot))).collect(),
    };
    Discovery::default().is_valid(&component, &hierarchy, 1, sinks)
}

#[test]
fn automatic_workflow_bounds_include_descendants_and_structural_edges() {
    for (nodes, descendants, parallel, loops, expected) in [
        (128, 0, 0, 0, true),
        (129, 0, 0, 0, false),
        (126, 2, 0, 0, true),
        (127, 2, 0, 0, false),
        (128, 0, 128, 0, true),
        (128, 0, 129, 0, false),
        (128, 0, 128, 3, true),
    ] {
        let mut edges = vec![[1, 2], [1, 3], [2, 4], [3, 4]];
        edges.extend((4..nodes as i64).map(|id| [id, id + 1]));
        let original = edges.clone();
        edges.extend(original.into_iter().cycle().take(parallel));
        edges.extend(std::iter::repeat_n([1, 1], loops));
        let accepted = eligible_workflow(
            nodes,
            descendants,
            &edges,
            nodes - 1,
            |slot| if slot == 1 { 1 } else { slot.saturating_sub(1) },
            1,
        );
        assert_eq!(
            accepted, expected,
            "{nodes} nodes, {descendants} descendants, {parallel} parallel, {loops} loops"
        );
    }
}

#[test]
fn automatic_workflow_bounds_preserve_ordinary_hierarchy() {
    const LEVELS: usize = 12;
    const COLUMNS: usize = 12;
    let mut edges: Vec<_> = (0..LEVELS - 1)
        .flat_map(|level| {
            (0..COLUMNS).map(move |column| {
                let id = (level * COLUMNS + column + 1) as i64;
                [id, id + COLUMNS as i64]
            })
        })
        .collect();
    edges.extend((1..COLUMNS as i64).map(|id| [id, id + 1]));
    assert!(eligible_workflow(
        LEVELS * COLUMNS,
        0,
        &edges,
        LEVELS,
        |slot| slot / COLUMNS,
        COLUMNS
    ));
}

#[test]
fn hierarchy_edge_direction_ignores_self_loops() {
    let arena = authored_hierarchy_fixture(
        &[(1, 10.0, 10.0), (2, 10.0, 10.0)],
        &[[1, 2], [1, 1]],
        &[(1, 0), (2, 1)],
    );
    assert_eq!(
        edge_directions(&arena, arena.root(), &arena.hierarchy_records[0]),
        (1, 0)
    );
}

const AUTOMATIC: [[i64; 2]; 9] = [
    [1, 2],
    [1, 3],
    [1, 4],
    [2, 5],
    [3, 6],
    [4, 7],
    [5, 8],
    [6, 8],
    [7, 8],
];

fn automatic_graph(loops: impl IntoIterator<Item = [i64; 2]>) -> GraphArena {
    let sizes: Vec<_> = (1..=8).map(|id| (id, 100.0, 100.0)).collect();
    let edges: Vec<_> = AUTOMATIC.into_iter().chain(loops).collect();
    authored_hierarchy_fixture(&sizes, &edges, &[])
}

fn assign(arena: &mut GraphArena) {
    let view = arena.root();
    let candidates = candidates(arena, view);
    Discovery::default()
        .assign(arena, view, None, &candidates, Cancellation::None)
        .unwrap();
}

fn assert_shared(arena: &GraphArena) {
    let hierarchy = arena.node_state[0]
        .hierarchy
        .expect("expected one automatic hierarchy");
    assert!(
        arena.node_state[..8]
            .iter()
            .all(|node| node.hierarchy == Some(hierarchy))
    );
    assert_eq!(
        (0..8)
            .map(|slot| arena.hierarchy_records[hierarchy.0].levels[&slot])
            .collect::<Vec<_>>(),
        [0, 1, 1, 1, 2, 2, 2, 3],
    );
}

#[test]
fn hierarchy_classification_ignores_source_self_loop() {
    let mut arena = automatic_graph([[1, 1]]);
    assign(&mut arena);
    assert_shared(&arena);
}

#[test]
fn automatic_hierarchy_statistics_ignore_self_loops() {
    let mut direction = automatic_graph((1..=8).map(|id| [id, id]));
    let mut degree = automatic_graph([[2, 2]; 5]);
    for arena in [&mut direction, &mut degree] {
        assign(arena);
        assert_shared(arena);
    }
}

#[test]
fn hierarchical_container_ignores_descendant_self_loop() {
    let sizes: Vec<_> = std::iter::once((1, 100.0, 40.0))
        .chain((2..=8).map(|id| (id, 100.0, 100.0)))
        .chain([(9, 20.0, 10.0)])
        .collect();
    let edges: Vec<_> = AUTOMATIC.into_iter().chain([[9, 9]]).collect();
    let mut arena = authored_hierarchy_fixture(&sizes, &edges, &[]);
    let view = arena.root();
    arena.containers_mut(view).insert(None, (0..8).collect());
    arena.containers_mut(view).insert(Some(0), vec![8]);
    arena.node_state[0].is_container = true;
    arena.ordered_graph.nodes[0].children.push(8);
    arena.ordered_graph.nodes[8].parent = Some(0);
    assert!(is_eligible_container(&arena, view, 0));
    assign(&mut arena);
    assert_shared(&arena);
}

#[test]
fn one_many_one_classification_ignores_self_loop_order() {
    let sizes: Vec<_> = (1..=5).map(|id| (id, 100.0, 100.0)).collect();
    for (loop_id, first) in [(2, true), (2, false), (1, true)] {
        let ordinary = (2..=4).flat_map(|id| [[1, id], [id, 5]]);
        let edges: Vec<_> = first
            .then_some([loop_id, loop_id])
            .into_iter()
            .chain(ordinary)
            .chain((!first).then_some([loop_id, loop_id]))
            .collect();
        let mut arena = authored_hierarchy_fixture(&sizes, &edges, &[]);
        assign(&mut arena);
        assert!(arena.node_state.iter().all(|node| node.hierarchy.is_none()));
    }
}
