// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_index_resource_test.go.

use std::cell::Cell;

use super::*;
use crate::layout_graph::source_views::{
    route_stage::ovg::{OvgBuildLimits, fast_geometry::NearScan},
    tests::arena,
};
use crate::limits::{CancelReason, Cancellation};

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn sparse_routing_graph(blocked: bool) -> GraphArena {
    let mut graph = arena(1002 + usize::from(blocked), &[[0, 1]]);
    for (slot, (state, body)) in graph
        .node_state
        .iter_mut()
        .zip(&mut graph.ordered_graph.nodes)
        .enumerate()
    {
        let (at, width) = match slot {
            0 => (point(0.0, 0.0), 40.0),
            1 => (point(200.0, 0.0), 40.0),
            1002 => (point(80.0, 0.0), 20.0),
            _ => (point(10000.0, ((slot - 2) * 100) as f64), 40.0),
        };
        state.top_left = Some(at);
        body.width = width;
        body.height = 40.0;
    }
    graph
}

fn standalone_limits(work: u64) -> OvgBuildLimits {
    OvgBuildLimits {
        work,
        ..OvgBuildLimits::default()
    }
}

fn indexed_ports(graph: &GraphArena, points: &[Point]) -> SourceOvg {
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
    let mut ovg = SourceOvg::new(graph.view(graph.root()).nodes.clone());
    for (owner, &point) in points.iter().enumerate() {
        let slot = ovg.add_point(point, &mut work, &mut stage).unwrap();
        ovg.ports.insert(owner, vec![slot]);
    }
    ovg
}

#[test]
fn source_ovg_sparse_proximity_index_eliminates_comparisons() {
    let graph = sparse_routing_graph(false);
    let nodes = &graph.view(graph.root()).nodes;
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::without_stage(Cancellation::None, standalone_limits(10_000)).unwrap();
    let proximity = source_proximity(&graph, nodes, &[20.0], &mut work, &mut stage).unwrap();
    let construction = work.usage()[3];
    let linear = NearScan::new(&graph, nodes);
    let mut matched = 0;
    for i in 0..1000 {
        let candidate = point(20.0, f64::from(i - 100));
        let (actual, units) = proximity_point_near(candidate.y, &proximity[0]);
        work.step_many(&mut stage, units).unwrap();
        assert_eq!(
            actual,
            linear.counted(candidate).unwrap().0,
            "{candidate:?}"
        );
        matched += usize::from(actual);
    }
    println!(
        "TALA_OVG_INDEX proximity {construction} {} {matched}",
        work.usage()[3]
    );
}

#[test]
fn source_ovg_sparse_port_index_eliminates_comparisons() {
    let candidate = point(120.0, 20.0);
    let (x, y) = point_key(candidate);
    for blocked in [false, true] {
        let graph = sparse_routing_graph(blocked);
        let nodes = &graph.view(graph.root()).nodes;
        let ovg = indexed_ports(&graph, &[point(40.0, 20.0), point(200.0, 20.0)]);
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(Cancellation::None, standalone_limits(20_000)).unwrap();
        let index = PortIndex::new(
            &ovg,
            &graph,
            Some(nodes),
            &HashSet::new(),
            &mut work,
            &mut stage,
        )
        .unwrap();
        let construction = work.usage()[3];
        let aligned = [index.columns.get(&x), index.rows.get(&y)];
        for query in 0..1000 {
            let (has_line, units) = index.unobstructed(&graph, candidate, aligned, 2);
            work.step_many(&mut stage, units).unwrap();
            assert_eq!(has_line, !blocked, "query {query}");
        }
        println!(
            "TALA_OVG_INDEX ports {} {construction} {}",
            u8::from(blocked),
            work.usage()[3]
        );
    }
}

#[test]
fn source_ovg_index_construction_charges_limits_and_polls_cancellation() {
    let graph = sparse_routing_graph(false);
    let nodes = &graph.view(graph.root()).nodes;
    let ovg = indexed_ports(&graph, &[point(20.0, 20.0)]);
    for name in ["proximity", "ports"] {
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(Cancellation::None, standalone_limits(10)).unwrap();
        let build = |work: &mut SourceOvgBuild<'_>, stage: &mut SourceRouteGuard<'_>| {
            if name == "proximity" {
                source_proximity(&graph, nodes, &[20.0], work, stage).map(drop)
            } else {
                PortIndex::new(&ovg, &graph, Some(nodes), &HashSet::new(), work, stage).map(drop)
            }
        };
        assert_eq!(build(&mut work, &mut stage), Err(Error::WorkLimit));
        assert_eq!(work.usage()[3], 10);
        println!(
            "TALA_OVG_INDEX construction {name} local {} 0",
            work.usage()[3]
        );

        let mut stage = SourceRouteGuard::new(Cancellation::None, 10).unwrap();
        let mut work =
            SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
        assert_eq!(build(&mut work, &mut stage), Err(Error::WorkLimit));
        assert!(stage.limit_refused());
        assert_eq!((work.usage()[3], stage.used()), (11, 10));
        println!(
            "TALA_OVG_INDEX construction {name} aggregate {} {}",
            work.usage()[3],
            stage.used()
        );

        // The context polls at each operation, including the two singleton
        // sort reservations when building the port index.
        let polls = Cell::new(usize::MAX);
        let remaining = if name == "proximity" { 10 } else { 12 };
        let check = || {
            if polls.get() == 0 {
                return Some(CancelReason::Cancelled);
            }
            polls.set(polls.get() - 1);
            None
        };
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(Cancellation::Poll(&check), OvgBuildLimits::default())
                .unwrap();
        polls.set(remaining);
        assert_eq!(build(&mut work, &mut stage), Err(Error::Cancelled));
        assert_eq!(work.usage()[3], 10);
        println!(
            "TALA_OVG_INDEX construction {name} cancelled {} 0",
            work.usage()[3]
        );
    }
}
