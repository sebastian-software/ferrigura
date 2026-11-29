// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/cluster_optimization_atomicity_test.go.

use std::cell::Cell;

use super::super::super::{ClusterView, RoutingCosts, SourceEdgeAbduction, tests::arena};
use super::*;
use crate::layout_graph::source_views::{
    compaction::CompactionAxis, gap_normalization::GapDirection, gap_normalization::GapReduction,
};
use crate::limits::CancelReason;

const SENTINEL: u64 = 0xc1_a57e;
const PANIC_MARKER: u64 = 0xa720_50c5_777e;

#[derive(Clone, Copy, Default, PartialEq)]
enum StopAt {
    #[default]
    Never,
    FirstScoreAfterFlip,
    LaterDesired,
    CachedScore,
}

thread_local! {
    static STOP: Cell<(StopAt, bool)> = const { Cell::new((StopAt::Never, false)) };
}

fn mark(condition: StopAt) {
    STOP.with(|stop| {
        let (wanted, prior) = stop.get();
        stop.set((wanted, prior || wanted == condition));
    });
}

pub(super) fn observe_desired(arena: &GraphArena, cluster: ClusterId) {
    if cluster.0 == 1
        && arena.cluster_records[0].arrangement == Some(Arrangement::Row)
        && arena.cluster_records[1].desired_arrangement == Some(Arrangement::Row)
    {
        mark(StopAt::LaterDesired);
    }
}

pub(super) fn observe_before_edge_length(arena: &GraphArena, cluster: ClusterId) {
    if arena.cluster_records[cluster.0].arrangement == Some(Arrangement::Row) {
        mark(StopAt::FirstScoreAfterFlip);
    }
}

pub(super) fn observe_after_edge_length(arena: &GraphArena, view: ViewId) {
    if arena.view(view).edge_length_cache.len() > 1 {
        mark(StopAt::CachedScore);
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Input {
    name: String,
    count: usize,
    limit: i64,
    extra: usize,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Reference {
    input: Input,
    canceled_at: usize,
    observed: bool,
    changed: bool,
    status: String,
    work: i64,
    polls: usize,
    cell: f64,
    costs: [String; 3],
    cache_entries: usize,
    sentinel: f64,
    geometry: Option<Vec<[f64; 4]>>,
    clusters: Option<Vec<[String; 3]>>,
    preserved_points: bool,
}

fn load_case(name: &str) -> Reference {
    let cases: Vec<Reference> = serde_json::from_str(include_str!("fixtures.json")).unwrap();
    cases
        .into_iter()
        .find(|case| case.input.name == name)
        .unwrap()
}

fn prepare(name: &str, count: usize, extra: usize) -> GraphArena {
    let mut edges = Vec::new();
    for i in 0..count {
        let first = i * 5;
        let (a, b, vessel) = (first, first + 1, first + 4);
        edges.extend([[a, vessel], [a, vessel], [vessel, b], [vessel, b]]);
    }
    let blockers = 2 * usize::from(name == "reject");
    let mut arena = arena(count * 5 + blockers, &edges);
    let root = arena.root();
    let mut active = Vec::new();
    for i in 0..count {
        let first = 5 * i;
        let id = i64::try_from(i * 10 + 1).unwrap();
        let x = f64::from(u32::try_from(i * 5000 + 1000).unwrap());
        let shift = if matches!(name, "cell" | "offset") {
            200.0
        } else {
            0.0
        };
        for (offset, [x, y, width, height]) in [
            [x + shift, 1000.0, 200.0, 100.0],
            [x + shift, 1660.0, 200.0, 100.0],
            [x, 1220.0, 200.0, 100.0],
            [x, 1440.0, 200.0, 100.0],
            [x, 1220.0, 200.0, 320.0],
        ]
        .into_iter()
        .enumerate()
        {
            let node = &mut arena.ordered_graph.nodes[first + offset];
            node.id = id + i64::try_from(offset).unwrap();
            node.width = width;
            node.height = height;
            arena.node_state[first + offset].top_left = Some(Point { x, y });
        }
        let cluster = ClusterId(i);
        let [a, b, m1, m2, vessel] = [first, first + 1, first + 2, first + 3, first + 4];
        let base = i * 4;
        let incoming = |id, member| SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: id,
            original_from: None,
            original_to: Some(member),
            current_from: Some(a),
            current_to: Some(vessel),
        };
        let outgoing = |id, member| SourceEdgeAbduction {
            identity: SourceEdgeAbduction::new_identity(),
            edge: id,
            original_from: Some(member),
            original_to: None,
            current_from: Some(vessel),
            current_to: Some(b),
        };
        arena.cluster_records.push(ClusterView {
            owner: Some(root),
            vessel: Some(vessel),
            nodes: vec![m1, m2].into(),
            abductions: vec![
                incoming(base, m1),
                incoming(base + 1, m2),
                outgoing(base + 2, m1),
                outgoing(base + 3, m2),
            ]
            .into(),
            arrangement: Some(Arrangement::Column),
            desired_arrangement: Some(Arrangement::Column),
            ..ClusterView::default()
        });
        arena.clusters_mut(root).insert(vessel, cluster);
        arena.node_state[m1].cluster = Some(cluster);
        arena.node_state[m2].cluster = Some(cluster);
        arena.node_state[vessel].is_cluster_vessel = true;
        active.extend([a, b, vessel]);
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.id = 0;
        edge.source_arrow = false;
        edge.target_arrow = false;
    }
    if blockers != 0 {
        for (offset, id, x, width) in [(0usize, 100, 900.0, 90.0), (1, 101, 1210.0, 200.0)] {
            let node = count * 5 + offset;
            let record = &mut arena.ordered_graph.nodes[node];
            record.id = id;
            record.width = width;
            record.height = 100.0;
            arena.node_state[node].top_left = Some(Point { x, y: 1220.0 });
            active.push(node);
        }
    }
    if !active.is_empty() {
        arena.containers_mut(root).insert(None, active.clone());
        let graph = arena.view_mut(root);
        graph.nodes = active;
        graph.cell_size = if matches!(name, "cell" | "offset") {
            0.0
        } else {
            200.0
        };
        *graph.routing_costs_mut() = RoutingCosts {
            turn: 5.0,
            non_center_port: 7.0,
            crossing: 3.0,
        };
        graph.edge_length_cache.insert(SENTINEL, 17.0);
        for index in 0..extra {
            graph.edge_length_cache.insert(
                SENTINEL + 1 + index as u64,
                f64::from(u32::try_from(index).unwrap()),
            );
        }
    }
    arena
}

fn recover_gap(
    arena: &mut GraphArena,
    node: usize,
    arrangement: Option<Arrangement>,
    context: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let axis = if arrangement == Some(Arrangement::Column) {
        CompactionAxis::Horizontal
    } else {
        CompactionAxis::Vertical
    };
    arena
        .reduce_source_gap(
            node,
            GapReduction {
                axis,
                direction: GapDirection::Forward,
                recover_symmetry: true,
            },
            context,
            work,
        )
        .map(|_| ())
}

fn check(name: &str) -> i64 {
    let expected = load_case(name);
    let mut arena = prepare(name, expected.input.count, expected.input.extra);
    let root = arena.root();
    let point_identity = |arena: &GraphArena| {
        arena
            .node_state
            .iter()
            .map(|state| {
                std::ptr::from_ref(state.top_left.as_ref().expect("source fixture positioned"))
            })
            .collect::<Vec<_>>()
    };
    let identity = point_identity(&arena);
    let checks = Cell::new(0);
    let signal = Cell::new(false);
    let in_gap = Cell::new(false);
    let observed_cell = Cell::new(false);
    STOP.set((
        match name {
            "acceptedFlip" | "panicFlip" => StopAt::FirstScoreAfterFlip,
            "later" => StopAt::LaterDesired,
            "cache" => StopAt::CachedScore,
            _ => StopAt::Never,
        },
        false,
    ));
    let poll = || {
        let index = checks.get() + 1;
        checks.set(index);
        if STOP.get().1 || name == "cell" && in_gap.get() && index >= expected.canceled_at {
            assert_eq!(
                index, expected.canceled_at,
                "{name} first observable change"
            );
            STOP.set((StopAt::Never, false));
            signal.set(true);
            if expected.status == "panic" {
                std::panic::panic_any(PANIC_MARKER);
            }
            Some(CancelReason::Cancelled)
        } else {
            None
        }
    };
    let context = Cancellation::Poll(&poll);
    let limit = if expected.input.limit > 0 {
        expected.input.limit
    } else {
        i64::MAX
    };
    let mut guard = WorkGuard::new(context, "OptimizeClustersAtomicity", limit).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| {
        arena.source_optimize_clusters(
            root,
            context,
            &mut guard,
            |arena, node, arrangement, context, work| {
                assert!(
                    matches!(name, "cell" | "offset"),
                    "unexpected gap recovery in {name}"
                );
                assert!(
                    !in_gap.replace(true),
                    "source alignment reentered gap recovery in {name}"
                );
                let result = recover_gap(arena, node, arrangement, context, work);
                observed_cell.set(arena.view(root).cell_size != 0.0);
                result
            },
        )
    }));
    let status = match &result {
        Ok(Ok(changed)) => {
            assert_eq!(*changed, expected.changed, "{name}");
            "ok"
        }
        Ok(Err(Error::Cancelled)) => "cancelled",
        Ok(Err(Error::WorkLimit)) => "budget",
        Ok(Err(error)) => panic!("{name}: unexpected failure {error:?}"),
        Err(payload) => {
            assert_eq!(
                payload.downcast_ref::<u64>().copied(),
                Some(PANIC_MARKER),
                "{name} exact payload"
            );
            "panic"
        }
    };
    assert_eq!(status, expected.status, "{name}");
    if matches!(name, "cell" | "offset") {
        assert!(
            in_gap.get(),
            "{name} must reach the actual Go gap-recovery boundary"
        );
        assert!(
            observed_cell.get(),
            "{name} must compute CellSize inside recovery"
        );
    }
    assert_eq!(signal.get(), expected.observed, "{name}");
    assert_eq!(guard.used(), expected.work, "{name} work");
    assert_eq!(checks.get(), expected.polls, "{name} polling");
    let geometry: Vec<_> = arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .map(|(body, state)| {
            let point = state.top_left.unwrap();
            [point.x, point.y, body.width, body.height]
        })
        .collect();
    assert_eq!(geometry, expected.geometry.unwrap_or_default(), "{name}");
    assert_eq!(
        identity == point_identity(&arena),
        expected.preserved_points,
        "{name} point identity"
    );
    let header = arena.view(root);
    assert_eq!(header.cell_size, expected.cell, "{name}");
    let bits = |value: f64| format!("{:016x}", value.to_bits());
    assert_eq!(
        [
            header.routing_costs().turn,
            header.routing_costs().non_center_port,
            header.routing_costs().crossing
        ]
        .map(bits),
        expected.costs,
        "{name}"
    );
    assert_eq!(
        header.edge_length_cache.len(),
        expected.cache_entries,
        "{name}"
    );
    assert_eq!(
        header.edge_length_cache.get(&SENTINEL).unwrap_or_default(),
        expected.sentinel,
        "{name}"
    );
    let arrangement = |direction| match direction {
        Some(Arrangement::Row) => "Row".to_owned(),
        Some(Arrangement::Column) => "Column".to_owned(),
        None => String::new(),
    };
    let policy: Vec<_> = arena
        .cluster_records
        .iter()
        .map(|cluster| {
            [
                arrangement(cluster.arrangement),
                arrangement(cluster.desired_arrangement),
                bits(cluster.padding),
            ]
        })
        .collect();
    assert_eq!(policy, expected.clusters.unwrap_or_default(), "{name}");
    guard.used()
}

#[test]
fn source_optimize_clusters_work_limit_restores_desired_arrangement() {
    assert_eq!(check("budget"), 2);
}

#[test]
fn source_optimize_clusters_cancellation_restores_accepted_flip() {
    check("acceptedFlip");
}

#[test]
fn source_optimize_clusters_panic_restores_accepted_flip() {
    check("panicFlip");
}

#[test]
fn source_optimize_clusters_restores_earlier_cluster_after_later_cancellation() {
    check("later");
}

#[test]
fn source_optimize_clusters_cancellation_restores_placement_costs() {
    check("cache");
}

#[test]
fn source_optimize_clusters_charges_placement_cost_snapshot_once() {
    assert_eq!(check("twoExtraCache") - check("two"), 8);
}

#[test]
fn source_optimize_clusters_rejected_flip_retains_desired_arrangement() {
    check("reject");
}

#[test]
fn source_optimize_clusters_success_commits_stage() {
    check("success");
}

#[test]
fn source_optimize_clusters_empty_graph_observes_context_preflight() {
    check("empty");
    let mut arena = prepare("empty", 0, 0);
    let root = arena.root();
    let canceled = Cell::new(false);
    let poll = || canceled.get().then_some(CancelReason::Cancelled);
    let cancellation = Cancellation::Signal(&poll);
    let mut guard = WorkGuard::new(cancellation, "OptimizeClustersAtomicity", 100).unwrap();
    canceled.set(true);
    let result = arena.source_optimize_clusters(
        root,
        cancellation,
        &mut guard,
        |_, _, _, _, _| unreachable!(),
    );
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(guard.used(), 0);
}

#[test]
fn source_cluster_alignment_moves_match_go_for_both_axes_and_owned_bodies() {
    use super::super::super::NodeState;
    type Row = (usize, bool, bool, Vec<[String; 2]>);
    let rows: Vec<Row> = serde_json::from_str(include_str!("alignment.json")).unwrap();
    assert_eq!(rows.len(), 20);
    for (profile, horizontal, connected, expected) in rows {
        let mut arena = prepare("success", 1, 0);
        let root = arena.root();
        let mut geometry = [
            [-85.351_621_533, 91.1, 49.238_710_123, 30.298_332_312_8],
            [200.228_594_051, -28.7, 72.837_425_3, 52.178_73],
            [120.0, 95.0, 39.0, 35.0],
            [150.0, 170.0, 40.0, 35.0],
            [121.5, 92.5, 80.995, 116.495],
        ];
        if profile != 0 {
            geometry[1][0] = 155.022_731_685;
            geometry[1][1] = 183.077_561_238_5;
            geometry[0][0] = 135.024_902_348_6;
        }
        for (slot, [x, y, width, height]) in geometry.into_iter().enumerate() {
            arena.ordered_graph.nodes[slot].width = width;
            arena.ordered_graph.nodes[slot].height = height;
            arena.node_state[slot].top_left = Some(Point { x, y });
        }
        if horizontal {
            arena.cluster_records[0].arrangement = Some(Arrangement::Row);
        }
        match profile {
            2 => arena.ordered_graph.nodes[1].fixed_top_left = arena.node_state[1].top_left,
            3 => {
                let foreign = arena.new_view();
                arena.node_state[1].graph = Some(foreign);
            }
            4 => {
                let slot = arena.node_state.len();
                let Point { x, y } = arena.node_state[0].top_left.unwrap();
                let mut child = arena.ordered_graph.nodes[0].clone();
                child.id = 1_001;
                child.parent = Some(0);
                child.incident_edges.clear();
                child.width = 20.25;
                child.height = 10.5;
                arena.ordered_graph.nodes.push(child);
                arena.node_state.push(NodeState {
                    graph: Some(root),
                    top_left: Some(Point {
                        x: x + 2.0,
                        y: y + 3.0,
                    }),
                    ..NodeState::default()
                });
                arena.node_state[0].is_container = true;
                arena.view_mut(root).nodes.push(slot);
                arena.containers_mut(root).insert(Some(0), vec![slot]);
            }
            _ => (),
        }
        let method = if connected {
            Alignment::ConnectedNodes
        } else {
            Alignment::Vessel
        };
        arena.align_source_cluster(ClusterId(0), method).unwrap();
        let observed: Vec<_> = arena
            .node_state
            .iter()
            .map(|state| {
                let Point { x, y } = state.top_left.unwrap();
                [x, y].map(|point| format!("{:016x}", point.to_bits()))
            })
            .collect();
        assert_eq!(
            observed, expected,
            "profile {profile} horizontal {horizontal} connected {connected}"
        );
    }
}

#[test]
fn source_optimize_clusters_cancellation_restores_computed_cell_size() {
    check("cell");
}

#[test]
fn source_optimize_clusters_keeps_the_recovered_gap_after_vessel_alignment() {
    check("offset");
}

#[test]
fn source_flip_clusters_gap_reduce() {
    let mut arena = prepare("success", 1, 0);
    let root = arena.root();
    arena.cluster_records[0].desired_arrangement = Some(Arrangement::Row);
    let graph = arena.view_mut(root);
    // The original computes CellSize before inserting the vessel, and does
    // not warm any graph placement costs.
    graph.cell_size = 200.0;
    *graph.routing_costs_mut() = RoutingCosts::default();
    graph.edge_length_cache.clear();
    let mut work =
        WorkGuard::new(Cancellation::None, "OptimizeClustersTransactions", i64::MAX).unwrap();
    arena
        .source_optimize_clusters(root, Cancellation::None, &mut work, recover_gap)
        .unwrap();
    let y = |node: usize| arena.node_state[node].top_left.unwrap().y;
    assert_eq!(y(0), 1000.0);
    assert_eq!(y(2), y(3));
    assert!(y(1) < 1750.0);
}
