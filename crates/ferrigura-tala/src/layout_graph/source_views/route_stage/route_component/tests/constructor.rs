// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_edge_router_test.go.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::*;
use crate::layout_graph::source_views::{ClusterId, ClusterView};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Witness {
    active: Vec<i64>,
    bodies: Vec<Body>,
    cluster: Cluster,
    costs: [f64; 3],
    edges: Vec<[i64; 2]>,
    flavor: SourceRouteFlavor,
    order: Vec<usize>,
    original: Vec<Route>,
    point_routes: Vec<Vec<usize>>,
    probes: Vec<Point>,
    routes: Vec<Route>,
    used: u64,
}

#[derive(Deserialize)]
struct Body {
    id: i64,
    position: Option<Point>,
    size: [f64; 2],
}

#[derive(Deserialize)]
struct Cluster {
    vessel: i64,
    members: Vec<i64>,
}

#[derive(Deserialize)]
struct Route {
    edge: usize,
    points: Vec<Point>,
    ports: [Point; 2],
}

impl Witness {
    fn arena(&self) -> GraphArena {
        let slots: BTreeMap<_, _> = self
            .bodies
            .iter()
            .enumerate()
            .map(|(slot, node)| (node.id, slot))
            .collect();
        let edges: Vec<_> = self
            .edges
            .iter()
            .map(|&pair| pair.map(|id| slots[&id]))
            .collect();
        let mut graph = arena(self.bodies.len(), &edges);
        let view = graph.root();
        graph.view_mut(view).nodes = self.active.iter().map(|id| slots[id]).collect();
        graph.containers_mut(view).clear();
        for (slot, body) in self.bodies.iter().enumerate() {
            let node = &mut graph.ordered_graph.nodes[slot];
            node.id = body.id;
            [node.width, node.height] = body.size;
            graph.node_state[slot].top_left = body.position;
            graph.node_state[slot].graph = self.active.contains(&body.id).then_some(view);
        }
        let vessel = slots[&self.cluster.vessel];
        let members: Vec<_> = self.cluster.members.iter().map(|id| slots[id]).collect();
        graph.node_state[vessel].is_cluster_vessel = true;
        for &member in &members {
            graph.node_state[member].cluster = Some(ClusterId(0));
        }
        graph.cluster_records.push(ClusterView {
            vessel: Some(vessel),
            nodes: members.into(),
            owner: Some(view),
            ..ClusterView::default()
        });
        graph.clusters_mut(view).insert(vessel, ClusterId(0));
        graph
    }
}

#[test]
fn source_router_constructor_preserves_flavor_costs_and_indexed_existing_history() {
    let cases: Vec<Witness> =
        serde_json::from_str(include_str!("router-constructor.json")).unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let arena = case.arena();
        let view = arena.root();
        let mut ovg = SourceOvg::new(Vec::new());
        let mut route_guard = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut ovg_work =
            SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
        let slots: Vec<_> = case
            .probes
            .iter()
            .map(|&point| {
                ovg.add_point(point, &mut ovg_work, &mut route_guard)
                    .unwrap()
            })
            .collect();
        let existing: Vec<_> = case
            .original
            .iter()
            .map(|route| {
                let vertices = route
                    .points
                    .iter()
                    .map(|&point| {
                        slots
                            .iter()
                            .copied()
                            .find(|&slot| ovg.vertices[slot].point == point)
                    })
                    .collect();
                assert_eq!(route.points.len(), 1);
                RoutedPath::from_history(route.edge, route.points.clone(), vertices, route.ports)
                    .unwrap()
            })
            .collect();
        let mut search = SearchWork::new(MAX_ROUTE_SEARCH_WORK, Cancellation::None, None).unwrap();
        let grid = OnceCell::new();
        let costs = RoutingCosts {
            crossing: arena.source_crossing_cost(view),
            turn: arena.source_turn_cost(view),
            non_center_port: arena.source_non_center_port_cost(view),
        };
        let router = ComponentRouter {
            view,
            ovg: &ovg,
            costs,
            consider_node_labels: false,
        };
        let (ordered, history) = prepare_router(
            &arena,
            router.view,
            router.ovg,
            case.flavor,
            &existing,
            &arena.view(view).edges,
            &grid,
            &mut search,
        )
        .unwrap();
        assert!(std::ptr::eq(history.ovg, router.ovg));
        assert_eq!(ordered, case.order, "{:?}", case.flavor);
        assert_eq!(
            [
                router.costs.turn,
                router.costs.crossing,
                router.costs.non_center_port
            ]
            .map(f64::to_bits),
            case.costs.map(f64::to_bits),
            "{:?}",
            case.flavor
        );
        assert_eq!(search.used(), case.used, "{:?}", case.flavor);
        assert_eq!(history.routes.len(), case.routes.len());
        for ((actual, old), expected) in history.routes.iter().zip(&existing).zip(&case.routes) {
            assert_ne!(actual.points.as_ptr(), old.points.as_ptr());
            assert_eq!(actual.edge, expected.edge);
            assert_eq!(actual.points, expected.points);
            assert_eq!(actual.ports, expected.ports);
        }
        for (vertex, want) in slots.into_iter().zip(case.point_routes) {
            assert_eq!(history.routes_at(vertex), want);
        }
    }
}
