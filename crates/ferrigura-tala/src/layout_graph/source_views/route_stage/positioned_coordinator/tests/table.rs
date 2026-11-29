// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/standalone_table_ports_test.go.

use serde_json::json;

use super::*;
use crate::layout_graph::{AuthoredEdge, AuthoredObjectConstraints};

const ROW_PORTS: [Point; 2] = [Point { x: 100.0, y: 38.0 }, Point { x: 300.0, y: 88.0 }];

fn table_graph(with_fixed: bool) -> GraphArena {
    let pairs: &[[usize; 2]] = if with_fixed {
        &[[0, 1], [0, 2]]
    } else {
        &[[0, 1]]
    };
    let mut arena = arena(if with_fixed { 3 } else { 2 }, pairs);
    let objects = [
        ([0, 0], [100, 100], Some(3)),
        ([300, 0], [100, 100], Some(3)),
        ([150, 200], [40, 40], None),
    ];
    let authored: Vec<AuthoredObjectConstraints> = objects
        .into_iter()
        .take(arena.ordered_graph.nodes.len())
        .enumerate()
        .map(|(index, (top_left, size, columns))| {
            serde_json::from_value(json!({
                "id": format!("node{index}"),
                "geometry": {
                    "size": size,
                    "topLeft": top_left,
                    "sqlColumns": columns,
                    "sqlShape": columns.is_some(),
                    "textFontSize": 24,
                },
            }))
            .unwrap()
        })
        .collect();
    let mut edges: Vec<AuthoredEdge> = vec![
        serde_json::from_value(json!({
            "from": { "kind": "object", "slot": 0 },
            "to": { "kind": "object", "slot": 1 },
            "columns": [0, 2],
        }))
        .unwrap(),
    ];
    if with_fixed {
        edges.push(
            serde_json::from_value(json!({
                "from": { "kind": "object", "slot": 0 },
                "to": { "kind": "object", "slot": 2 },
                "route": [[100, 50], [120, 50], [120, 180], [170, 180], [170, 200]],
            }))
            .unwrap(),
        );
    }
    arena
        .apply_source_object_constraints(&authored, true, Cancellation::None)
        .unwrap();
    let ordered: Vec<_> = (0..edges.len()).map(Some).collect();
    assert!(
        arena
            .bind_source_authored_edges(&authored, &edges, &ordered, true, Cancellation::None,)
            .unwrap()
            .is_empty()
    );
    arena.edge_routes.insert(0, Vec::with_capacity(3));
    if let Some(fixed) = arena.edge_routes.get_mut(&1) {
        let mut original = Vec::with_capacity(fixed.len() + 3);
        original.extend_from_slice(fixed);
        *fixed = original.into();
    }
    assert_eq!(arena.source_alignment_column_ports(0), ROW_PORTS.map(Some));
    arena
}

fn observe(name: &str, arena: &GraphArena, limit: Option<u64>) {
    if std::env::var_os("TALA_SOURCE_STANDALONE_TABLE").is_none() {
        return;
    }
    let routes: Vec<_> = arena
        .view(arena.root())
        .edges
        .iter()
        .map(|&edge| {
            arena
                .port_path(edge)
                .iter()
                .map(|point| {
                    [point.x, point.y].map(|coordinate| format!("{:016x}", coordinate.to_bits()))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    println!(
        "TALA_SOURCE_STANDALONE_TABLE {}",
        json!({"name": name, "limit": limit, "routes": routes})
    );
}

fn assert_selected_ports(arena: &GraphArena) {
    let route = arena.port_path(0);
    assert!(route.len() >= 2);
    assert_eq!([route[0], route[route.len() - 1]], ROW_PORTS);
}

#[test]
fn source_standalone_table_routes_keep_row_ports_without_changing_a_fixed_route() {
    let mut arena = table_graph(true);
    let fixed = arena.edge_routes[&1].clone();
    let fixed_pointer = arena.edge_routes[&1].as_ptr();
    let fixed_capacity = arena.edge_routes[&1].capacity();
    let route_once = |arena: &mut GraphArena| {
        route(arena, &[0]).unwrap();
        assert_selected_ports(arena);
        assert_eq!(arena.edge_routes[&1], fixed);
        assert_eq!(arena.edge_routes[&1].as_ptr(), fixed_pointer);
        assert_eq!(arena.edge_routes[&1].capacity(), fixed_capacity);
    };
    route_once(&mut arena);
    observe("initial", &arena, None);
    let first = arena.edge_routes[&0].clone();
    route_once(&mut arena);
    assert_eq!(arena.edge_routes[&0], first);
    observe("repeat", &arena, None);
}

#[test]
fn source_standalone_table_cancellation_restores_the_tentative_route() {
    let mut arena = table_graph(false);
    let old = Image::capture(&arena);
    let tentative = Cell::new(false);
    let observed = Cell::new(false);
    let check = || {
        tentative.get().then(|| {
            observed.set(true);
            CancelReason::Cancelled
        })
    };
    assert_eq!(
        arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), MAX_ROUTE_STAGE_WORK),
            Cancellation::Poll(&check),
            |arena| {
                assert_selected_ports(arena);
                tentative.set(true);
            },
            trace_d2_shape_border,
        ),
        Err(Error::Cancelled),
    );
    assert!(observed.get());
    assert_eq!(Image::capture(&arena), old);
    observe("cancelled", &arena, None);
}

fn with_limit(work_limit: u64) -> Result<(), Error> {
    let mut arena = table_graph(false);
    arena.route_source_positioned_edges_with_limits(
        arena.root(),
        &[0],
        OvgBuildLimits::default(),
        work_limit,
        Cancellation::None,
    )
}

#[test]
fn source_standalone_table_routing_meets_the_exact_budget_and_rolls_back_one_unit_short() {
    let mut high = 1;
    while let Err(error) = with_limit(high) {
        assert_eq!(error, Error::WorkLimit);
        high *= 2;
        assert!(high <= 1 << 20);
    }
    let mut low = high / 2;
    while low + 1 < high {
        let mid = low + (high - low) / 2;
        match with_limit(mid) {
            Ok(()) => high = mid,
            Err(Error::WorkLimit) => low = mid,
            Err(error) => panic!("budget {mid} returned {error}"),
        }
    }
    assert_eq!(high, 44);

    let mut arena = table_graph(false);
    arena
        .route_source_positioned_edges_with_limits(
            arena.root(),
            &[0],
            OvgBuildLimits::default(),
            high,
            Cancellation::None,
        )
        .unwrap();
    assert_selected_ports(&arena);
    observe("exact-limit", &arena, Some(high));

    let mut arena = table_graph(false);
    let old = Image::capture(&arena);
    let tentative = Cell::new(false);
    let observed = Cell::new(false);
    let check = || {
        if tentative.get() {
            observed.set(true);
        }
        None
    };
    assert_eq!(
        arena.route_source_positioned_edges_observed(
            arena.root(),
            &[0],
            (OvgBuildLimits::default(), high - 1),
            Cancellation::Poll(&check),
            |arena| {
                assert_selected_ports(arena);
                tentative.set(true);
            },
            trace_d2_shape_border,
        ),
        Err(Error::WorkLimit),
    );
    assert!(observed.get());
    assert_eq!(Image::capture(&arena), old);
}
