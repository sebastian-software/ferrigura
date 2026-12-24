// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/compound_test.go.

use std::cell::Cell;

use super::*;
use crate::fast_hash::FastHashMap;
use crate::geometry::Box;
use crate::limits::CancelReason;

const LIMIT: i64 = 1_000_000_000;

fn fixture(direction: Direction, skip: Option<&str>) -> (GraphArena, ViewId) {
    let mut nodes = Vec::new();
    let mut positions = Vec::new();
    let mut add = |x, y, width, height, parent| {
        let slot = nodes.len();
        nodes.push(LayoutNode {
            id: slot as i64 + 1,
            input_index: slot,
            absolute_id: slot.to_string(),
            parent,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width,
            height,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        });
        positions.push(Point { x, y });
    };
    for i in 0..6 {
        let [width, height] = if i == 3 {
            [300.0, 220.0]
        } else {
            [120.0, 90.0]
        };
        add(f64::from(i) * 400.0, 300.0, width, height, None);
    }
    add(1240.0, 360.0, 80.0, 50.0, Some(3));
    add(1360.0, 420.0, 80.0, 50.0, Some(3));
    if skip == Some("disconnected") {
        add(4000.0, 100.0, 50.0, 50.0, None);
    }
    nodes[3].children.extend([6, 7]);
    if skip == Some("fixed descendant") {
        nodes[6].fixed_top_left = Some(positions[6]);
    }
    let mut edges = Vec::new();
    for [from, to] in [[0, 2], [0, 3], [1, 3], [2, 4], [3, 5], [6, 7], [7, 5]] {
        if from == 6 && skip == Some("no internal edges") {
            continue;
        }
        let slot = edges.len();
        nodes[from].incident_edges.push(slot);
        nodes[to].incident_edges.push(slot);
        edges.push(LayoutEdge {
            id: slot as i64 + 100,
            from,
            to,
            source_arrow: false,
            target_arrow: true,
            absolute_id: slot.to_string(),
            reversed_for_layout: false,
            min_width: 0.0,
            min_height: 0.0,
            label: None,
            is_curve: false,
            border_radius: None,
        });
    }
    let roots = nodes
        .iter()
        .enumerate()
        .filter_map(|(slot, node)| node.parent.is_none().then_some(slot))
        .collect();
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: Some(direction),
        nodes,
        edges,
        roots,
    });
    for (slot, (state, position)) in arena.node_state.iter_mut().zip(positions).enumerate() {
        state.position_identity = u64::try_from(slot).unwrap() + 1;
        state.top_left = Some(position);
        state.source_shape_is_unset = true;
    }
    let view = arena.root();
    arena.directions_mut(view).insert(Some(3), Direction::Right);
    (arena, view)
}

fn sequence_of_state(arena: &GraphArena) -> Vec<(Point, u64, Option<HierarchyId>)> {
    arena
        .node_state
        .iter()
        .map(|node| {
            (
                node.top_left.expect("node is positioned"),
                node.position_identity,
                node.hierarchy,
            )
        })
        .collect()
}

fn run(
    arena: &mut GraphArena,
    view: ViewId,
    cancellation: Cancellation<'_>,
    limit: i64,
) -> (Result<bool, Error>, i64) {
    let mut work = WorkGuard::new(cancellation, "PlaceCompoundTransactions", limit).unwrap();
    let result = arena.place_source_compound(view, &mut GoRand::new(1), cancellation, &mut work);
    (result, work.used())
}

fn box_at(arena: &GraphArena, node: usize) -> Box {
    let point = position(arena, node).unwrap();
    let body = &arena.ordered_graph.nodes[node];
    Box {
        x: point.x,
        y: point.y,
        width: body.width,
        height: body.height,
    }
}

#[test]
fn source_compound_preserves_detail_and_outer_direction() {
    for direction in [
        Direction::Bottom,
        Direction::Top,
        Direction::Left,
        Direction::Right,
    ] {
        let (mut arena, view) = fixture(direction, None);
        let interior = HierarchyId(0);
        arena.hierarchy_records.push(HierarchyView {
            levels: FastHashMap::from_iter([(6, 0), (7, 1)]),
            level_count: 2,
        });
        for node in [6, 7] {
            arena.node_state[node].hierarchy = Some(interior);
        }
        let edges = arena.ordered_graph.edges.clone();
        let child_offsets = |arena: &GraphArena| {
            let container = position(arena, 3).unwrap();
            [6, 7].map(|slot| {
                let child = position(arena, slot).unwrap();
                [child.x - container.x, child.y - container.y]
            })
        };
        let offsets = child_offsets(&arena);
        assert_eq!(
            run(&mut arena, view, Cancellation::None, LIMIT),
            (Ok(true), 394)
        );
        let bounds = match direction {
            Direction::Bottom => [
                [360, 300],
                [90, 300],
                [360, 545],
                [0, 480],
                [360, 790],
                [90, 790],
                [40, 540],
                [160, 600],
            ],
            Direction::Top => [
                [360, 790],
                [90, 790],
                [360, 545],
                [0, 480],
                [360, 300],
                [90, 300],
                [40, 540],
                [160, 600],
            ],
            Direction::Left => [
                [600, 580],
                [600, 365],
                [300, 580],
                [210, 300],
                [0, 580],
                [0, 365],
                [250, 360],
                [370, 420],
            ],
            Direction::Right => [
                [0, 580],
                [0, 365],
                [300, 580],
                [210, 300],
                [600, 580],
                [600, 365],
                [250, 360],
                [370, 420],
            ],
        };
        for (slot, [x, y]) in bounds.into_iter().enumerate() {
            assert_eq!(
                position(&arena, slot),
                Ok(Point {
                    x: f64::from(x),
                    y: f64::from(y)
                }),
                "{direction:?}, node {slot}"
            );
        }
        for (slot, level) in [0, 0, 1, 1, 2, 2, 0, 1].into_iter().enumerate() {
            let hierarchy = arena.node_state[slot]
                .hierarchy
                .expect("ranked source node");
            assert_eq!(arena.hierarchy_records[hierarchy.0].levels[&slot], level);
        }

        assert_eq!(arena.ordered_graph.edges, edges);
        assert_eq!(arena.directions(view)[&Some(3)], Direction::Right);
        assert_eq!(child_offsets(&arena), offsets);
        let host = box_at(&arena, 3);
        for (level, slot) in [6, 7].into_iter().enumerate() {
            let child = box_at(&arena, slot);
            assert!(host.x <= child.x && host.y <= child.y);
            assert!(host.right() >= child.right() && host.bottom() >= child.bottom());
            assert_eq!(arena.node_state[slot].hierarchy, Some(interior));
            assert_eq!(arena.hierarchy_records[interior.0].levels[&slot], level);
        }
        for [from, to] in [[0, 2], [0, 3], [1, 3], [2, 4], [3, 5]] {
            let [a, b] = [from, to].map(|node| box_at(&arena, node));
            let ordered = match direction {
                Direction::Bottom => a.bottom() < b.y,
                Direction::Top => b.bottom() < a.y,
                Direction::Right => a.right() < b.x,
                Direction::Left => b.right() < a.x,
            };
            assert!(ordered, "{from} -> {to}, {direction:?}");
        }
        for i in 0..6 {
            let a = box_at(&arena, i);
            for j in i + 1..6 {
                let b = box_at(&arena, j);
                assert!(
                    a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y
                );
            }
        }
    }
}

#[test]
fn source_compound_rejects_fixed_disconnected_and_undetailed_graphs() {
    for kind in ["fixed descendant", "disconnected", "no internal edges"] {
        let (mut arena, view) = fixture(Direction::Bottom, Some(kind));
        let saved = sequence_of_state(&arena);
        let topology = arena.ordered_graph.clone();
        assert_eq!(
            run(&mut arena, view, Cancellation::None, LIMIT).0,
            Ok(false)
        );
        assert_eq!(sequence_of_state(&arena), saved);
        assert_eq!(arena.ordered_graph, topology);
        assert!(arena.hierarchy_records.is_empty());
    }
}

#[test]
fn source_compound_rolls_back_after_translation_on_cancellation_or_budget() {
    fn execute(limit: i64, cancel_at: usize) -> ((Result<bool, Error>, i64), usize) {
        let (mut arena, view) = fixture(Direction::Bottom, None);
        let saved = sequence_of_state(&arena);
        let topology = arena.ordered_graph.clone();
        let polls = Cell::new(0);
        let poll = || {
            polls.set(polls.get() + 1);
            (polls.get() == cancel_at).then_some(CancelReason::Cancelled)
        };
        let result = run(&mut arena, view, Cancellation::Poll(&poll), limit);
        if result.0.is_err() {
            assert_eq!(sequence_of_state(&arena), saved);
            assert_eq!(arena.ordered_graph, topology);
            assert!(arena.hierarchy_records.is_empty());
        }
        (result, polls.get())
    }
    let ((result, units), final_poll) = execute(LIMIT, 0);
    assert_eq!(result, Ok(true));
    let ((cancelled, charged), polls) = execute(LIMIT, final_poll);
    assert_eq!(cancelled, Err(Error::Cancelled));
    assert_eq!(charged, units);
    assert_eq!(polls, final_poll);
    let ((exhausted, charged), _) = execute(units - 1, 0);
    assert_eq!(exhausted, Err(Error::WorkLimit));
    assert_eq!(charged, units);
}

#[test]
fn source_compound_orders_misaligned_interfaces_by_actual_endpoints() {
    let (mut arena, _) = fixture(Direction::Bottom, None);
    for (slot, (x, y, width)) in [(0.0, 0.0, 200.0), (0.0, 200.0, 40.0), (160.0, 200.0, 40.0)]
        .into_iter()
        .enumerate()
    {
        arena.node_state[slot].top_left = Some(Point { x, y });
        arena.ordered_graph.nodes[slot].width = width;
        arena.ordered_graph.nodes[slot].height = 60.0;
    }
    let connections = [
        Interface {
            blocks: [0, 1],
            offsets: [Point { x: 180.0, y: 0.0 }, Point { x: 20.0, y: 0.0 }],
        },
        Interface {
            blocks: [0, 2],
            offsets: [Point { x: 20.0, y: 0.0 }, Point { x: 20.0, y: 0.0 }],
        },
    ];
    let mut work = WorkGuard::new(Cancellation::None, "CompoundOrder", 10_000).unwrap();
    order::order_interfaces(&mut arena, &[0, 1, 1], 2, &connections, false, &mut work).unwrap();
    assert_eq!(position(&arena, 1).unwrap().x, 160.0);
    assert_eq!(position(&arena, 2).unwrap().x, 0.0);
    assert_eq!(work.used(), 11);
}
