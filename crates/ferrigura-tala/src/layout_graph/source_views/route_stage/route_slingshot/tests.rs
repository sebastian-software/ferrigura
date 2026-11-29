// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/routing_cancellation_test.go.

use std::cell::Cell;

use super::super::{
    SourceRouteGuard,
    ovg::{OvgBuildLimits, SourceOvgBuild},
    route_search_work::{MAX_ROUTE_SEARCH_WORK, SourceRouteSearchWork},
    routing_history::RoutingHistory,
};
use super::*;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::grid::{Grid, Segment};

fn cancel_flight(include_l: bool, remaining: usize, expected_work: u64) {
    let mut arena = arena(2, &[[0, 1]]);
    let root = arena.root();
    arena.node_state[1].top_left = Some(Point { x: 100.0, y: 100.0 });
    for body in &mut arena.ordered_graph.nodes {
        (body.width, body.height) = (40.0, 40.0);
    }
    arena.ordered_graph.edges[0].target_arrow = false;
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut build =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let ovg = arena
        .build_source_ovg(root, &[], &mut build, &mut stage)
        .unwrap();

    let mut setup =
        SourceRouteSearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
    let grid = Grid::from_source_segments(
        ovg.edges
            .iter()
            .map(|link| {
                let [from, to] = link.ends.map(|slot| ovg.vertices[slot].point);
                Segment { from, to }
            })
            .collect(),
        &mut setup,
    )
    .unwrap();
    let mut history = RoutingHistory::new(&ovg, &grid);
    let search = SourceSlingshot {
        arena: &arena,
        view: root,
        ovg: &ovg,
        crossing_cost: 0.0,
        turn_cost: 0.0,
    };
    let until_cancel = Cell::new(None::<usize>);
    let polls = Cell::new(0);
    let check = || {
        until_cancel.get().and_then(|left| {
            polls.set(polls.get() + 1);
            until_cancel.set(Some(left.saturating_sub(1)));
            (left == 0).then_some(CancelReason::Cancelled)
        })
    };
    let mut work =
        SourceRouteSearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::Poll(&check), None)
            .unwrap();
    until_cancel.set(Some(remaining));
    let result = if include_l {
        search.search(0, &mut history, &mut work)
    } else {
        let nodes = [0, 1].map(|slot| search.geometry(slot).unwrap());
        let diagonal = Orientation::between(&nodes[0], &nodes[1])
            .diagonal()
            .unwrap();
        search
            .flight_search(0, nodes, diagonal, &mut history)
            .unwrap()
            .find_s_shaped_route(&mut work)
    };
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(polls.get(), remaining + 1);
    assert_eq!(work.used(), expected_work);
}

#[test]
fn source_slingshot_cancels_before_l_flight_returns_a_route() {
    cancel_flight(true, 3, 3);
}

#[test]
fn source_slingshot_cancels_before_s_flight_returns_a_route() {
    cancel_flight(false, 2, 1);
}
