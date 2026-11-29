// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/join_atomicity_test.go.

use super::super::tests::arena;
use super::*;

struct UnusedGeometry;

impl IslandJoinGeometry for UnusedGeometry {
    fn bounds(
        &self,
        _: &GraphArena,
        _: ViewId,
        _: &[usize],
        _: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        panic!("join preflight reached bounds");
    }

    fn would_overlap(
        &self,
        _: &GraphArena,
        _: ViewId,
        _: usize,
        _: Point,
        _: &[usize],
        _: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        panic!("join preflight reached overlap");
    }

    fn translate(&self, _: &mut GraphArena, _: usize, _: Point) -> Result<(), Error> {
        panic!("join preflight reached translation");
    }
}

fn shared_work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "AutolayoutTransactions", limit).unwrap()
}

fn positions(arena: &GraphArena) -> Vec<Option<Point>> {
    arena.node_state.iter().map(|node| node.top_left).collect()
}

fn join_atomicity_graph() -> GraphArena {
    let mut graph = arena(3, &[[0, 1]]);
    let root = graph.root();
    let view = graph.view_mut(root);
    view.nodes = vec![0, 1];
    view.cell_size = 10.0;
    graph.containers_mut(root).insert(None, vec![0, 1]);
    graph.containers_mut(root).insert(Some(0), vec![2]);
    graph.ordered_graph.nodes[2].parent = Some(0);
    graph.ordered_graph.nodes[2].width = 2.0;
    graph.ordered_graph.nodes[2].height = 2.0;
    graph.node_state[0].is_container = true;
    graph.node_state[1].top_left = Some(Point { x: 1000.0, y: 0.0 });
    graph.node_state[2].top_left = Some(Point { x: 1.0, y: 1.0 });
    graph
}

#[test]
fn join_fast_paths_charge_the_existing_guard_at_both_boundaries() {
    for (count, fixed, expected_cost) in [(1, false, 1), (2, true, 2), (2, false, 4)] {
        for (limit, succeed) in [(expected_cost + 1, true), (expected_cost, false)] {
            let mut arena = arena(count, &[]);
            let root = arena.root();
            if fixed {
                for slot in 0..count {
                    arena.ordered_graph.nodes[slot].fixed_top_left =
                        arena.node_state[slot].top_left;
                }
            }
            let before = positions(&arena);
            let mut work = shared_work(limit);
            work.add(1).unwrap();
            let result = arena.join_distanced_islands(
                root,
                Cancellation::None,
                Some(&mut work),
                &UnusedGeometry,
            );
            if succeed {
                result.unwrap();
            } else {
                assert!(matches!(result, Err(Error::WorkLimit)));
            }
            assert_eq!(work.used(), expected_cost + 1);
            assert_eq!(positions(&arena), before);
        }
    }
}

#[test]
fn join_rejects_exhausted_shared_work_before_any_geometry_mutation() {
    let mut arena = join_atomicity_graph();
    let root = arena.root();
    let before = positions(&arena);
    let mut work = shared_work(1);
    work.step().unwrap();
    assert!(matches!(
        arena.join_distanced_islands(root, Cancellation::None, Some(&mut work), &UnusedGeometry),
        Err(Error::WorkLimit)
    ));
    assert_eq!(work.used(), 2);
    assert_eq!(positions(&arena), before);
}

#[derive(Default)]
struct ObservedSourceGeometry<'a> {
    source: SourceIslandGeometry<'a>,
    moved: std::cell::Cell<bool>,
    shared_trial: std::cell::Cell<Option<[Point; 3]>>,
}

impl IslandJoinGeometry for ObservedSourceGeometry<'_> {
    fn bounds(
        &self,
        arena: &GraphArena,
        view: ViewId,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        self.source.bounds(arena, view, nodes, work)
    }

    fn would_overlap(
        &self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        point: Point,
        exempt: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        self.source
            .would_overlap(arena, view, node, point, exempt, work)
    }

    fn translate(&self, arena: &mut GraphArena, node: usize, delta: Point) -> Result<(), Error> {
        self.source.translate(arena, node, delta)?;
        if node == 0 {
            self.moved.set(true);
            if self.source.shared_positions().is_some() {
                self.shared_trial.set(Some(
                    [0, 1, 2].map(|slot| arena.node_state[slot].top_left.unwrap()),
                ));
            }
        }
        Ok(())
    }

    fn shared_positions(&self) -> Option<&SharedJoinPositions<'_>> {
        self.source.shared_positions()
    }
}

fn position_slots(arena: &GraphArena) -> Vec<*const Option<Point>> {
    arena
        .node_state
        .iter()
        .map(|node| std::ptr::from_ref(&node.top_left))
        .collect()
}

#[test]
fn source_join_commits_every_translation_without_moving_the_position_slots() {
    let mut graph = join_atomicity_graph();
    let root = graph.root();
    let slots = position_slots(&graph);
    let before = positions(&graph);
    graph
        .join_source_distanced_islands(root, Cancellation::None, None)
        .unwrap();
    let after = positions(&graph);
    assert!(before.iter().zip(&after).all(|(old, new)| old != new));
    assert_eq!(position_slots(&graph), slots);
    let child_offset = |positions: &[Option<Point>]| {
        let parent = positions[0].unwrap();
        let child = positions[2].unwrap();
        Point {
            x: child.x - parent.x,
            y: child.y - parent.y,
        }
    };
    assert_eq!(child_offset(&before), child_offset(&after));
}

#[test]
fn source_join_matches_the_pinned_plain_geometry_policy_and_budget() {
    for max_work in [MAX_TRANSACTION_WORK, 858] {
        let mut graph = join_atomicity_graph();
        let root = graph.root();
        let mut guard = shared_work(max_work);
        graph
            .join_source_distanced_islands(root, Cancellation::None, Some(&mut guard))
            .unwrap();
        assert_eq!(guard.used(), 858);
        assert_eq!(
            positions(&graph),
            [
                Some(Point { x: 470.0, y: 0.0 }),
                Some(Point { x: 540.0, y: 0.0 }),
                Some(Point { x: 471.0, y: 1.0 }),
            ]
        );
    }

    let geometry = ObservedSourceGeometry::default();
    let mut graph = join_atomicity_graph();
    let root = graph.root();
    let before = positions(&graph);
    let slots = position_slots(&graph);
    let mut limit = shared_work(857);
    assert!(matches!(
        graph.join_distanced_islands(root, Cancellation::None, Some(&mut limit), &geometry),
        Err(Error::WorkLimit)
    ));
    assert!(geometry.moved.get());
    assert_eq!(positions(&graph), before);
    assert_eq!(position_slots(&graph), slots);
    assert_eq!(limit.used(), 858);
}

#[test]
fn sized_source_handoff_replays_join_into_optimizer_and_hidden_children() {
    use crate::NodeGeometry;
    use crate::source_engine::placement_scope::join_sized_positions;

    let mut arena = join_atomicity_graph();
    let root = arena.root();
    let mut candidates = [0, 1].map(|slot| {
        let body = &arena.ordered_graph.nodes[slot];
        let origin = arena.node_state[slot].top_left.unwrap();
        NodeGeometry {
            id: body.id.to_string(),
            x: origin.x,
            y: origin.y,
            width: body.width,
            height: body.height,
        }
    });
    arena
        .move_node_to(
            0,
            Point {
                x: -100.0,
                y: -10.0,
            },
        )
        .unwrap();
    arena.move_node_to(1, Point { x: 1500.0, y: 0.0 }).unwrap();
    let mut work = shared_work(858);
    join_sized_positions(
        &mut arena,
        root,
        &mut candidates,
        Cancellation::None,
        &mut work,
    )
    .unwrap();

    assert_eq!(work.used(), 858);
    assert_eq!(
        candidates.map(|body| [body.x, body.y]),
        [[470.0, 0.0], [540.0, 0.0]]
    );
    assert_eq!(
        arena.node_state[2].top_left,
        Some(Point { x: 471.0, y: 1.0 })
    );
}

#[test]
fn source_join_rolls_back_a_child_translation_on_cancel_or_unwind() {
    use crate::limits::CancelReason;
    use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

    for panic in [false, true] {
        let geometry = ObservedSourceGeometry::default();
        let mut graph = join_atomicity_graph();
        let root = graph.root();
        let before = positions(&graph);
        let slots = position_slots(&graph);
        let poll = || {
            if !geometry.moved.get() {
                return None;
            }
            if panic {
                panic_any(927_u32);
            }
            Some(CancelReason::Cancelled)
        };
        let cancellation = Cancellation::Poll(&poll);
        let result = catch_unwind(AssertUnwindSafe(|| {
            graph.join_distanced_islands(root, cancellation, None, &geometry)
        }));
        if panic {
            assert_eq!(result.unwrap_err().downcast_ref::<u32>(), Some(&927));
        } else {
            assert!(matches!(result.unwrap(), Err(Error::Cancelled)));
        }
        assert!(geometry.moved.get());
        assert_eq!(positions(&graph), before);
        assert_eq!(position_slots(&graph), slots);
    }
}

#[test]
fn source_join_restores_a_shared_position_after_cancellation() {
    use crate::limits::CancelReason;
    use std::cell::Cell;

    let mut graph = join_atomicity_graph();
    let root = graph.root();
    graph.node_state[2].top_left = graph.node_state[0].top_left;
    let groups: &[&[usize]] = &[&[0, 2]];
    let geometry = ObservedSourceGeometry {
        source: SourceIslandGeometry::new(&graph, groups).unwrap(),
        ..ObservedSourceGeometry::default()
    };
    let before = positions(&graph);
    let slots = position_slots(&graph);
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        geometry.moved.get().then_some(CancelReason::Cancelled)
    };
    let outcome = graph.join_distanced_islands(root, Cancellation::Poll(&poll), None, &geometry);

    assert_eq!(outcome, Err(Error::Cancelled));
    assert_eq!(polls.get(), 11);
    assert_eq!(
        geometry.shared_trial.get().unwrap(),
        [
            Point { x: 20.0, y: 0.0 },
            Point { x: 1000.0, y: 0.0 },
            Point { x: 20.0, y: 0.0 },
        ]
    );
    assert_eq!(positions(&graph), before);
    assert_eq!(position_slots(&graph), slots);
    assert!(geometry.shared_positions().is_some());
}

#[test]
fn source_join_rejects_conflicting_shared_position_groups_before_mutation() {
    let mut graph = join_atomicity_graph();
    let root = graph.root();
    let before = positions(&graph);
    assert_eq!(
        graph.join_source_distanced_islands_with_shared_positions(
            root,
            Cancellation::None,
            None,
            &[&[0, 2]]
        ),
        Err(Error::InvalidGraph),
    );
    assert_eq!(positions(&graph), before);
}

#[test]
fn source_join_matches_decorated_bounds_and_positions_from_go() {
    use crate::layout_graph::Label;

    let mut graph = join_atomicity_graph();
    let root = graph.root();
    graph.node_state[0].top_left = Some(Point { x: 0.25, y: -0.5 });
    graph.node_state[1].top_left = Some(Point {
        x: 1_000.125,
        y: 0.0,
    });
    graph.ordered_graph.nodes[0].width = 115.0;
    graph.ordered_graph.nodes[0].height = 120.0;
    graph.ordered_graph.nodes[1].width = 30.0;
    graph.ordered_graph.nodes[1].height = 50.0;

    for (slot, text, width, height, label, icon) in [
        (0, "Outside of frame", 120.0, 15.0, 8, Some(5)),
        (1, "Outside of node", 54.0, 20.0, 2, None),
    ] {
        graph.ordered_graph.nodes[slot].label = Some(Label {
            text: text.into(),
            width,
            height,
        });
        graph.set_decoration_positions(slot, Some(label), icon);
        graph.ordered_graph.nodes[slot]
            .packing_decoration
            .label_position_fixed = true;
        graph.ordered_graph.nodes[slot]
            .packing_decoration
            .icon_position_fixed = icon.is_some();
    }
    graph.node_state[0].margin = [0.0, 130.0, 0.0, 74.0];
    graph.node_state[1].margin = [30.0, 0.0, 0.0, 0.0];
    graph.node_state[1].loop_offsets = Some([34.0, 75.0, 9.0, 8.0]);
    graph.ordered_graph.edges[0].min_width = 123.0;
    graph.ordered_graph.edges[0].min_height = 105.0;

    for (nodes, units, [left, top, right, bottom]) in [
        (&[0][..], 3, [-79.0, -0.5, 246.0, 120.0]),
        (&[1][..], 3, [966.125, -75.0, 1_048.0, 58.0]),
        (&[0, 1][..], 10, [-79.0, -75.0, 1_048.0, 120.0]),
    ] {
        let mut guard = shared_work(units);
        assert_eq!(
            graph
                .source_bounds_with_work_guard(nodes, &mut guard)
                .unwrap(),
            Some([
                Point { x: left, y: top },
                Point {
                    x: right,
                    y: bottom
                }
            ])
        );
        assert_eq!(guard.used(), units);
    }

    let mut guard = shared_work(813);
    graph
        .join_source_distanced_islands(root, Cancellation::None, Some(&mut guard))
        .unwrap();
    assert_eq!(guard.used(), 813);
    assert_eq!(
        positions(&graph),
        [
            Some(Point {
                x: 300.25,
                y: -40.5
            }),
            Some(Point {
                x: 600.125,
                y: 40.0
            }),
            Some(Point { x: 301.0, y: -39.0 }),
        ]
    );
}

#[test]
fn source_join_retries_the_open_axis_of_a_fixed_origin_boundary() {
    let mut graph = arena(3, &[[0, 1], [1, 2]]);
    let root = graph.root();
    graph.view_mut(root).cell_size = 10.0;
    graph.node_state[2].top_left = Some(Point { x: 0.0, y: 300.0 });
    graph.ordered_graph.nodes[2].fixed_top_left = graph.node_state[2].top_left;
    let mut work = shared_work(659);
    graph
        .join_source_distanced_islands(root, Cancellation::None, Some(&mut work))
        .unwrap();
    assert_eq!(work.used(), 659);
    assert_eq!(
        positions(&graph),
        [
            Some(Point { x: 0.0, y: 230.0 }),
            Some(Point { x: 20.0, y: 230.0 }),
            Some(Point { x: 0.0, y: 300.0 }),
        ]
    );
}
