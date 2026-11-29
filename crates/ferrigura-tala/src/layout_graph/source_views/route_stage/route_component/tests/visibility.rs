// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_test.go.

use super::*;
use crate::node_shape::D2ShapeKind;

fn positioned_bodies(
    rows: &[(i64, [f64; 4], Option<usize>, &str)],
    edges: &[[usize; 2]],
) -> GraphArena {
    let mut graph = arena(rows.len(), edges);
    let root = graph.root();
    graph.containers_mut(root).clear();
    for (slot, &(id, [x, y, width, height], parent, shape)) in rows.iter().enumerate() {
        let body = &mut graph.ordered_graph.nodes[slot];
        body.id = id;
        body.width = width;
        body.height = height;
        body.parent = parent;
        let state = &mut graph.node_state[slot];
        state.top_left = Some(Point { x, y });
        state.source_shape = D2ShapeKind::from_type_name(shape);
        graph
            .containers_mut(root)
            .entry(parent)
            .or_default()
            .push(slot);
        if let Some(parent) = parent {
            graph.node_state[parent].is_container = true;
        }
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
    }
    graph
}

fn search_initial_ovg_edge(
    graph: &mut GraphArena,
    edge: usize,
    flavor: SourceRouteFlavor,
    name: &str,
) -> (Vec<Point>, f64) {
    let view = graph.root();
    let cancellation = Cancellation::None;
    let mut stage = SourceRouteGuard::new(cancellation, u64::MAX).unwrap();
    let mut work = SourceOvgBuild::without_stage(cancellation, OvgBuildLimits::default()).unwrap();
    let ovg = graph
        .build_source_ovg(view, &[], &mut work, &mut stage)
        .unwrap();
    let costs = RoutingCosts {
        crossing: graph.source_crossing_cost(view),
        turn: graph.source_turn_cost(view),
        non_center_port: graph.source_non_center_port_cost(view),
    };
    let grid = OnceCell::new();
    let mut search = SearchWork::new(MAX_ROUTE_SEARCH_WORK, cancellation, None).unwrap();
    let (_, mut history) = prepare_router(
        graph,
        view,
        &ovg,
        flavor,
        &[],
        &graph.view(view).edges,
        &grid,
        &mut search,
    )
    .unwrap();
    let router = ComponentRouter {
        view,
        ovg: &ovg,
        costs,
        consider_node_labels: true,
    };
    let (route, cost) = router
        .generate_edge(
            graph,
            edge,
            &mut WeightedState::default(),
            &mut history,
            &mut search,
        )
        .unwrap();
    assert!(
        route.vertices.iter().all(Option::is_some),
        "search must traverse the visibility graph"
    );
    let path = route
        .points
        .iter()
        .map(|point| format!("{:016x},{:016x}", point.x.to_bits(), point.y.to_bits()))
        .collect::<Vec<_>>()
        .join(";");
    println!("TALA_OVG_STORAGE {name} {:016x} {path}", cost.to_bits());
    (route.points, cost)
}

#[test]
fn source_ovg_build_keeps_shaped_container_exit_routable() {
    let mut graph = positioned_bodies(
        &[
            (8, [2091.0, 1622.0, 602.0, 490.0], None, "Step"),
            (9, [2311.0, 1840.0, 57.0, 61.0], Some(0), "Page"),
            (10, [2166.0, 1978.0, 57.0, 57.0], Some(0), "Page"),
            (11, [2567.0, 1978.0, 51.0, 53.0], Some(0), "Square"),
            (12, [2311.0, 1697.0, 59.0, 63.0], Some(0), "Step"),
            (13, [2448.0, 1840.0, 51.0, 64.0], Some(0), "Square"),
            (14, [2437.0, 1978.0, 50.0, 59.0], Some(0), "Cloud"),
            (15, [2450.0, 1697.0, 57.0, 57.0], Some(0), "Page"),
            (16, [2166.0, 1842.0, 61.0, 56.0], Some(0), "StoredData"),
            (17, [2303.0, 1978.0, 54.0, 59.0], Some(0), "Document"),
            (18, [2166.0, 1697.0, 65.0, 65.0], Some(0), "Circle"),
            (19, [3000.0, 1622.0, 602.0, 490.0], None, "Step"),
            (20, [2800.0, 1622.0, 100.0, 490.0], None, "Step"),
        ],
        &[[1, 11]],
    );
    graph.containers_mut(graph.root()).remove(&None);
    let (route, _) = search_initial_ovg_edge(
        &mut graph,
        0,
        SourceRouteFlavor::LongestToShortest,
        "shape_route",
    );
    assert!(!route.is_empty());
}

#[test]
fn source_ovg_corner_nodes_enable_route_across_deep_containers() {
    const PADDING: f64 = 60.0;
    let mut nodes = Vec::new();
    for group in 0..3 {
        let offset = f64::from(group) * 450.0;
        let root = nodes.len();
        for (level, [width, height]) in
            [[400.0, 450.0], [300.0, 300.0], [200.0, 200.0], [70.0, 70.0]]
                .into_iter()
                .enumerate()
        {
            let padding = PADDING * level as f64;
            nodes.push((
                i64::from(group * 10) + level as i64,
                [offset + padding, padding, width, height],
                (level > 0).then(|| root + level - 1),
                "Square",
            ));
        }
    }
    let mut graph = positioned_bodies(&nodes, &[[3, 7], [3, 11], [7, 11]]);
    let edges = &graph.ordered_graph.edges;
    assert_eq!(edges.len(), 3);
    assert_eq!([edges[1].from, edges[1].to], [3, 11]);
    let (route, distance) =
        search_initial_ovg_edge(&mut graph, 1, SourceRouteFlavor::Default, "corners_route");
    assert!(distance > 0.0);
    assert!(!route.is_empty());
}
