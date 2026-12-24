// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_resource_test.go.

use std::{cell::Cell, collections::BTreeSet};

use super::*;
use crate::Point;
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::go_rand::GoRand;
use crate::layout_graph::MAX_NODES;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, LongDistanceNeighborRequirements, SequenceId, SequenceView,
    snapshot::SnapshotError, tests::arena,
};
use crate::limits::{CancelReason, Cancellation, MAX_ENGINE_WORK_UNITS, WorkErrorKind};
use crate::node_shape::D2ShapeKind;

type Pair = [usize; 2];
type Relations = [BTreeSet<Pair>; 2];

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn graph(count: usize, edges: &[Pair]) -> GraphArena {
    let mut graph = arena(count, edges);
    let root = graph.root();
    graph.containers_mut(root).clear();
    graph
}

fn work(limit: i64) -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "Transaction", limit).unwrap()
}

fn begin(graph: &GraphArena, guard: &mut WorkGuard<'_>) -> Result<PlacementTransaction, Error> {
    graph.begin_placement_transaction_with_guard(graph.root(), Default::default(), guard)
}

fn pairs(result: &ExistingOverlaps) -> Relations {
    [&result.near, &result.exact].map(|rows| {
        let mut pairs = BTreeSet::new();
        for (slot, others) in rows.iter().enumerate() {
            let node = result.nodes[slot];
            for &other in others {
                assert_ne!(slot, other);
                assert!(
                    others
                        .iter()
                        .filter(|&&candidate| candidate == other)
                        .count()
                        == 1
                );
                assert!(rows[other].contains(&slot));
                let mut pair = [node + 1, result.nodes[other] + 1];
                pair.sort_unstable();
                pairs.insert(pair);
            }
        }
        pairs
    })
}

fn report_sweep(name: &str, units: i64, [near, exact]: &Relations) {
    let row = |pairs: &BTreeSet<Pair>| {
        pairs
            .iter()
            .map(|[low, high]| format!("{low}/{high}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    println!(
        "TALA_TRANSACTION_RESOURCE sweep {name} {units} [{}] [{}]",
        row(near),
        row(exact)
    );
}

fn legacy_all_pairs(graph: &GraphArena) -> Relations {
    let nodes = &graph.view(graph.root()).nodes;
    let mut result = Relations::default();
    for &node in nodes {
        let Some(node_bounds) = graph.node_box(node).unwrap() else {
            continue;
        };
        for &other in nodes {
            if node == other {
                continue;
            }
            let Some(other_bounds) = graph.node_box(other).unwrap() else {
                continue;
            };
            let mut pair = [node + 1, other + 1];
            pair.sort_unstable();
            if graph.nodes_overlap(node, other).unwrap() {
                result[0].insert(pair);
            }
            if boxes_overlap(node_bounds, other_bounds, 0.0) {
                result[1].insert(pair);
            }
        }
    }
    result
}

fn check_sweep(graph: &GraphArena, name: &str) {
    let mut guard = work(MAX_ENGINE_WORK_UNITS);
    let result =
        ExistingOverlaps::capture(graph, graph.root(), &mut guard, MAX_OVERLAP_REFERENCES).unwrap();
    let actual = pairs(&result);
    assert_eq!(actual, legacy_all_pairs(graph), "{name}");
    report_sweep(name, guard.used(), &actual);
}

fn random_graph(seed: i64) -> GraphArena {
    struct Body {
        size: [f64; 2],
        position: Option<Point>,
        margin: [f64; 4],
        offsets: Option<[Option<f64>; 9]>,
    }
    let mut random = GoRand::new(seed);
    let count = 4 + random.int31n(29);
    let mut bodies = Vec::new();
    for slot in 0..count {
        let size = std::array::from_fn(|_| (1 + random.int31n(600)) as f64);
        let position = (random.int31n(8) != 0).then(|| {
            let x = random.int31n(12_000) as f64 - 2_000.0;
            let y = random.int31n(12_000) as f64 - 2_000.0;
            point(x, y)
        });
        let [top, bottom, left, right] = std::array::from_fn(|_| random.int31n(2_001) as f64);
        let offsets = (slot % 5 == 0).then(|| {
            let mut offsets = [None; 9];
            offsets[4] = Some((501 + random.int31n(2_000)) as f64);
            offsets[5] = Some((501 + random.int31n(2_000)) as f64);
            offsets
        });
        bodies.push(Body {
            size,
            position,
            margin: [left, top, right, bottom],
            offsets,
        });
    }
    let mut edges = Vec::new();
    let mut attributes = Vec::new();
    for _ in 0..count * 2 {
        let from = random.int31n(count);
        let to = random.int31n(count);
        if from == to {
            continue;
        }
        edges.push([from, to]);
        let width = (501 + random.int31n(3_000)) as f64;
        let height = (501 + random.int31n(3_000)) as f64;
        let reciprocal = random.int31n(3) != 0;
        attributes.push((width, height, reciprocal));
    }
    let mut graph = graph(count, &edges);
    for (slot, body) in bodies.into_iter().enumerate() {
        let state = &mut graph.node_state[slot];
        state.top_left = body.position;
        state.margin = body.margin;
        state.raw_loop_offsets = body.offsets.map(std::boxed::Box::new);
        state.source_shape = (slot % 7 == 0).then_some(D2ShapeKind::Table);
        let record = &mut graph.ordered_graph.nodes[slot];
        [record.width, record.height] = body.size;
        record.incident_edges.clear();
    }
    for (slot, ([from, to], (width, height, reciprocal))) in
        edges.into_iter().zip(attributes).enumerate()
    {
        let edge = &mut graph.ordered_graph.edges[slot];
        edge.from = from;
        edge.to = to;
        edge.min_width = width;
        edge.min_height = height;
        graph.ordered_graph.nodes[from].incident_edges.push(slot);
        if reciprocal {
            graph.ordered_graph.nodes[to].incident_edges.push(slot);
        }
    }
    graph
}

#[test]
fn source_transaction_sweep_matches_all_ordered_pairs() {
    for seed in 0..250 {
        check_sweep(&random_graph(seed), &format!("seed_{seed}"));
    }
}

#[test]
fn source_transaction_sweep_deduplicates_repeated_top_level_reference() {
    let mut graph = graph(3, &[]);
    let root = graph.root();
    for (slot, [x, y, size]) in [
        [0.0, 0.0, 100.0],
        [50.0, 50.0, 100.0],
        [1000.0, 1000.0, 25.0],
    ]
    .into_iter()
    .enumerate()
    {
        graph.node_state[slot].top_left = Some(point(x, y));
        graph.ordered_graph.nodes[slot].width = size;
        graph.ordered_graph.nodes[slot].height = size;
    }
    graph.view_mut(root).nodes = vec![0, 1, 0, 2];
    check_sweep(&graph, "duplicate");
}

#[test]
fn source_transaction_counts_near_and_exact_references_in_one_limit() {
    let mut graph = graph(5, &[]);
    let root = graph.root();
    for state in &mut graph.node_state {
        state.top_left = Some(point(0.0, 0.0));
    }
    let mut failed = work(1_000);
    assert!(matches!(
        ExistingOverlaps::capture(&graph, root, &mut failed, 39),
        Err(Error::WorkLimit)
    ));
    let mut accepted = work(1_000);
    let result = ExistingOverlaps::capture(&graph, root, &mut accepted, 40).unwrap();
    assert_eq!(pairs(&result).map(|row| row.len()), [10, 10]);
    println!(
        "TALA_TRANSACTION_RESOURCE cap {} {} 10 10",
        failed.used(),
        accepted.used()
    );
}

#[test]
fn source_transaction_supports_sparse_maximum_node_count() {
    let mut graph = graph(MAX_NODES, &[]);
    for (slot, state) in graph.node_state.iter_mut().enumerate() {
        state.top_left = Some(point((slot * 1000) as f64, ((slot % 17) * 1000) as f64));
    }
    let mut guard = work(MAX_ENGINE_WORK_UNITS);
    let transaction = begin(&graph, &mut guard).unwrap();
    assert!(pairs(&transaction.existing).iter().all(BTreeSet::is_empty));
    println!(
        "TALA_TRANSACTION_RESOURCE sparse {} {}",
        graph.node_state.len(),
        guard.used()
    );
}

#[test]
fn source_transaction_deduplicates_cluster_and_sequence_membership() {
    let mut graph = graph(4_000, &[]);
    let root = graph.root();
    for (slot, state) in graph.node_state.iter_mut().enumerate() {
        state.top_left = Some(point((slot * 1000) as f64, 0.0));
    }
    graph.cluster_records.push(ClusterView {
        vessel: Some(0),
        nodes: graph.view(root).nodes.clone().into(),
        ..Default::default()
    });
    graph.sequence_records.push(SequenceView {
        vessel: Some(1),
        nodes: graph.view(root).nodes.clone().into(),
        ..Default::default()
    });
    graph.clusters_mut(root).insert(0, ClusterId(0));
    graph.sequences_mut(root).insert(1, SequenceId(0));
    let mut guard = work(MAX_ENGINE_WORK_UNITS);
    let transaction = begin(&graph, &mut guard).unwrap();
    assert_eq!(transaction.geometry.stored_nodes(), 4_000);
    println!(
        "TALA_TRANSACTION_RESOURCE membership {} {}",
        transaction.geometry.stored_nodes(),
        guard.used()
    );
}

#[test]
fn source_transaction_constructor_preserves_cancellation() {
    let graph = graph(0, &[]);
    let cancelled = Cell::new(false);
    let signal = || cancelled.get().then_some(CancelReason::Cancelled);
    let mut guard = WorkGuard::new(
        Cancellation::Signal(&signal),
        "Transaction",
        MAX_ENGINE_WORK_UNITS,
    )
    .unwrap();
    cancelled.set(true);
    assert!(matches!(begin(&graph, &mut guard), Err(Error::Cancelled)));
    assert_eq!(
        guard.finish().unwrap_err().kind,
        WorkErrorKind::Cancelled(CancelReason::Cancelled)
    );
    assert_eq!(guard.used(), 0);
    println!("TALA_TRANSACTION_RESOURCE cancel 0");
}

#[test]
fn source_transaction_update_limit_rolls_back_accepted_position_and_identity() {
    let mut graph = graph(1, &[]);
    let original = point(1.0, 2.0);
    let accepted = point(100.0, 200.0);
    graph.node_state[0].top_left = Some(original);
    graph.node_state[0].position_identity = 37;
    let mut guard = work(MAX_ENGINE_WORK_UNITS);
    let mut transaction = begin(&graph, &mut guard).unwrap();
    let commit = transaction
        .commit(&mut graph, Cancellation::None, &mut guard, |graph, _| {
            graph.node_state[0].top_left = Some(accepted);
            graph.node_state[0].position_identity = 38;
            Ok(PlacementCandidate::Accepted)
        })
        .unwrap();
    assert_eq!(commit, PlacementCandidate::Accepted);
    assert_eq!(graph.node_state[0].top_left, Some(accepted));
    assert_eq!(graph.node_state[0].position_identity, 38);
    let mut exhausted = work(1);
    exhausted.step().unwrap();
    assert_eq!(
        transaction.update_state(&mut graph, &mut exhausted),
        Err(Error::WorkLimit)
    );
    assert_eq!(graph.node_state[0].top_left, Some(original));
    assert_eq!(graph.node_state[0].position_identity, 37);
    let Point { x, y } = graph.node_state[0].top_left.unwrap();
    println!(
        "TALA_TRANSACTION_RESOURCE update {} {} {x} {y} 1",
        guard.used(),
        exhausted.used()
    );
}

#[test]
fn source_topology_snapshot_charges_long_distance_neighbor_once() {
    let mut graph = graph(2, &[]);
    for state in &mut graph.node_state {
        state.top_left = None;
    }
    let root = graph.root();
    let measure = |graph: &mut GraphArena, limit| {
        let mut guard = work(limit);
        let result =
            graph.topology_transaction::<_, SnapshotError>(root, &mut guard, |_, _| Ok(()));
        (guard.used(), result)
    };
    let (baseline, result) = measure(&mut graph, MAX_ENGINE_WORK_UNITS);
    result.unwrap();
    graph.node_state[0].long_distance_neighbors.insert(
        1,
        LongDistanceNeighborRequirements {
            edge_count: 3,
            max_width: 100,
            max_height: 200,
        },
    );
    let (neighbor, result) = measure(&mut graph, MAX_ENGINE_WORK_UNITS);
    result.unwrap();
    assert_eq!(neighbor - baseline, 1);
    let (capped, failed) = measure(&mut graph, neighbor - 1);
    assert!(
        matches!(failed, Err(SnapshotError::Work(WorkError { kind: WorkErrorKind::Limit(limit), .. })) if limit == neighbor - 1)
    );
    let (accepted, result) = measure(&mut graph, neighbor);
    result.unwrap();
    assert_eq!(accepted, neighbor);
    println!("TALA_TRANSACTION_RESOURCE neighbor {baseline} {neighbor} {capped} {accepted}");
}

#[test]
fn source_pairwise_overlap_import_preserves_every_directional_relation() {
    for count in [2, 3, 5, 9, 17, 40] {
        let map = (0..count)
            .map(|node| {
                let row: FastHashSet<_> = (0..count)
                    .filter(|&other| node != other && (other * 7 + node * 3) % 5 != 0)
                    .collect();
                (node, row)
            })
            .collect::<FastHashMap<_, _>>();
        let set = ExistingOverlaps::from_near_map(&map).unwrap();
        assert_eq!(set.near.len(), set.nodes.len());
        assert_eq!(set.nodes.len(), count);
        let mut graph = graph(count, &[]);
        for state in &mut graph.node_state {
            state.top_left = Some(Point { x: 0.0, y: 0.0 });
        }
        let view = graph.root();
        for node in 0..count {
            let want = &map[&node];
            assert_eq!(set.near[set.index[&node]].len(), want.len());
            let actual: Vec<_> = (0..count)
                .filter(|&other| set.contains(node, other, false))
                .collect();
            assert_eq!(actual.iter().copied().collect::<FastHashSet<_>>(), *want);
            let mut guard = WorkGuard::new(Cancellation::None, "Overlap", 1000).unwrap();
            assert_eq!(
                graph.would_overlap_with_pairwise_work_guard(
                    view,
                    node,
                    Point { x: 0.0, y: 0.0 },
                    &[],
                    Some(&map),
                    &mut guard,
                ),
                Ok(want.len() < count - 1),
            );
            let ids: Vec<_> = actual.into_iter().map(|index| index + 1).collect();
            println!(
                "FERRIGURA_OVERLAP_ROWS {count} {} {}",
                node + 1,
                serde_json::to_string(&ids).unwrap(),
            );
        }
    }
}

#[test]
fn source_layout_scratch_bounds_the_transaction_edge_set() {
    drop(SWEEP_EDGE_SET.with(Cell::take));
    let mut scratch = ScratchLease::<TransactionEdgeSet>::new();
    scratch.edges.extend(0..=MAX_RETAINED_ENTRIES);
    drop(scratch);
    assert!(SWEEP_EDGE_SET.with(Cell::take).is_none());
    println!("TALA_SOURCE_LAYOUT_SCRATCH bounded transaction edge set dropped");
}
