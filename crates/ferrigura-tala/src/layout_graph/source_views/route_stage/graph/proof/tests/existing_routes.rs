// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/pipeline_correctness_test.go.

use super::{
    Anchor, Cancellation, EdgeLabelState, Error, GraphArena, Label, Point, SourceGraphRoute,
    SourceRouteGuard, ViewId, arena,
};
use crate::layout_graph::source_views::RoutingCosts;
use crate::limits::MAX_POSITIONED_ROUTE_POINTS;

fn graph_with_positions(count: usize, links: &[[usize; 2]]) -> GraphArena {
    let mut graph = arena(count, links);
    for (state, x) in graph.node_state.iter_mut().zip([0.0, 100.0, 200.0]) {
        state.top_left = Some(Point { x, y: 0.0 });
    }
    graph
}

fn route(from: f64, to: f64) -> Vec<Point> {
    vec![Point { x: from, y: 5.0 }, Point { x: to, y: 5.0 }]
}

fn reuse_routes(graph: &mut GraphArena, previously_completed: bool) -> Result<bool, Error> {
    type Router =
        fn(&mut GraphArena, ViewId, &[usize], &mut SourceRouteGuard<'_>) -> Result<(), Error>;
    graph.route_source_graph(
        graph.root(),
        SourceGraphRoute {
            force_reroute: false,
            previously_completed,
        },
        Cancellation::None,
        |_| -> Result<Router, Error> {
            panic!("Existing routes must be checked before creating a router")
        },
    )
}

#[test]
fn source_completed_routing_rejects_a_partially_routed_graph() {
    let mut graph = graph_with_positions(3, &[[0, 1], [1, 2]]);
    graph.edge_routes.insert(0, route(10.0, 100.0));

    assert_eq!(reuse_routes(&mut graph, true), Err(Error::InvalidGraph));
}

#[test]
fn source_completed_routing_rejects_a_one_point_route() {
    let mut graph = graph_with_positions(2, &[[0, 1]]);
    graph.edge_routes.insert(0, vec![Point { x: 10.0, y: 5.0 }]);

    assert_eq!(reuse_routes(&mut graph, true), Err(Error::InvalidGraph));
}

#[test]
fn source_completed_routing_preserves_routes_captions_curves_and_costs() {
    let mut graph = graph_with_positions(3, &[[0, 1], [1, 2]]);
    let root = graph.root();
    let costs = RoutingCosts {
        crossing: 11.0,
        turn: 13.0,
        non_center_port: 17.0,
    };
    *graph.view_mut(root).routing_costs_mut() = costs;
    graph.view_mut(root).edge_length_cache.insert(19, 23.0);
    let edge_states = [
        (route(10.0, 20.0), "first", 20.0, Anchor::UnlockedTop, 0.1),
        (
            route(30.0, 40.0),
            "second",
            30.0,
            Anchor::OutsideBottomCenter,
            0.9,
        ),
    ];
    let before = edge_states.map(|(points, label, width, anchor, percentage)| {
        (
            points,
            Label {
                text: label.into(),
                width,
                height: 10.0,
            },
            EdgeLabelState {
                anchor: Some(anchor),
                percentage,
                fixed: false,
            },
        )
    });
    for (slot, (points, label, caption)) in before.iter().enumerate() {
        graph.edge_routes.insert(slot, points.clone());
        graph.edge_labels.insert(slot, *caption);
        graph.ordered_graph.edges[slot].label = Some(label.clone());
        graph.ordered_graph.edges[slot].is_curve = true;
    }
    let route_backing = [0, 1].map(|slot| graph.edge_routes[&slot].as_ptr());
    let label_backing = [0, 1].map(|slot| {
        graph.ordered_graph.edges[slot]
            .label
            .as_ref()
            .unwrap()
            .text
            .as_ptr()
    });

    assert_eq!(reuse_routes(&mut graph, true), Ok(true));
    for (slot, (points, label, caption)) in before.iter().enumerate() {
        let edge = &graph.ordered_graph.edges[slot];
        assert_eq!(graph.edge_routes[&slot], *points);
        assert_eq!(graph.edge_routes[&slot].as_ptr(), route_backing[slot]);
        assert_eq!(edge.label.as_ref(), Some(label));
        assert_eq!(
            edge.label.as_ref().unwrap().text.as_ptr(),
            label_backing[slot]
        );
        assert_eq!(graph.edge_labels[&slot], *caption);
        assert!(edge.is_curve);
    }
    assert_eq!(graph.view(root).routing_costs(), costs);
    assert_eq!(graph.view(root).edge_length_cache.len(), 1);
    assert_eq!(graph.view(root).edge_length_cache.get(&19), Some(23.0));
}

#[test]
fn source_routing_validates_existing_point_geometry_and_capacity() {
    let mut oversized = Vec::with_capacity(MAX_POSITIONED_ROUTE_POINTS + 1);
    oversized.extend(route(10.0, 100.0));
    for (points, expected) in [
        (route(f64::NAN, 100.0), Error::InvalidGraph),
        (oversized, Error::WorkLimit),
    ] {
        let mut graph = graph_with_positions(2, &[[0, 1]]);
        graph.edge_routes.insert(0, points);

        assert_eq!(reuse_routes(&mut graph, false), Err(expected));
    }
}
