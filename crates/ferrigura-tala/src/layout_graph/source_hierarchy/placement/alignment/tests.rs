// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/brandes_kopf_test.go.

use super::*;
use crate::layout_graph::source_hierarchy::tests::authored_hierarchy_fixture;

const SIBLING_GAP: f64 = 60.0;

fn alignment_fixture() -> (GraphArena, PlacementGraph) {
    let mut arena = authored_hierarchy_fixture(
        &[
            (1, 50.0, 50.0),
            (2, 45.0, 50.0),
            (3, 50.0, 50.0),
            (4, 50.0, 50.0),
            (5, 30.0, 50.0),
            (6, 75.0, 50.0),
            (7, 50.0, 50.0),
        ],
        &[[1, 4], [2, 4], [3, 5], [3, 7], [4, 6], [4, 7]],
        &[(1, 0), (2, 0), (3, 0), (4, 1), (5, 1), (6, 2), (7, 2)],
    );
    for (node, (x, y)) in [
        (0., 0.),
        (100., 0.),
        (200., 0.),
        (0., 100.),
        (100., 100.),
        (0., 200.),
        (100., 200.),
    ]
    .into_iter()
    .enumerate()
    {
        arena.node_state[node].top_left = Some(crate::Point { x, y });
    }
    let view = arena.root();
    // The source alignment fixture keeps its direct long edge rather than
    // calling breakLongConnections.
    let mut graph = PlacementGraph::default();
    let nodes = graph
        .create_nodes(&arena, view, &arena.view(view).nodes, &mut None)
        .unwrap();
    graph.connect_placement_nodes(&arena, view, &nodes).unwrap();
    graph.group_levels(&nodes);
    graph.initialize_ranks();
    (arena, graph)
}

fn slot(graph: &PlacementGraph, alignment: &Alignment, symbol: u8) -> AlignmentSlot {
    let node = Body::Node((symbol - b'a') as usize);
    alignment
        .nodes
        .iter()
        .position(|entry| graph.items[entry.node].body == node)
        .unwrap()
}

fn symbol(graph: &PlacementGraph, alignment: &Alignment, slot: AlignmentSlot) -> u8 {
    let Body::Node(node) = graph.items[alignment.nodes[slot].node].body else {
        panic!("fixture uses authored nodes");
    };
    b'a' + u8::try_from(node).unwrap()
}

fn create_alignment(arena: &GraphArena, graph: &mut PlacementGraph, direction: usize) -> Alignment {
    Alignment::create(
        graph,
        arena,
        arena.root(),
        ORIENTATIONS[direction],
        false,
        Cancellation::None,
    )
    .unwrap()
}

fn vertical(arena: &GraphArena, graph: &mut PlacementGraph, direction: usize) -> Alignment {
    let mut alignment = create_alignment(arena, graph, direction);
    let conflicts = create_alignment(arena, graph, 0)
        .conflicts(graph, Cancellation::None)
        .unwrap();
    alignment
        .vertical(graph, &conflicts, Cancellation::None)
        .unwrap();
    alignment
}

fn check_vertical(direction: usize, roots: &[u8; 7], aligned: &[u8; 7]) {
    let (arena, mut graph) = alignment_fixture();
    let alignment = vertical(&arena, &mut graph, direction);
    for ((current, &root), &neighbor) in (b'a'..=b'g').zip(roots).zip(aligned) {
        let node = &alignment.nodes[slot(&graph, &alignment, current)];
        assert_eq!(symbol(&graph, &alignment, node.root), root);
        assert_eq!(symbol(&graph, &alignment, node.aligned), neighbor);
        if direction == 0 {
            assert!(graph.body_size(&arena, node.node)[0] <= alignment.nodes[node.root].width);
        }
    }
    if direction == 0 {
        assert_eq!(alignment.nodes[slot(&graph, &alignment, b'a')].width, 75.0);
    }
}

#[test]
fn vertical_alignment_top_left() {
    check_vertical(0, b"abcacag", b"dbefcag");
}

#[test]
fn vertical_alignment_top_right() {
    check_vertical(1, b"abcbcfb", b"adegcfb");
}

#[test]
fn vertical_alignment_bottom_left() {
    check_vertical(2, b"fbefefg", b"fbeacdg");
}

#[test]
fn vertical_alignment_bottom_right() {
    check_vertical(3, b"agegefg", b"agebcfd");
}

fn check_creation(direction: usize, order: &[u8], checked: &[(u8, Option<u8>, usize, &[u8])]) {
    let (arena, mut graph) = alignment_fixture();
    let alignment = create_alignment(&arena, &mut graph, direction);
    let observed_order: Vec<_> = alignment
        .order
        .iter()
        .map(|&index| symbol(&graph, &alignment, index))
        .collect();
    assert_eq!(observed_order, order);
    let infinity = if ORIENTATIONS[direction].left_to_right {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    for &(current, previous, rank, medians) in checked {
        let index = slot(&graph, &alignment, current);
        let node = &alignment.nodes[index];
        assert_eq!(
            node.previous.map(|slot| symbol(&graph, &alignment, slot)),
            previous
        );
        assert_eq!(node.width, graph.body_size(&arena, node.node)[0]);
        assert_eq!((node.root, node.aligned, node.sink), (index, index, index));
        assert_eq!(graph.items[node.node].rank, rank);
        assert_eq!((node.x, node.shift), (infinity, -infinity));
        let adjacent: Vec<_> = node
            .medians
            .iter()
            .map(|&slot| symbol(&graph, &alignment, slot))
            .collect();
        assert_eq!(adjacent, medians);
    }
}

#[test]
fn create_alignment_nodes_top_left() {
    check_creation(
        0,
        b"abcdefg",
        &[
            (b'a', None, 0, b""),
            (b'c', Some(b'b'), 2, b""),
            (b'd', None, 0, b"ab"),
        ],
    );
}

#[test]
fn create_alignment_nodes_bottom_right() {
    check_creation(
        3,
        b"gfedcba",
        &[
            (b'g', None, 1, b""),
            (b'f', Some(b'g'), 0, b""),
            (b'e', None, 1, b""),
            (b'd', Some(b'e'), 0, b"gf"),
        ],
    );
}

fn check_block(direction: usize, root: u8, positioned: &[u8; 3], sinks: &[u8; 7]) {
    let (arena, mut graph) = alignment_fixture();
    let mut alignment = vertical(&arena, &mut graph, direction);
    let mut work = guard(Cancellation::None, "test").unwrap();
    let root = slot(&graph, &alignment, root);
    alignment.place_block(&graph, root, &mut work).unwrap();
    let [first, second, third] = positioned.map(|id| slot(&graph, &alignment, id));
    let nodes = &alignment.nodes;
    assert_eq!(nodes[first].x, 0.0);
    if direction == 0 {
        assert_eq!(
            nodes[second].x,
            nodes[first].x + nodes[first].width + SIBLING_GAP
        );
        assert_eq!(
            nodes[third].x,
            nodes[second].x + nodes[second].width + SIBLING_GAP
        );
    } else {
        assert_eq!(
            nodes[second].x,
            nodes[first].x - nodes[first].width - alignment.gap(&graph, first, second)
        );
        assert_eq!(
            nodes[third].x,
            nodes[second].x - nodes[third].width - alignment.gap(&graph, second, third)
        );
    }
    let infinity = if direction == 0 {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    for (id, &sink) in (b'a'..=b'g').zip(sinks) {
        let index = slot(&graph, &alignment, id);
        if !positioned.contains(&id) {
            assert_eq!(nodes[index].x, infinity);
        }
        assert_eq!(symbol(&graph, &alignment, nodes[index].sink), sink);
        assert_eq!(nodes[index].shift, -infinity);
    }
}

#[test]
fn place_block_top_left() {
    check_block(0, b'c', b"abc", b"aaadefg");
}

#[test]
fn place_block_bottom_right() {
    check_block(3, b'f', b"egf", b"abcdeee");
}

#[test]
fn compaction_separates_classes_after_multiple_shifts() {
    let arena = authored_hierarchy_fixture(
        &[
            (1, 100., 60.),
            (2, 100., 60.),
            (3, 100., 60.),
            (4, 100., 60.),
            (5, 100., 60.),
            (6, 100., 60.),
            (7, 100., 60.),
        ],
        &[[2, 5], [4, 7]],
        &[(1, 0), (2, 0), (3, 1), (4, 1), (5, 1), (6, 2), (7, 2)],
    );
    let mut graph = PlacementGraph::from_component(&arena, arena.root(), None).unwrap();
    let mut alignment = create_alignment(&arena, &mut graph, 0);
    alignment
        .vertical(&graph, &HashSet::new(), Cancellation::None)
        .unwrap();
    alignment.compact(&graph, Cancellation::None).unwrap();
    let nodes = &alignment.nodes;
    for [first, last] in [*b"be", *b"dg"] {
        assert_eq!(
            nodes[slot(&graph, &alignment, first)].x,
            nodes[slot(&graph, &alignment, last)].x
        );
    }
    for node in nodes {
        if let Some(previous) = node.previous {
            let previous = &nodes[previous];
            assert!(
                node.x - (previous.x + graph.body_size(&arena, previous.node)[0]) >= SIBLING_GAP
            );
        }
    }
}

fn conflicts_for(
    arena: &GraphArena,
    adjust: impl FnOnce(&mut PlacementGraph),
) -> HashSet<[RankSlot; 2]> {
    let mut graph = PlacementGraph::from_component(arena, arena.root(), None).unwrap();
    adjust(&mut graph);
    create_alignment(arena, &mut graph, 0)
        .conflicts(&graph, Cancellation::None)
        .unwrap()
}

#[test]
fn marks_no_type_zero_conflict_for_real_edges() {
    let mut arena = authored_hierarchy_fixture(
        &[(1, 10., 10.), (2, 10., 10.), (3, 10., 10.), (4, 10., 10.)],
        &[[1, 4], [2, 3]],
        &[(1, 0), (2, 0), (3, 1), (4, 1)],
    );
    for (slot, (x, y)) in [(0., 0.), (50., 0.), (0., 50.), (50., 50.)]
        .into_iter()
        .enumerate()
    {
        arena.node_state[slot].top_left = Some(crate::Point { x, y });
    }
    assert!(conflicts_for(&arena, |_| {}).is_empty());
}

#[test]
fn marks_both_type_one_conflicts_against_a_long_edge() {
    let arena = authored_hierarchy_fixture(
        &[
            (1, 10., 10.),
            (2, 10., 10.),
            (3, 10., 10.),
            (4, 10., 10.),
            (5, 10., 10.),
            (6, 10., 10.),
        ],
        &[[1, 2], [1, 3], [1, 6], [2, 4], [3, 5], [4, 6], [5, 6]],
        &[(1, 0), (2, 1), (3, 1), (4, 2), (5, 2), (6, 3)],
    );
    let conflicts = conflicts_for(&arena, |graph| {
        assert_eq!(
            graph
                .items
                .iter()
                .filter(|item| matches!(item.body, Body::Chain(_)))
                .count(),
            2
        );
        graph.levels.insert(1, vec![1, 6, 2]);
        graph.levels.insert(2, vec![4, 7, 3]);
        graph.initialize_ranks();
    });
    assert_eq!(conflicts, [[1, 3], [3, 1], [2, 4], [4, 2]].into());
}

#[test]
fn conflict_requires_an_inner_dummy_segment() {
    let arena = authored_hierarchy_fixture(
        &[
            (1, 100., 60.),
            (2, 100., 60.),
            (3, 100., 60.),
            (4, 100., 60.),
            (5, 100., 60.),
            (6, 100., 60.),
        ],
        &[[1, 2], [1, 3], [2, 4], [3, 5], [3, 6], [4, 6], [5, 6]],
        &[(1, 0), (2, 1), (3, 1), (4, 2), (5, 2), (6, 3)],
    );
    let conflicts = conflicts_for(&arena, |graph| {
        assert_eq!(
            graph
                .items
                .iter()
                .filter(|item| matches!(item.body, Body::Chain(_)))
                .count(),
            1
        );
        graph.levels.insert(2, vec![3, 6, 4]);
        graph.initialize_ranks();
    });
    assert!(conflicts.is_empty());
}

#[test]
fn four_pass_median_is_centered_and_reflection_invariant() {
    for (values, expected) in [
        (vec![], 0.0),
        (vec![7.0], 7.0),
        (vec![4.0, -2.0], 1.0),
        (vec![5.0, 1.0, 3.0], 3.0),
        (vec![200.0, -100.0, 100.0, 0.0], 50.0),
        (vec![f64::MAX, f64::MAX], f64::MAX),
    ] {
        let before = values.clone();
        assert_eq!(median(&values), expected);
        let reflected: Vec<_> = values.iter().map(|value| -value).collect();
        assert_eq!(median(&reflected), -expected);
        assert_eq!(values, before);
    }
}

#[test]
fn dag_and_brandes_kopf_poll_during_the_source_node_walk() {
    use std::cell::Cell;

    use crate::layout_graph::source_hierarchy::discovery::dag::{self, DagError, DagWork};
    use crate::limits::{CancelReason, WorkErrorKind};

    let bodies: Vec<_> = (1..=130).map(|id| (id, 10.0, 10.0)).collect();
    let membership: Vec<_> = (1..=130).map(|id| (id, 0)).collect();
    let mut arena = authored_hierarchy_fixture(&bodies, &[], &membership);
    for (slot, node) in arena.node_state.iter_mut().enumerate() {
        node.top_left = Some(crate::Point {
            x: slot as f64 * 20.0,
            y: 0.0,
        });
    }
    let view = arena.root();
    let polls = Cell::new(0);
    let cancel_at_second = || {
        polls.set(polls.get() + 1);
        (polls.get() == 2).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&cancel_at_second);
    let mut work = DagWork::new(cancellation);
    let failed = dag::prepare(&arena, view, &mut work).unwrap_err();
    assert!(
        matches!(failed, DagError::Work(error) if error.kind == WorkErrorKind::Cancelled(CancelReason::Cancelled) && error.location == "MakeSimpleDAG")
    );
    assert_eq!(work.used, [64, 0, 0, 0]);

    polls.set(0);
    let mut graph = PlacementGraph::from_component(&arena, view, None).unwrap();
    let failed = Alignment::create(
        &mut graph,
        &arena,
        view,
        ORIENTATIONS[0],
        false,
        cancellation,
    );
    assert!(matches!(failed, Err(Error::Cancelled)));
    assert_eq!(polls.get(), 2);
}
