// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{
    OvgBuildLimits, SourceOvgBuild, SourceRouteGuard, ports::SourceOvg, source_ovg_distance,
};
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::route_stage::tree_lane::TreeVisibility;
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::PortOwner;
use crate::{Error, Point};

#[derive(Deserialize)]
struct Fixture {
    graph: TreePreprocessInput,
    invisible: Vec<usize>,
    inside: Vec<usize>,
    vertices: Vec<VertexInput>,
    ports: Vec<(usize, Vec<usize>)>,
    existing: Vec<[usize; 2]>,
    attempts: Vec<Attempt>,
}

#[derive(Deserialize)]
struct VertexInput {
    xy: [String; 2],
    owners: Vec<(usize, u8, bool)>,
    center: bool,
    tunnel: bool,
}

#[derive(Clone, Copy, Deserialize)]
struct Attempt {
    work: u64,
    edges: u64,
    stage: Option<u64>,
    poll: Option<u64>,
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    edges: Vec<([usize; 2], String)>,
    adjacency: Vec<Vec<usize>>,
    horizontal: BTreeMap<String, Vec<usize>>,
    vertical: BTreeMap<String, Vec<usize>>,
    work: [u64; 4],
    stage: Option<[u64; 2]>,
}

fn observe(fixture: &Fixture, attempt: Attempt) -> Observation {
    let mut arena = source_fixture(&fixture.graph).unwrap();
    for &slot in &fixture.invisible {
        arena.node_state[slot].invisible = true;
    }
    let mut ovg = SourceOvg::new(fixture.inside.clone());
    for vertex in &fixture.vertices {
        let [x, y] = vertex
            .xy
            .each_ref()
            .map(|coordinate| f64::from_bits(u64::from_str_radix(coordinate, 16).unwrap()));
        let slot = ovg.insert_vertex(Point { x, y });
        ovg.states[slot].center = vertex.center;
        ovg.states[slot].tunnel = vertex.tunnel;
        ovg.vertices[slot].owners = vertex
            .owners
            .iter()
            .map(|&(node, sides, center)| PortOwner {
                node,
                sides,
                center,
            })
            .collect();
    }
    ovg.ports.extend(fixture.ports.iter().cloned());
    for &[from, to] in &fixture.existing {
        let distance = source_ovg_distance(ovg.point(from), ovg.point(to));
        ovg.connect_charged(from, to, distance);
    }

    let checks = Cell::new(0);
    let poll = || {
        let count = checks.get() + 1;
        checks.set(count);
        (count >= attempt.poll.unwrap()).then_some(CancelReason::Cancelled)
    };
    let signal = || None;
    let cancellation = if attempt.poll.is_some() {
        Cancellation::Poll(&poll)
    } else {
        Cancellation::Signal(&signal)
    };
    let mut stage =
        SourceRouteGuard::new(Cancellation::None, attempt.stage.unwrap_or(u64::MAX)).unwrap();
    let mut work = SourceOvgBuild::new(
        cancellation,
        OvgBuildLimits {
            work: attempt.work,
            edges: attempt.edges,
            ..Default::default()
        },
        &stage,
    )
    .unwrap();
    let result = ovg.connect_nodes(&arena, arena.root(), &mut work, &mut stage);
    let status = match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(error) => panic!("{error:?}"),
    };
    let stage_work = attempt
        .stage
        .map(|_| [stage.used(), work.pending_stage_work]);
    // Zero is the canonical Rust map key for both signed zeros.
    let index = |row: crate::fast_hash::FastHashMap<u64, Vec<usize>>| -> BTreeMap<_, _> {
        row.into_iter()
            .map(|(key, edges)| (format!("{key:016x}"), edges))
            .collect()
    };
    Observation {
        status,
        edges: ovg
            .edges
            .into_iter()
            .map(|edge| (edge.ends, format!("{:016x}", edge.distance.to_bits())))
            .collect(),
        adjacency: ovg
            .states
            .into_iter()
            .map(|state| state.adjacency)
            .collect(),
        horizontal: index(ovg.horizontal),
        vertical: index(ovg.vertical),
        work: work.usage(),
        stage: stage_work,
    }
}

#[test]
#[ignore = "parity: needs TALA_SOURCE_OVG_SWEEP_INPUTS from the pinned Go oracle"]
fn source_ovg_connection_sweep_matches_pinned_go() {
    let path =
        std::env::var_os("TALA_SOURCE_OVG_SWEEP_INPUTS").expect("set TALA_SOURCE_OVG_SWEEP_INPUTS");
    let fixtures = serde_json::from_slice::<Vec<Fixture>>(&std::fs::read(path).unwrap()).unwrap();
    for fixture in fixtures {
        let attempts: Vec<_> = fixture
            .attempts
            .iter()
            .map(|&attempt| observe(&fixture, attempt))
            .collect();
        println!(
            "TALA_SOURCE_OVG_SWEEP {}",
            serde_json::to_string(&attempts).unwrap()
        );
    }
}

fn empty_fixture(vertices: Vec<VertexInput>, attempts: Vec<Attempt>) -> Fixture {
    let graph: Value = json!({
        "nodes": [], "edges": [], "containers": [], "sequences": [],
        "rootHierarchy": false, "extractOnly": false
    });
    Fixture {
        graph: serde_json::from_value(graph).unwrap(),
        invisible: Vec::new(),
        inside: Vec::new(),
        vertices,
        ports: Vec::new(),
        existing: Vec::new(),
        attempts,
    }
}

fn point(x: f64, y: f64) -> VertexInput {
    VertexInput {
        xy: [x, y].map(|coordinate| format!("{:016x}", coordinate.to_bits())),
        owners: Vec::new(),
        center: false,
        tunnel: false,
    }
}

#[test]
fn source_ovg_connection_sweep_cancels_after_first_link() {
    // Poll 18 is the first Go Err observation after its first connection,
    // including the constructor poll. Confirmed by the direct Go mutation witness.
    let attempt = Attempt {
        work: u64::MAX,
        edges: 10,
        stage: None,
        poll: Some(18),
    };
    let fixture = empty_fixture(
        vec![point(0.0, 0.0), point(10.0, 0.0), point(20.0, 0.0)],
        vec![attempt],
    );
    let result = observe(&fixture, attempt);
    assert_eq!(result.status, "cancelled");
    assert_eq!(
        result.edges,
        [([0, 1], format!("{:016x}", 10.0_f64.to_bits()))]
    );
    assert_eq!(result.adjacency, [vec![0], vec![0], vec![]]);
}

#[test]
fn source_ovg_connect_indexes_each_link_in_its_both_endpoint_rows() {
    let mut ovg = SourceOvg::new(Vec::new());
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut work =
        SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage).unwrap();
    let a = ovg
        .add_point(Point { x: 1.0, y: 2.0 }, &mut work, &mut stage)
        .unwrap();
    let b = ovg
        .add_point(Point { x: 5.0, y: 10.0 }, &mut work, &mut stage)
        .unwrap();
    ovg.connect_charged(a, b, source_ovg_distance(ovg.point(a), ovg.point(b)));
    assert_eq!(ovg.edges.len(), 1);
    assert_eq!(ovg.states[a].adjacency, [0]);
    assert_eq!(ovg.states[b].adjacency, [0]);
    assert_eq!(ovg.edges[0].ends, [a, b]);
    assert!(ovg.vertical.is_empty());
    assert!(ovg.horizontal.is_empty());

    let same = ovg
        .add_point(Point { x: 1.0, y: 2.0 }, &mut work, &mut stage)
        .unwrap();
    assert_eq!(same, a);
    let c = ovg
        .add_point(Point { x: 1.0, y: 10.0 }, &mut work, &mut stage)
        .unwrap();
    ovg.connect_charged(same, c, source_ovg_distance(ovg.point(same), ovg.point(c)));
    assert_eq!(ovg.vertical.len(), 1);
    assert_eq!(ovg.vertical[&1.0_f64.to_bits()], [1]);
    assert!(ovg.horizontal.is_empty());

    let same = ovg
        .add_point(Point { x: 1.0, y: 2.0 }, &mut work, &mut stage)
        .unwrap();
    assert_eq!(same, a);
    let d = ovg
        .add_point(Point { x: 10.0, y: 2.0 }, &mut work, &mut stage)
        .unwrap();
    ovg.connect_charged(same, d, source_ovg_distance(ovg.point(same), ovg.point(d)));
    assert_eq!(ovg.vertical.len(), 1);
    assert_eq!(ovg.horizontal.len(), 1);
    assert_eq!(ovg.horizontal[&2.0_f64.to_bits()], [2]);
}
