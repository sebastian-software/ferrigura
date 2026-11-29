// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_search3_test.go.

use super::*;
use crate::layout_graph::{
    Arrangement,
    source_views::{ClusterId, ClusterView, SequenceId, SequenceView, tests::arena},
};

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct DescendantMoveReceipt {
    trial: usize,
    counted: bool,
    node: i64,
    kind: String,
    status: String,
    work: u64,
    moved: bool,
    exact: bool,
    active: Vec<i64>,
    positions: Vec<String>,
}

#[test]
fn source_counted_descendant_move_matches_pinned_stepped() {
    let trace = std::env::var_os("TALA_SOURCE_DESCENDANT_MOVE_TRACE").is_some();
    let mut rows = include_str!("descendant-move-receipts.jsonl").lines();
    let mut mismatches = Vec::new();
    for trial in 0..500 {
        for counted in [true, false] {
            let actual = run_case(trial, counted);
            if trace {
                println!(
                    "TALA_SOURCE_DESCENDANT_MOVE {}",
                    serde_json::to_string(&actual).unwrap()
                );
            }
            let expected: DescendantMoveReceipt =
                serde_json::from_str(rows.next().unwrap()).unwrap();
            if actual != expected {
                mismatches.push((actual, expected));
            }
        }
    }
    assert!(rows.next().is_none());
    assert!(
        mismatches.is_empty(),
        "{} descendant move receipt differences; first:\n{:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(3)]
    );
}

fn run_case(trial: usize, counted: bool) -> DescendantMoveReceipt {
    let mut rng = GoRand::new((2100 + trial) as i64);
    let (mut graph, view) = nested_graph(&mut rng);
    let nodes = &graph.view(view).nodes;
    let active = nodes
        .iter()
        .map(|&slot| graph.ordered_graph.nodes[slot].id)
        .collect();
    let mut result = DescendantMoveReceipt {
        trial,
        counted,
        node: 0,
        kind: String::new(),
        status: "no-carrier".to_owned(),
        work: 0,
        moved: false,
        exact: false,
        active,
        positions: Vec::new(),
    };
    let selected = choose_carrier(&graph, view, &mut rng);
    let Some((node, kind)) = selected else {
        result.positions = positions(&graph);
        return result;
    };
    for state in &mut graph.node_state {
        let at = state.top_left.as_mut().unwrap();
        at.x = round(at.x);
        at.y = round(at.y);
    }
    result.node = graph.ordered_graph.nodes[node].id;
    result.kind = kind.to_owned();

    let original = graph.node_state[node].top_left.unwrap();
    let candidates = descendant_candidates(original, &mut rng);
    let limit = match rng.int31n(3) {
        0 => rng.int31n(1_500) as u64,
        1 => rng.int31n(30_000) as u64,
        _ => u64::MAX,
    };
    let must_improve = rng.int31n(2) == 0;
    let after_search = rng.int31n(2) == 0;
    let start = positions(&graph);
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut index = OptimizerSpatialIndex::default();
    index.start_pass(cancellation);
    let mut setup =
        OptimizationWorkGuard::new(cancellation, "LocalOptimize", MAX_OPTIMIZATION_WORK_UNITS)
            .unwrap();
    index.rebuild(&graph, view, &mut setup).unwrap();
    let mut guard = OptimizationWorkGuard::new(cancellation, "LocalOptimize", limit).unwrap();
    let distance = if after_search {
        nearest(
            &graph,
            &mut index,
            NearestPlacement {
                view,
                node,
                median: Point {
                    x: original.x + 10.0,
                    y: original.y,
                },
                fixed_origin: None,
                minimize_self: false,
            },
            counted,
            &mut guard,
        )
    } else {
        Ok(0)
    };
    let status = match distance {
        Err(error) => status_of(&error, true),
        Ok(_) => {
            let mut movement = SizedMoveScratch::default();
            movement.force_stepped = !counted;
            match movement
                .move_best(
                    &mut graph,
                    &mut index,
                    SizedMoveRequest {
                        view,
                        node,
                        abductions: None,
                        obstacles: &[],
                        fixed_origin: None,
                        must_improve,
                    },
                    &candidates,
                    cancellation.into(),
                    &mut guard,
                )
                .map_err(GuardedOptimizerError::into_layout_error)
            {
                Ok(outcome) => {
                    result.moved = outcome.moved;
                    result.exact = outcome.exact;
                    assert!(
                        outcome.current_score.is_none(),
                        "trial {trial}: a carrier has no reusable leaf score"
                    );
                    "ok"
                }
                Err(error) => status_of(&error, false),
            }
        }
    };
    result.status = status.to_owned();
    result.work = guard.used();
    result.positions = positions(&graph);
    if status != "ok" {
        assert_eq!(
            result.positions, start,
            "trial {trial}: move failure rolls back every descendant"
        );
    }
    result
}

fn choose_carrier(
    arena: &GraphArena,
    view: ViewId,
    rng: &mut GoRand,
) -> Option<(usize, &'static str)> {
    let nodes = &arena.view(view).nodes;
    let mut permutation = Vec::with_capacity(nodes.len());
    // math/rand.Perm draws from Intn(i+1), including i=0.
    for index in 0..nodes.len() {
        let slot = rng.int31n(index + 1);
        let previous = permutation.get(slot).copied().unwrap_or(index);
        permutation.push(previous);
        permutation[slot] = index;
    }
    permutation.into_iter().find_map(|index| {
        let node = nodes[index];
        let state = &arena.node_state[node];
        let kind = if state.is_container {
            "container"
        } else if state.is_cluster_vessel {
            "cluster"
        } else if arena.sequences(view).contains_key(&node) {
            "sequence"
        } else {
            return None;
        };
        Some((node, kind))
    })
}

fn descendant_candidates(original: Point, rng: &mut GoRand) -> Vec<Point> {
    let mut candidates = Vec::new();
    let mut k = 0;
    while k < 3 + rng.int31n(40) {
        candidates.push(Point {
            x: round(original.x + f64::from(rng.int31n(30) as i32 - 15) * 10.0),
            y: round(original.y + f64::from(rng.int31n(30) as i32 - 15) * 10.0),
        });
        if rng.int31n(8) == 0 {
            candidates.push(original);
        }
        k += 1;
    }
    candidates
}

fn nearest(
    arena: &GraphArena,
    index: &mut OptimizerSpatialIndex,
    request: NearestPlacement,
    counted: bool,
    work: &mut OptimizationWorkGuard<'_>,
) -> Result<i32, Error> {
    if counted {
        index
            .closest_unoccupied(arena, request, None, work)
            .map_err(GuardedOptimizerError::into_layout_error)
    } else {
        index
            .walk_nearest(arena, request, None, work, false)
            .map_err(GuardedOptimizerError::into_layout_error)?
            .ok_or(Error::UnsupportedGraph)
    }
}

fn round(value: f64) -> f64 {
    (value / 10.0).round() * 10.0
}

struct NodeRecord {
    parent: Option<usize>,
    dimensions: [f64; 2],
    position: Point,
}

fn nested_graph(rng: &mut GoRand) -> (GraphArena, ViewId) {
    let (graph, view, _) = nested_graph_input(rng, false, false);
    (graph, view)
}

pub(super) fn nested_graph_input(
    rng: &mut GoRand,
    unplaced: bool,
    nil_child: bool,
) -> (GraphArena, ViewId, Option<usize>) {
    let mut nodes = Vec::new();
    let mut roots = Vec::new();
    let mut i = 0;
    while i < 2 + rng.int31n(4) {
        let top = add_node(&mut nodes, None, rng);
        roots.push(top);
        let mut k = 0;
        while k < rng.int31n(4) {
            let child = add_node(&mut nodes, Some(top), rng);
            let mut j = 0;
            while j < rng.int31n(3) {
                add_node(&mut nodes, Some(child), rng);
                j += 1;
            }
            k += 1;
        }
        i += 1;
    }
    let cluster = (rng.int31n(2) == 0).then(|| {
        let mut members = [
            add_node(&mut nodes, None, rng),
            add_node(&mut nodes, None, rng),
        ];
        let [a, b] = members.map(|member| nodes[member].dimensions);
        let maximum = [a[0].max(b[0]), a[1].max(b[1])];
        for member in members {
            nodes[member].dimensions = maximum;
        }
        members.sort_by(|&a, &b| nodes[a].position.x.total_cmp(&nodes[b].position.x));
        let vessel = nodes.len();
        nodes.push(NodeRecord {
            parent: None,
            dimensions: [2.0 * maximum[0], maximum[1]],
            position: Point { x: 0.0, y: 0.0 },
        });
        roots.push(vessel);
        (vessel, members)
    });
    let sequence = (rng.int31n(3) == 0).then(|| {
        let vessel = add_node(&mut nodes, None, rng);
        let members = std::array::from_fn::<_, 3, _>(|_| add_node(&mut nodes, None, rng));
        roots.push(vessel);
        roots.extend(members);
        (vessel, members)
    });

    let unplaced = unplaced.then(|| rng.int31n(nodes.len()));
    let nil_parent = nil_child
        .then(|| rng.int31n(nodes.len()))
        .filter(|&slot| nodes.iter().any(|row| row.parent == Some(slot)));
    let mut graph = arena(nodes.len(), &[]);
    let full = graph.root();
    let view = graph.new_view();
    graph.containers_mut(full).insert(None, roots.clone());
    for (slot, record) in nodes.into_iter().enumerate() {
        let body = &mut graph.ordered_graph.nodes[slot];
        body.parent = record.parent;
        [body.width, body.height] = record.dimensions;
        graph.node_state[slot].top_left = (unplaced != Some(slot)).then_some(record.position);
        graph.node_state[slot].graph = Some(view);
        if let Some(parent) = record.parent {
            graph
                .containers_mut(full)
                .entry(Some(parent))
                .or_default()
                .push(slot);
            graph.node_state[parent].is_container = true;
        }
    }
    if let Some((vessel, members)) = cluster {
        let cluster = ClusterId(0);
        graph.node_state[vessel].is_cluster_vessel = true;
        for member in members {
            graph.node_state[member].cluster = Some(cluster);
        }
        graph.cluster_records.push(ClusterView {
            owner: Some(full),
            vessel: Some(vessel),
            nodes: members.to_vec().into(),
            arrangement: Some(Arrangement::Row),
            desired_arrangement: Some(Arrangement::Row),
            ..ClusterView::default()
        });
        graph.clusters_mut(full).insert(vessel, cluster);
        graph
            .view_mut(full)
            .nodes
            .retain(|node| !members.contains(node));
    }
    if let Some((vessel, members)) = sequence {
        graph.sequence_records.push(SequenceView {
            owner: Some(full),
            vessel: Some(vessel),
            nodes: members.to_vec().into(),
            ..SequenceView::default()
        });
        graph.sequences_mut(full).insert(vessel, SequenceId(0));
    }
    graph.copy_entities_from(view, full);
    graph.view_mut(view).nodes = roots;
    graph.view_mut(view).cell_size = 10.0;
    (graph, view, nil_parent)
}

fn add_node(nodes: &mut Vec<NodeRecord>, parent: Option<usize>, rng: &mut GoRand) -> usize {
    let slot = nodes.len();
    let dimensions = [(10 + rng.int31n(60)) as f64, (10 + rng.int31n(40)) as f64];
    let position = Point {
        x: (rng.int31n(40) as f64) * 10.0 - 200.0 + (rng.int31n(3) as f64) / 4.0,
        y: (rng.int31n(40) as f64) * 10.0 - 200.0,
    };
    nodes.push(NodeRecord {
        parent,
        dimensions,
        position,
    });
    slot
}
