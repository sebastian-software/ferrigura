// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_cancellation,ovg_resource}_test.go.

use crate::NodeGeometry;
use crate::ovg_seed::{
    LinkedVisibility, RankedVisibility, TunnelScope, TunnelVisibility, boundary,
    grouped_visibility, links, point_key, ports_in_order, ranked::ranked_visibility_seed, tunnels,
};

use super::*;

const CANCELLED: IndexError = IndexError::Cancelled(CancelReason::Cancelled);

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct Receipt {
    name: String,
    used: u64,
    nodes: u64,
    edges: u64,
    points: usize,
    links: usize,
}

fn record(name: &str, guard: &IndexWork, points: usize, links: usize) -> Receipt {
    Receipt {
        name: name.into(),
        used: guard.used,
        nodes: guard.nodes,
        edges: guard.edges,
        points,
        links,
    }
}

fn observing(observe: &dyn Fn(u64, u64, u64) -> bool) -> IndexWork<'_> {
    IndexWork {
        observe: Some(observe),
        ..IndexWork::default()
    }
}

fn graph(points: &[Point]) -> LinkedVisibility {
    LinkedVisibility {
        vertices: points
            .iter()
            .map(|&point| Vertex {
                point,
                owners: Vec::new(),
            })
            .collect(),
        ports_by_node: Vec::new(),
        centers_by_node: Vec::new(),
        links: Vec::new(),
        tunnel_link_count: 0,
        near_port_owners: Vec::new(),
    }
}

fn pair(target_x: f64, target_y: f64) -> [NodeGeometry; 2] {
    [p(0.0, 0.0), p(target_x, target_y)].map(|p| NodeGeometry {
        id: String::new(),
        x: p.x,
        y: p.y,
        width: 40.0,
        height: 40.0,
    })
}

#[test]
fn visibility_defaults_match_pinned_caps_and_accept_the_exact_work_limit() {
    let mut guard = IndexWork::default();
    assert_eq!(
        (
            guard.candidate_limit,
            guard.node_limit,
            guard.edge_limit,
            guard.limit
        ),
        (1_000_000, 200_000, 500_000, 250_000_000)
    );
    guard.add(guard.limit).unwrap();
    assert_eq!(
        guard.step(),
        Err(IndexError::Work {
            requested: 250_000_001,
            limit: 250_000_000
        })
    );
    assert_eq!(guard.used, guard.limit);
}

fn node_limit() -> Receipt {
    let mut seed = seed(&[]);
    let mut guard = IndexWork {
        node_limit: 1,
        ..IndexWork::default()
    };
    let xs = HashSet::from([key(0.0), key(1.0)]);
    let ys = HashSet::from([key(0.0)]);
    assert_eq!(
        add_intersections_on_axes(&mut seed, scope(&[], None), xs, ys, &mut guard),
        Err(IndexError::Nodes {
            requested: 2,
            limit: 1
        }),
    );
    assert_eq!(seed.vertices.len(), 1);
    assert_eq!(seed.vertices[0].point, p(0.0, 0.0));
    record("intersection-node-limit", &guard, seed.vertices.len(), 0)
}

fn boundary_sweep(cancel: bool) -> Receipt {
    let mut seed = seed(&[]);
    for point in [p(0.0, 0.0), p(100.0, 100.0)] {
        seed.vertices.push(Vertex {
            point,
            owners: Vec::new(),
        });
    }
    let mut occupied = HashSet::from([point_key(p(0.0, 0.0)), point_key(p(100.0, 100.0))]);
    let stop = |_, nodes, _| nodes > 0;
    let mut guard = if cancel {
        observing(&stop)
    } else {
        IndexWork::default()
    };
    let result = boundary::extend_layers(
        &mut seed,
        &[],
        &body(0.0, 0.0, 100.0, 100.0),
        &mut occupied,
        &mut guard,
    );
    if cancel {
        assert_eq!(result, Err(CANCELLED));
        assert_eq!(seed.vertices.len(), 3);
        assert_eq!(seed.vertices[2].point, p(-20.0, 0.0));
    } else {
        result.unwrap();
        assert_eq!(seed.vertices.len(), 14);
    }
    record(
        if cancel {
            "boundary-cancel"
        } else {
            "boundary"
        },
        &guard,
        seed.vertices.len(),
        0,
    )
}

fn link_sweep(cancel: bool) -> Receipt {
    let mut graph = graph(&[p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0)]);
    let stop = |_, _, edges| edges > 0;
    let mut guard = if cancel {
        observing(&stop)
    } else {
        IndexWork {
            edge_limit: 1,
            ..IndexWork::default()
        }
    };
    assert_eq!(
        links::connect_adjacent(&mut graph, &[], None, &mut guard),
        if cancel {
            Err(CANCELLED)
        } else {
            Err(IndexError::Edges {
                requested: 2,
                limit: 1,
            })
        },
    );
    assert_eq!(graph.links, [[0, 1]]);
    record(
        if cancel {
            "connect-cancel"
        } else {
            "connect-edge-limit"
        },
        &guard,
        graph.vertices.len(),
        graph.links.len(),
    )
}

#[test]
fn storage_limits_stop_actual_intersection_and_link_allocations() {
    assert_eq!(node_limit().used, 14);
    assert_eq!(link_sweep(false).used, 15);
}

#[test]
fn boundary_sweep_cancels_immediately_after_first_derived_point() {
    assert_eq!(boundary_sweep(true).used, 3);
}

#[test]
fn link_sweep_cancels_after_first_connection() {
    assert_eq!(link_sweep(true).used, 13);
}

#[test]
fn checked_link_capacity_respects_signed_32_bit_allocation_limits() {
    assert!(u64::MAX.checked_mul(2).is_none());
    assert!(u64::MAX.checked_add(1).is_none());
    let int_limit = i32::MAX as u64;
    assert_eq!(checked_edge_capacity(0, 6, 2, 3, 100, int_limit), Ok(7));
    assert_eq!(
        checked_edge_capacity(0, 2_000_000_000, 1, 1, u64::MAX, int_limit),
        Err(IndexError::AllocationCapacity {
            requested: 3_999_999_998,
            limit: int_limit
        }),
    );
    assert_eq!(
        checked_edge_capacity(0, u64::MAX, 1, 1, u64::MAX, u64::MAX),
        Err(IndexError::EdgeCapacity),
    );
}

fn derived_tunnels() -> [Receipt; 2] {
    let bounds = [body(0.0, 0.0, 40.0, 40.0), body(300.0, 0.0, 40.0, 40.0)];
    let mut guard = IndexWork::default();
    let input = [[0, 1]; 3];
    let tunnels =
        tunnels::prepare_tunnels(&bounds, &input, TunnelScope::default(), &mut guard).unwrap();
    assert_eq!(tunnels.len(), 1);
    assert_eq!(guard.nodes, 2);
    let first = record("tunnel-derived", &guard, 0, tunnels.len());
    let mut limited = IndexWork::new(guard.used - 1, None, Cancellation::None);
    assert!(matches!(
        tunnels::prepare_tunnels(&bounds, &input, TunnelScope::default(), &mut limited),
        Err(IndexError::Work {
            requested: 22,
            limit: 21
        }),
    ));
    assert_eq!(limited.nodes, 2);
    assert_eq!(limited.used, 21);
    [first, record("tunnel-derived-work-limit", &limited, 0, 0)]
}

#[test]
fn tunnel_work_refuses_after_real_derived_endpoint_reservations() {
    assert_eq!(derived_tunnels()[0].used, 22);
}

fn tunnel_connection() -> Receipt {
    let nodes = pair(300.0, 0.0);
    let bounds: Vec<_> = nodes
        .iter()
        .map(|node| Bounds::try_from(node).unwrap())
        .collect();
    let seed = ports_in_order(&nodes, 0..2, None, &mut IndexWork::default()).unwrap();
    let stop = |_, _, edges| edges > 0;
    let mut guard = observing(&stop);
    let prepared =
        tunnels::prepare_tunnels(&bounds, &[[0, 1]], TunnelScope::default(), &mut guard).unwrap();
    let mut tunnel_graph = TunnelVisibility {
        vertices: seed.vertices,
        ports_by_node: seed.ports_by_node,
        tunnel_links: Vec::new(),
    };
    assert_eq!(
        tunnels::apply_tunnels(&mut tunnel_graph, &prepared, &mut guard),
        Err(CANCELLED)
    );
    assert_eq!(tunnel_graph.tunnel_links.len(), 1);
    let [from, to] = tunnel_graph.tunnel_links[0].map(|slot| tunnel_graph.vertices[slot].point);
    assert_eq!([from, to], [p(40.0, 20.0), p(300.0, 20.0)]);
    record(
        "tunnel-connect-cancel",
        &guard,
        tunnel_graph.vertices.len(),
        tunnel_graph.tunnel_links.len(),
    )
}

#[test]
fn tunnel_sweep_cancels_after_first_canonical_connection() {
    assert_eq!(tunnel_connection().used, 24);
}

fn tunnel_range_cancel() -> Receipt {
    let mut bounds = vec![body(0.0, 0.0, 40.0, 40.0), body(300.0, 0.0, 40.0, 40.0)];
    for index in 0..3 {
        bounds.push(body(100.0 + f64::from(index * 30), 200.0, 20.0, 20.0));
    }
    let checks = Cell::new(0);
    let stop = || {
        let check = checks.get();
        checks.set(check + 1);
        (check == 4).then_some(CancelReason::Cancelled)
    };
    let mut guard = IndexWork::new(MAX_WORK, None, Cancellation::Poll(&stop));
    guard.check().unwrap(); // the source constructor's initial poll
    assert!(matches!(
        tunnels::tunnel_ranges_guarded(&bounds, [0, 1], TunnelScope::default(), 40.0, &mut guard),
        Err(CANCELLED),
    ));
    record("tunnel-range-cancel", &guard, 0, 0)
}

#[test]
fn tunnel_range_cancellation_stops_before_the_first_obstacle_visit() {
    assert_eq!(tunnel_range_cancel().used, 2);
}

fn near_port_cancel() -> Receipt {
    let mut graph = graph(&[p(20.0, 10.0), p(25.0, 10.0)]);
    graph.vertices[0].owners.push(PortOwner {
        node: 0,
        sides: 8,
        center: true,
    });
    graph.ports_by_node = vec![vec![0]];
    graph.links.push([0, 1]);
    let mut owners = vec![Vec::new(); 2];
    let stop = |used, _, _| used >= 4;
    let mut guard = observing(&stop);
    assert_eq!(
        links::flag_near_ports(&graph, &mut owners, &mut guard),
        Err(CANCELLED)
    );
    assert_eq!(owners, [vec![], vec![0]]);
    record(
        "near-ports-cancel",
        &guard,
        graph.vertices.len(),
        graph.links.len(),
    )
}

#[test]
fn near_port_bfs_cancels_after_recording_the_first_near_vertex() {
    assert_eq!(near_port_cancel().used, 4);
}

fn build(guard: &mut IndexWork) -> Result<LinkedVisibility, Error> {
    grouped_visibility(
        &pair(200.0, 100.0),
        &[[0, 1]],
        0,
        &[],
        &[],
        (None, None),
        guard,
    )
    .map(|(graph, _)| graph)
}

#[test]
fn cancelled_visibility_constructor_leaves_inventory_and_work_unallocated() {
    let stop = || Some(CancelReason::Cancelled);
    let mut guard = IndexWork::new(MAX_WORK, None, Cancellation::Signal(&stop));
    assert!(matches!(build(&mut guard), Err(Error::Cancelled)));
    assert_eq!(
        (guard.nodes, guard.edges, guard.candidates, guard.used),
        (0, 0, 0, 0)
    );
}

#[test]
fn full_visibility_builder_enforces_work_after_constructing_ports_and_candidates() {
    let mut baseline = IndexWork::default();
    let _ = build(&mut baseline).unwrap();
    assert!(baseline.nodes > 0 && baseline.candidates > 0 && baseline.used >= 4);
    let mut guard = IndexWork::new(baseline.used / 3, None, Cancellation::None);
    assert!(matches!(build(&mut guard), Err(Error::WorkLimit)));
    assert!(guard.nodes > 0 && guard.candidates > 0 && guard.used > 0);
}

#[test]
fn full_visibility_builder_cancels_after_derived_port_storage() {
    let stop = |_, nodes, _| nodes >= 5;
    let mut guard = observing(&stop);
    assert!(matches!(build(&mut guard), Err(Error::Cancelled)));
    assert_eq!(guard.nodes, 5);
    assert!(guard.used > 0);
}

#[test]
fn ranked_visibility_observes_the_same_work_budget_during_real_construction() {
    let nodes = [0.0, 160.0].map(|y| NodeGeometry {
        id: String::new(),
        x: 0.0,
        y,
        width: 80.0,
        height: 60.0,
    });
    let build = |work: &mut IndexWork| {
        ranked_visibility_seed(
            &nodes,
            RankedVisibility {
                ids: &[1, 2],
                levels: &[Some(0), Some(1)],
                direction: Some("TB"),
                containers: &[false; 2],
                edges: &[[0, 1]],
            },
            work,
        )
    };
    let mut baseline = IndexWork::default();
    let _ = build(&mut baseline).unwrap();
    assert!(baseline.nodes > 0 && baseline.used >= 4);
    let mut guard = IndexWork::new(baseline.used / 2, None, Cancellation::None);
    assert!(matches!(build(&mut guard), Err(Error::WorkLimit)));
    assert!(guard.nodes > 0 && guard.used > 0);
}

#[test]
fn matches_pinned_go_later_phase_work_and_storage_counters() {
    let [prepared, limited] = derived_tunnels();
    let reports = [
        node_limit(),
        boundary_sweep(false),
        boundary_sweep(true),
        link_sweep(false),
        link_sweep(true),
        prepared,
        limited,
        tunnel_connection(),
        tunnel_range_cancel(),
        near_port_cancel(),
    ];
    assert_eq!(
        reports
            .iter()
            .map(|entry| (
                entry.used,
                entry.nodes,
                entry.edges,
                entry.points,
                entry.links
            ))
            .collect::<Vec<_>>(),
        [
            (14, 1, 0, 1, 0),
            (29, 12, 0, 14, 0),
            (3, 1, 0, 3, 0),
            (15, 0, 1, 3, 1),
            (13, 0, 1, 3, 1),
            (22, 2, 0, 0, 1),
            (21, 2, 0, 0, 0),
            (24, 2, 1, 24, 1),
            (2, 0, 0, 0, 0),
            (4, 0, 0, 2, 1)
        ]
    );
    if let Some(oracle) = std::env::var_os("TALA_TEST_OVG_LATER_RESOURCES") {
        let expected: Vec<Receipt> =
            serde_json::from_slice(&std::fs::read(oracle).unwrap()).unwrap();
        assert_eq!(reports.as_slice(), expected.as_slice());
    }
}

#[test]
fn intersections_cancel_after_first_derived_point() {
    let nodes = pair(200.0, 100.0);
    let bounds: Vec<_> = nodes
        .iter()
        .map(|node| Bounds::try_from(node).unwrap())
        .collect();
    let mut seed = ports_in_order(&nodes, 0..2, None, &mut IndexWork::default()).unwrap();
    let initial = seed.vertices.len();
    let stop = |_, nodes, _| nodes > 0;
    let mut guard = observing(&stop);
    assert_eq!(
        crate::ovg_seed::add_intersections(&mut seed, scope(&bounds, None), &mut guard),
        Err(CANCELLED),
    );
    assert_eq!(seed.vertices.len(), initial + 1);
}

#[test]
fn existing_edges_are_capped_before_building_sweep_storage() {
    let mut graph = graph(&[p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0)]);
    graph.links = vec![[0, 1], [1, 2]];
    let mut guard = IndexWork {
        edge_limit: 1,
        ..IndexWork::default()
    };
    assert_eq!(
        links::connect_adjacent(&mut graph, &[], None, &mut guard),
        Err(IndexError::Edges {
            requested: 2,
            limit: 1
        })
    );
    assert_eq!(guard.used, 0);
    assert_eq!(graph.links, [[0, 1], [1, 2]]);
}

#[test]
fn malformed_tunnel_inventory_is_rejected_before_link_mutations() {
    let seed = TunnelVisibility {
        vertices: Vec::new(),
        ports_by_node: Vec::new(),
        tunnel_links: vec![[0, 99]],
    };
    let mut guard = IndexWork::default();
    assert!(matches!(
        links::connect(seed, &[], &[], &mut guard),
        Err(IndexError::InvalidGeometry)
    ));
    assert_eq!((guard.used, guard.nodes, guard.edges), (0, 0, 0));
}

#[test]
fn counted_steps_and_individual_charges_stop_at_the_same_unit() {
    let mut random = GoRand::new(7);
    for _ in 0..200 {
        let local = random.int31n(3000) as u64;
        let initial = random.int31n(3000);
        let mut batched_left = initial;
        let mut direct_left = initial;
        for amount in 0..10 {
            let count = random.int31n(400) as u64 + amount;
            let run = |left, batched| {
                let mut guard = IndexWork::new(local, Some(left), Cancellation::None);
                let result = if batched {
                    guard.steps(count)
                } else {
                    (0..count).try_for_each(|_| guard.step())
                };
                (result, guard.used)
            };
            let batched = run(&mut batched_left, true);
            let direct = run(&mut direct_left, false);
            assert_eq!(batched, direct);
            assert_eq!(batched_left, direct_left);
            if batched.0.is_err() {
                break;
            }
        }
    }
}
