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
struct PlainFixtureGeometry {
    moved: std::cell::Cell<bool>,
}

impl IslandJoinGeometry for PlainFixtureGeometry {
    fn bounds(
        &self,
        arena: &GraphArena,
        _view: ViewId,
        nodes: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<[Point; 2], Error> {
        let mut top = Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        };
        let mut bottom = Point {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        };
        for &node in nodes {
            work.step().map_err(WorkError::into_layout_error)?;
            let p = arena.node_state[node].top_left.unwrap();
            let body = &arena.ordered_graph.nodes[node];
            top.x = top.x.min(p.x);
            top.y = top.y.min(p.y);
            bottom.x = bottom.x.max((p.x + body.width).round());
            bottom.y = bottom.y.max((p.y + body.height).round());
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok([top, bottom])
    }

    fn would_overlap(
        &self,
        arena: &GraphArena,
        view: ViewId,
        node: usize,
        p: Point,
        exempt: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let body = &arena.ordered_graph.nodes[node];
        let mut units = exempt.len();
        for &other in &arena.view(view).nodes {
            units += 1;
            if other == node {
                continue;
            }
            let q = arena.node_state[other].top_left.unwrap();
            let other_body = &arena.ordered_graph.nodes[other];
            if p.x > q.x + other_body.width + 500.0
                || p.x + body.width + 500.0 < q.x
                || p.y > q.y + other_body.height + 500.0
                || p.y + body.height + 500.0 < q.y
                || exempt.contains(&other)
            {
                continue;
            }
            units += body.incident_edges.len();
            let connected = body.incident_edges.iter().any(|&edge| {
                let edge = &arena.ordered_graph.edges[edge];
                edge.from == other || edge.to == other
            });
            let gap = if connected { 60.0 } else { 20.0 };
            if p.x < q.x + other_body.width + gap
                && p.x + body.width + gap > q.x
                && p.y < q.y + other_body.height + gap
                && p.y + body.height + gap > q.y
            {
                charge(work, units)?;
                return Ok(true);
            }
        }
        charge(work, units)?;
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(false)
    }

    fn translate(&self, arena: &mut GraphArena, node: usize, delta: Point) -> Result<(), Error> {
        let owner = arena.node_state[node].graph.unwrap();
        let members = arena.all_descendants(owner, Some(node), true);
        for member in std::iter::once(node).chain(members) {
            arena.node_state[member].top_left = Some(moved_point(arena, member, delta)?);
        }
        self.moved.set(true);
        Ok(())
    }
}

#[test]
fn source_join_matches_the_pinned_plain_geometry_policy_and_budget() {
    let geometry = PlainFixtureGeometry::default();
    let mut graph = join_atomicity_graph();
    let root = graph.root();
    let mut guard = shared_work(858);
    graph
        .join_distanced_islands(root, Cancellation::None, Some(&mut guard), &geometry)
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

    let geometry = PlainFixtureGeometry::default();
    let mut graph = join_atomicity_graph();
    let root = graph.root();
    let before = positions(&graph);
    let mut limit = shared_work(857);
    assert!(matches!(
        graph.join_distanced_islands(root, Cancellation::None, Some(&mut limit), &geometry),
        Err(Error::WorkLimit)
    ));
    assert!(geometry.moved.get());
    assert_eq!(positions(&graph), before);
    assert_eq!(limit.used(), 858);
}

#[test]
fn source_join_rolls_back_a_child_translation_on_cancel_or_unwind() {
    use crate::limits::CancelReason;
    use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

    for panic in [false, true] {
        let geometry = PlainFixtureGeometry::default();
        let mut graph = join_atomicity_graph();
        let root = graph.root();
        let before = positions(&graph);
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
    }
}

#[test]
fn source_join_retries_the_open_axis_of_a_fixed_origin_boundary() {
    let geometry = PlainFixtureGeometry::default();
    let mut graph = arena(3, &[[0, 1], [1, 2]]);
    let root = graph.root();
    graph.view_mut(root).cell_size = 10.0;
    graph.node_state[2].top_left = Some(Point { x: 0.0, y: 300.0 });
    graph.ordered_graph.nodes[2].fixed_top_left = graph.node_state[2].top_left;
    let mut work = shared_work(659);
    graph
        .join_distanced_islands(root, Cancellation::None, Some(&mut work), &geometry)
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
