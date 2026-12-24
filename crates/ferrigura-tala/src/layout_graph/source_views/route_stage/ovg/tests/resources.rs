// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_resource_test,ovg_cancellation_test}.go.

use std::cell::Cell;

use serde::Deserialize;
use serde_json::json;

use super::super::{
    EdgeCapacityError, OvgBuildLimits, SourceOvgBuild, SourceRouteGuard, checked_edge_capacity,
    hierarchy::RoutingHierarchy, ports::SourceOvg, post_sweep::flag_source_vertices_near_ports,
    tunnels::build_tunnels,
};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::Direction;
use crate::layout_graph::source_trees::source_fixture;
use crate::layout_graph::source_views::{
    GraphArena, HierarchyId, HierarchyView, route_stage::tree_lane::TreeVisibility,
};
use crate::limits::{CancelReason, Cancellation};
use crate::{Error, Point};

fn empty() -> GraphArena {
    source_fixture(&serde_json::from_value(json!({"nodes":[],"edges":[],"containers":[],"sequences":[],"rootHierarchy":false,"extractOnly":false})).unwrap()).unwrap()
}

fn two_tiles(target: [f64; 2], parallel: usize) -> GraphArena {
    let node = |id, [x, y]: [f64; 2]| {
        json!({
            "id": id, "parent": null, "topLeft": {"x": x, "y": y},
            "width":40, "height":40,"fixed":false,"isContainer":false,"table":false,
            "forceHierarchy":false, "active":true,"ownsGraph":true, "nears":[]
        })
    };
    let edges = (0..parallel)
        .map(|id| json!({"id":id,"from":1,"to":2,"arrows":["",""]}))
        .collect::<Vec<_>>();
    source_fixture(
        &serde_json::from_value(json!({
            "nodes":[node(1,[0.,0.]),node(2,target)],"edges":edges,
            "containers":[],"sequences":[],"rootHierarchy":false,"extractOnly":false
        }))
        .unwrap(),
    )
    .unwrap()
}

fn small() -> OvgBuildLimits {
    OvgBuildLimits {
        candidates: 100,
        nodes: 100,
        edges: 100,
        work: 10_000,
    }
}

fn axes(length: usize) -> FastHashMap<u64, f64> {
    [0.0_f64, 1.0]
        .into_iter()
        .take(length)
        .map(|value| (value.to_bits(), value))
        .collect()
}

fn status(result: Result<(), Error>, limit: &'static str) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => limit,
        Err(other) => panic!("unexpected OVG error: {other}"),
    }
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct Outcome {
    status: String,
    counters: [u64; 4],
    lengths: [usize; 2],
    polls: u32,
}

fn capture(
    status: &str,
    work: &SourceOvgBuild<'_>,
    ovg: Option<&SourceOvg>,
    polls: u32,
) -> Outcome {
    Outcome {
        status: status.into(),
        counters: work.usage(),
        lengths: ovg.map_or([0, 0], |ovg| [ovg.active.len(), ovg.edges.len()]),
        polls,
    }
}

fn cartesian(name: &str) -> Outcome {
    let mut caps = small();
    let (x, y) = match name {
        "candidates" => {
            caps.candidates = 3;
            (2, 2)
        }
        "work" => {
            caps.work = 3;
            (2, 2)
        }
        "nodes" => {
            caps.nodes = 1;
            (2, 1)
        }
        "cancel-preflight" => {
            caps.candidates = 0;
            (1, 1)
        }
        _ => panic!("unknown intersection case"),
    };
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let cancelled = Cell::new(false);
    let signal = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut work = SourceOvgBuild::new(Cancellation::Signal(&signal), caps, &stage).unwrap();
    cancelled.set(name == "cancel-preflight");
    let mut ovg = SourceOvg::new(Vec::new());
    let arena = empty();
    let resource = match name {
        "candidates" | "cancel-preflight" => "intersection candidate count",
        "work" => "work units",
        "nodes" => "node count",
        _ => unreachable!(),
    };
    let result = ovg.add_rank_intersections(
        &arena,
        arena.root(),
        axes(x),
        axes(y),
        &mut work,
        &mut stage,
    );
    work.flush(&mut stage).unwrap();
    assert_eq!(stage.used(), work.usage()[3]);
    capture(status(result, resource), &work, Some(&ovg), 0)
}

fn edge_limit() -> Outcome {
    let caps = OvgBuildLimits {
        edges: 1,
        ..small()
    };
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work = SourceOvgBuild::new(Cancellation::None, caps, &stage).unwrap();
    let mut ovg = SourceOvg::new(Vec::new());
    for x in [0.0, 10.0, 20.0] {
        ovg.add_point(Point { x, y: 0.0 }, &mut work, &mut stage)
            .unwrap();
    }
    let arena = empty();
    let result = ovg.connect_nodes(&arena, arena.root(), &mut work, &mut stage);
    assert_eq!(stage.used(), work.usage()[3]);
    capture(status(result, "edge count"), &work, Some(&ovg), 0)
}

fn full_build(max: u64, cancel_at: Option<u32>) -> Outcome {
    let mut arena = two_tiles([200., 100.], 1);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let caps = OvgBuildLimits {
        work: max,
        ..OvgBuildLimits::default()
    };
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        (Some(polls.get()) == cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = if cancel_at.is_some() {
        Cancellation::Poll(&poll)
    } else {
        Cancellation::None
    };
    let mut work = SourceOvgBuild::new(cancellation, caps, &stage).unwrap();
    let result = arena.build_source_ovg(arena.root(), &[], &mut work, &mut stage);
    assert_eq!(stage.used(), work.usage()[3]);
    let (kind, ovg) = match result {
        Ok(ovg) => ("ok", Some(ovg)),
        Err(error) => (status(Err(error), "work units"), None),
    };
    capture(kind, &work, ovg.as_ref(), polls.get())
}

const CAPACITY_CASES: [[u64; 6]; 5] = [
    [0, 6, 2, 3, 100, i32::MAX as u64],
    [0, 2_000_000_000, 1, 1, u64::MAX, i32::MAX as u64],
    [0, u64::MAX, 1, 1, u64::MAX, u64::MAX],
    [7, 1, 1, 1, 6, i32::MAX as u64],
    [3, 100, 10, 10, 14, i32::MAX as u64],
];

fn capacity(
    [existing, nodes, horizontal, vertical, limit, int]: [u64; 6],
) -> Result<usize, EdgeCapacityError> {
    checked_edge_capacity(existing, nodes, horizontal, vertical, limit, int)
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_OVG_RESOURCE_CASES from the pinned Go oracle"]
fn source_ovg_resource_operations_match_pinned_go() {
    let path = std::env::var_os("TALA_SOURCE_OVG_RESOURCE_CASES")
        .expect("set TALA_SOURCE_OVG_RESOURCE_CASES");
    #[derive(Deserialize)]
    struct Row {
        name: String,
        #[serde(flatten)]
        expected: Outcome,
    }
    let cases: Vec<Row> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let baseline = full_build(u64::MAX, None).counters[3];
    for row in cases {
        let actual = match row.name.as_str() {
            name @ ("candidates" | "work" | "nodes" | "cancel-preflight") => cartesian(name),
            "edges" => edge_limit(),
            "full" => full_build(u64::MAX, None),
            "full-work" => full_build(baseline / 3, None),
            "full-cancel" => full_build(u64::MAX, Some(row.expected.polls)),
            "derived-tunnel" => derived_tunnel(u64::MAX),
            "derived-tunnel-work" => derived_tunnel(derived_tunnel(u64::MAX).counters[3] - 1),
            name if name.starts_with("cancel-") => cancel_phase(name, row.expected.polls),
            name if name.starts_with("capacity-") => {
                let index = name[9..].parse::<usize>().unwrap();
                let (status, length) = match capacity(CAPACITY_CASES[index]) {
                    Ok(length) => ("ok", length),
                    Err(EdgeCapacityError::EdgeCount) => ("edge count", 0),
                    Err(EdgeCapacityError::EdgeCapacityOverflow) => ("edge capacity", 0),
                    Err(EdgeCapacityError::AllocationCapacity) => ("allocation capacity", 0),
                };
                Outcome {
                    status: status.into(),
                    counters: [0; 4],
                    lengths: [length, 0],
                    polls: 0,
                }
            }
            name => panic!("unknown probe case {name}"),
        };
        assert_eq!(actual, row.expected, "{}", row.name);
    }
    println!("verified Go visibility graph resource boundaries");
}

#[test]
fn source_ovg_intersection_limit_rejects_before_cartesian_work() {
    let result = cartesian("candidates");
    assert_eq!(result.status, "intersection candidate count");
    assert_eq!(result.counters, [0, 0, 0, 0]);
    assert_eq!(result.lengths, [0, 0]);
}

#[test]
fn source_ovg_required_cancellation_precedes_resource_checks() {
    let result = cartesian("cancel-preflight");
    assert_eq!(result.status, "cancelled");
    assert_eq!(result.counters, [0, 0, 0, 0]);
    assert_eq!(result.lengths, [0, 0]);
}

#[test]
fn source_ovg_work_limit_rejects_before_cartesian_work() {
    let result = cartesian("work");
    assert_eq!(result.status, "work units");
    assert_eq!(result.counters, [4, 0, 0, 0]);
    assert_eq!(result.lengths, [0, 0]);
}

#[test]
fn source_ovg_caps_actual_node_and_edge_construction() {
    let nodes = cartesian("nodes");
    let edges = edge_limit();
    assert_eq!(nodes.status, "node count");
    assert_eq!(nodes.lengths, [1, 0]);
    assert_eq!(edges.status, "edge count");
    assert_eq!(edges.lengths, [3, 1]);
}

#[test]
fn source_checked_ovg_edge_capacity_is_386_safe() {
    assert!(u64::MAX.checked_mul(2).is_none());
    assert!(u64::MAX.checked_add(1).is_none());
    assert_eq!(capacity(CAPACITY_CASES[0]), Ok(7));
    assert_eq!(
        capacity(CAPACITY_CASES[1]),
        Err(EdgeCapacityError::AllocationCapacity)
    );
    assert_eq!(
        capacity(CAPACITY_CASES[2]),
        Err(EdgeCapacityError::EdgeCapacityOverflow)
    );
}

#[test]
fn source_ovg_builder_work_limit_stops_mid_construction() {
    let baseline = full_build(u64::MAX, None);
    assert_eq!(baseline.status, "ok");
    let [candidates, nodes, _, work] = baseline.counters;
    assert!(candidates > 0 && nodes > 0 && work >= 4);
    let limited = full_build(work / 3, None);
    assert_eq!(limited.status, "work units");
    let [candidates, nodes, _, work] = limited.counters;
    assert!(candidates > 0 && nodes > 0 && work > 0);
}

#[test]
fn source_ovg_builder_cancels_after_derived_node_allocation() {
    // The pinned no-Done context cancels at its 27th Err after the fifth node.
    let result = full_build(u64::MAX, Some(27));
    assert_eq!(result.status, "cancelled");
    assert_eq!(result.counters, [0, 5, 0, 17]);
    assert_eq!(result.lengths, [0, 0]);
}

#[test]
fn source_ovg_context_constructor_cancels_before_work() {
    let mut arena = two_tiles([200., 100.], 1);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let signal = || Some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&signal);
    let result = SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), &stage)
        .and_then(|mut guard| arena.build_source_ovg(arena.root(), &[], &mut guard, &mut stage));
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(stage.used(), 0);
}

fn unmetered_pair(ovg: &mut SourceOvg, first: [f64; 2], second: [f64; 2]) -> [usize; 2] {
    [first, second].map(|[x, y]| ovg.insert_vertex(Point { x, y }))
}

fn board_node(
    id: i64,
    parent: Option<i64>,
    [x, y]: [f64; 2],
    size: f64,
    container: bool,
) -> serde_json::Value {
    json!({"id":id,"parent":parent,"topLeft":{"x":x,"y":y},"width":size,"height":size,
        "fixed":false,"isContainer":container,"table":false,"forceHierarchy":false,"active":true,"ownsGraph":true,"nears":[]})
}

fn cancel_phase(name: &str, cancel_at: u32) -> Outcome {
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        (polls.get() == cancel_at).then_some(CancelReason::Cancelled)
    };
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::new(Cancellation::Poll(&poll), OvgBuildLimits::default(), &stage).unwrap();
    let ovg = match name {
        "cancel-intersections" | "cancel-tunnel" => {
            let target = if name == "cancel-intersections" {
                [200., 100.]
            } else {
                [300., 0.]
            };
            let arena = two_tiles(target, 1);
            let view = arena.root();
            let mut ovg = SourceOvg::new(vec![0, 1]);
            let mut setup = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
            let mut background =
                SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &setup).unwrap();
            ovg.add_ports(&arena, view, &mut background, &mut setup)
                .unwrap();
            let initial = ovg.active.len();
            if name == "cancel-intersections" {
                assert!(
                    matches!(
                        ovg.add_intersections(&arena, view, &mut work, &mut stage),
                        Err(Error::Cancelled)
                    ),
                    "{name}"
                );
                assert!(ovg.active.len() > initial, "{name}");
            } else {
                assert!(
                    matches!(
                        ovg.add_tunnels(&arena, view, &mut work, &mut stage),
                        Err(Error::Cancelled)
                    ),
                    "{name}"
                );
                assert_eq!(ovg.edges.len(), 1, "{name}");
            }
            Some(ovg)
        }
        "cancel-boundary" => {
            let arena = empty();
            let mut ovg = SourceOvg::new(Vec::new());
            unmetered_pair(&mut ovg, [0., 0.], [100., 100.]);
            assert!(matches!(
                ovg.add_boundary_layers(
                    &arena,
                    arena.root(),
                    [[0., 100.], [0., 100.]],
                    &mut work,
                    &mut stage
                ),
                Err(Error::Cancelled)
            ));
            assert_eq!(ovg.active.len(), 3);
            Some(ovg)
        }
        "cancel-tunnel-range" => {
            let nodes = [
                board_node(1, None, [0., 0.], 40., false),
                board_node(2, None, [300., 0.], 40., false),
                board_node(3, None, [100., 200.], 20., false),
                board_node(4, None, [130., 200.], 20., false),
                board_node(5, None, [160., 200.], 20., false),
            ];
            let arena=source_fixture(&serde_json::from_value(json!({"nodes":nodes,
                    "edges":[{"id":0,"from":1,"to":2,"arrows":["",""]}],"containers":[],"sequences":[],"rootHierarchy":false,"extractOnly":false})).unwrap()).unwrap();
            let result =
                arena.source_ovg_tunnel_ranges(arena.root(), [0, 1], &mut work, &mut stage);
            assert!(matches!(result, Err(Error::Cancelled)));
            None
        }
        "cancel-container" => {
            let arena=source_fixture(&serde_json::from_value(json!({
                    "nodes":[board_node(1,None,[0.,0.],200.,true),board_node(2,Some(1),[10.,10.],20.,false)],
                    "edges":[],"containers":[[null,[1]],[1,[2]]],"sequences":[],"rootHierarchy":false,"extractOnly":false})).unwrap()).unwrap();
            let mut ovg = SourceOvg::new(Vec::new());
            let [first, second] = unmetered_pair(&mut ovg, [50., 50.], [100., 100.]);
            assert!(matches!(
                arena.map_source_vertices_to_containers(
                    arena.root(),
                    &mut ovg,
                    &mut work,
                    &mut stage
                ),
                Err(Error::Cancelled)
            ));
            assert_eq!(ovg.states[first].container, Some(0));
            assert_eq!(ovg.states[second].container, None);
            Some(ovg)
        }
        "cancel-near" => {
            let mut ovg = SourceOvg::new(Vec::new());
            let [port, adjacent] = unmetered_pair(&mut ovg, [20., 10.], [25., 10.]);
            ovg.add_tree_port(0, port, Direction::Right);
            ovg.vertices[port].owners[0].center = true;
            ovg.connect_charged(port, adjacent, 5.);
            assert!(matches!(
                flag_source_vertices_near_ports(&mut ovg, &mut work, &mut stage),
                Err(Error::Cancelled)
            ));
            assert!(ovg.states[adjacent].near.contains(&0));
            Some(ovg)
        }
        "cancel-hierarchy" => {
            let mut arena = two_tiles([100., 0.], 0);
            let view = arena.root();
            arena.directions_mut(view).insert(None, Direction::Left);
            arena.hierarchy_records.push(HierarchyView {
                levels: FastHashMap::from_iter([(0, 0), (1, 0)]),
                level_count: 1,
            });
            for (node, state) in arena
                .ordered_graph
                .nodes
                .iter_mut()
                .zip(&mut arena.node_state)
            {
                node.width = 100.;
                node.height = 100.;
                state.hierarchy = Some(HierarchyId(0));
            }
            let before = arena
                .node_state
                .iter()
                .map(|state| state.top_left)
                .collect::<Vec<_>>();
            assert!(matches!(
                arena.build_source_hierarchy_ovg(
                    view,
                    RoutingHierarchy::Whole(HierarchyId(0)),
                    &mut work,
                    &mut stage
                ),
                Err(Error::Cancelled)
            ));
            assert_eq!(
                arena
                    .node_state
                    .iter()
                    .map(|state| state.top_left)
                    .collect::<Vec<_>>(),
                before
            );
            None
        }
        _ => panic!("unknown cancellation part {name}"),
    };
    assert_eq!(stage.used(), work.usage()[3]);
    capture("cancelled", &work, ovg.as_ref(), polls.get())
}

fn derived_tunnel(max: u64) -> Outcome {
    let arena = two_tiles([300., 0.], 3);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work = SourceOvgBuild::new(
        Cancellation::None,
        OvgBuildLimits {
            work: max,
            ..OvgBuildLimits::default()
        },
        &stage,
    )
    .unwrap();
    let result = build_tunnels(&arena, arena.root(), &mut work, &mut stage);
    if let Ok(tunnels) = &result {
        assert!(!tunnels.is_empty());
    }
    assert_eq!(stage.used(), work.usage()[3]);
    capture(status(result.map(|_| ()), "work units"), &work, None, 0)
}

#[test]
fn source_ovg_intersections_cancel_after_first_cartesian_vertex() {
    assert_eq!(
        cancel_phase("cancel-intersections", 441).counters,
        [100, 1, 0, 643]
    );
}

#[test]
fn source_ovg_boundary_cancels_after_first_vertex() {
    assert_eq!(cancel_phase("cancel-boundary", 7).counters, [0, 1, 0, 3]);
}

#[test]
fn source_ovg_tunnels_cancel_after_first_link() {
    assert_eq!(cancel_phase("cancel-tunnel", 33).counters, [0, 2, 1, 24]);
}

#[test]
fn source_ovg_tunnel_range_cancels_in_node_sweep() {
    assert_eq!(
        cancel_phase("cancel-tunnel-range", 5).counters,
        [0, 0, 0, 2]
    );
}

#[test]
fn source_ovg_container_cancels_after_first_assignment() {
    assert_eq!(cancel_phase("cancel-container", 9).counters, [0, 0, 0, 4]);
}

#[test]
fn source_ovg_near_port_cancels_after_first_flag() {
    assert_eq!(cancel_phase("cancel-near", 7).counters, [0, 0, 0, 4]);
}

#[test]
fn source_ovg_cancellation_restores_mirrored_hierarchy() {
    assert_eq!(
        cancel_phase("cancel-hierarchy", 190).counters,
        [0, 21, 0, 185]
    );
}

#[test]
fn source_ovg_tunnel_limit_stops_after_derived_allocation() {
    let baseline = derived_tunnel(u64::MAX);
    assert_eq!(baseline.status, "ok");
    assert!(baseline.counters[1] > 0 && baseline.counters[3] >= 2);
    let limited = derived_tunnel(baseline.counters[3] - 1);
    assert_eq!(limited.status, "work units");
    assert!(limited.counters[1] > 0 && limited.counters[3] > 0);
}

#[test]
fn source_route_component_propagates_ovg_construction_cancellation() {
    let mut arena = two_tiles([200., 100.], 1);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let signal = || Some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&signal);
    let result = SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), &stage).and_then(
        |mut guard| {
            arena.route_source_component(arena.root(), &[], cancellation, &mut guard, &mut stage)
        },
    );
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(stage.used(), 0);
    assert!(arena.edge_routes.is_empty());
}
