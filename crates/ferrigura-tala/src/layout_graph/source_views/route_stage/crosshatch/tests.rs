// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/stage_context_atomicity_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::{
    Arrangement,
    source_views::{ClusterId, ClusterView, SourceEdgeAbduction, tests::arena},
};
use crate::limits::CancelReason;

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn fixture() -> GraphArena {
    let mut arena = arena(5, &[[0, 2], [1, 3]]);
    let view = arena.root();
    arena.view_mut(view).nodes = vec![0, 1, 2, 3];
    arena.containers_mut(view).insert(None, vec![0, 1, 2, 3]);
    for (slot, ([x, y], [width, height])) in [
        ([0.0, 0.0], [100.0, 100.0]),
        ([0.0, 200.0], [100.0, 100.0]),
        ([400.0, 0.0], [100.0, 100.0]),
        ([400.0, 200.0], [100.0, 100.0]),
        ([-50.0, -50.0], [250.0, 400.0]),
    ]
    .into_iter()
    .enumerate()
    {
        arena.node_state[slot].top_left = Some(point(x, y));
        [
            arena.ordered_graph.nodes[slot].width,
            arena.ordered_graph.nodes[slot].height,
        ] = [width, height];
    }
    for (slot, y) in [50.0, 250.0].into_iter().enumerate() {
        let mut route = Vec::with_capacity(5);
        route.extend([point(100.0, 100.0), point(400.0, y)]);
        arena.edge_routes.insert(slot, route);
    }
    arena.node_state[0].cluster = Some(ClusterId(0));
    arena.node_state[1].cluster = Some(ClusterId(0));
    arena.node_state[4].is_cluster_vessel = true;
    arena.cluster_records.push(ClusterView {
        owner: Some(view),
        vessel: Some(4),
        nodes: vec![0, 1].into(),
        abductions: (0..2)
            .map(|edge| SourceEdgeAbduction {
                identity: SourceEdgeAbduction::new_identity(),
                edge,
                original_from: Some(edge),
                current_from: Some(edge),
                current_to: Some(edge + 2),
                original_to: None,
            })
            .collect(),
        arrangement: Some(Arrangement::Row),
        desired_arrangement: Some(Arrangement::Row),
        ..ClusterView::default()
    });
    arena.clusters_mut(view).insert(4, ClusterId(0));
    arena
}

type Routes = [(Vec<Point>, usize, *const Point); 2];

fn routes(arena: &GraphArena) -> Routes {
    [0, 1].map(|slot| {
        let points = &arena.edge_routes[&slot];
        (points.to_vec(), points.capacity(), points.as_ptr())
    })
}

fn limited(arena: &mut GraphArena, limit: u64) -> (Result<(), Error>, u64) {
    let view = arena.root();
    let mut guard = SourceRouteGuard::new(Cancellation::None, limit).unwrap();
    let result = arena
        .validate_source_view(view, Cancellation::None, STAGE)
        .map_err(crate::layout_graph::source_views::preflight::PreflightError::into_layout_error)
        .and_then(|()| arena.validate_source_route_geometry(view, &[], &mut guard))
        .and_then(|()| {
            arena.source_route_transaction(view, &[], &mut guard, |arena, work| {
                arena.crosshatch(view, work)
            })
        });
    (result, guard.used())
}

#[test]
fn source_crosshatch_cancellation_after_route_mutation_restores_backing() {
    let mut arena = fixture();
    let view = arena.root();
    let before = routes(&arena);
    let polls = Cell::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        // The live Go observer detects the first replacement at this poll.
        (polls.get() == 17).then_some(CancelReason::Cancelled)
    };
    assert_eq!(
        arena.crosshatch_source_routes(view, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    );
    assert_eq!(polls.get(), 17);
    assert_eq!(routes(&arena), before);
}

#[test]
fn source_crosshatch_exact_work_boundary_is_atomic() {
    let minimum = (1..1024)
        .find(|&limit| limited(&mut fixture(), limit).0.is_ok())
        .unwrap();
    assert_eq!(minimum, 84);
    let mut arena = fixture();
    let before = routes(&arena);
    assert_eq!(
        limited(&mut arena, minimum - 1),
        (Err(Error::WorkLimit), minimum - 1)
    );
    assert_eq!(routes(&arena), before);

    assert_eq!(limited(&mut arena, minimum), (Ok(()), minimum));
    assert_eq!(
        arena.edge_routes[&0],
        [point(100.0, 50.0), point(400.0, 50.0)]
    );
    assert_eq!(
        arena.edge_routes[&1],
        [point(100.0, 250.0), point(400.0, 250.0)]
    );
    for ((_, capacity, backing), (_, _, original)) in routes(&arena).into_iter().zip(before) {
        assert_eq!(capacity, 2);
        assert_ne!(backing, original);
    }
}
