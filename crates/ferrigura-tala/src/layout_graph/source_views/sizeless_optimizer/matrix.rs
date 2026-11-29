// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::layout_graph::LayoutGraph;
use crate::{Edge, Graph, Node};
use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
struct MatrixPass {
    error: bool,
    work: u64,
    positions: Vec<[f64; 2]>,
    occupancy: Vec<(i32, i32, usize)>,
}

fn go_small(random: &mut GoRand, limit: usize) -> i32 {
    i32::try_from(random.int31n(limit)).unwrap()
}

fn generate_fixture(random: &mut GoRand) -> GraphArena {
    let count = 2 + random.int31n(10);
    let nodes = (0..count)
        .map(|slot| {
            let node = Node {
                id: slot.to_string(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: f64::from(10 + go_small(random, 120)),
                height: f64::from(10 + go_small(random, 90)),
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            };
            // The source fixture draws and later overwrites two raw coordinates.
            go_small(random, 40);
            go_small(random, 40);
            node
        })
        .collect();
    let mut edges = Vec::new();
    let mut gaps = Vec::new();
    for from in 0..count {
        for to in from + 1..count {
            if go_small(random, 4) == 0 {
                edges.push(Edge {
                    id: format!("e{}", edges.len()),
                    source: from.to_string(),
                    target: to.to_string(),
                    source_arrow: false,
                    target_arrow: false,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                });
                gaps.push([
                    f64::from(go_small(random, 3) * 40),
                    f64::from(go_small(random, 3) * 40),
                ]);
            }
        }
    }
    let graph = Graph {
        nodes,
        edges,
        direction: None,
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph).unwrap());
    for (index, state) in arena.node_state.iter_mut().enumerate() {
        let id = i64::try_from(index + 1).unwrap();
        arena.ordered_graph.nodes[index].id = id;
        state.top_left = Some(Point {
            x: f64::from(go_small(random, 12)),
            y: f64::from(go_small(random, 12)),
        });
    }
    for (edge, [width, height]) in arena.ordered_graph.edges.iter_mut().zip(gaps) {
        edge.min_width = width;
        edge.min_height = height;
    }
    arena.compute_cell_size(arena.root());
    arena
}

fn trial(seed: i64, copy: bool) -> Vec<MatrixPass> {
    let mut scenario = GoRand::new(seed);
    let mut arena = generate_fixture(&mut scenario);
    let mut random = GoRand::new(seed);
    let mut optimizer =
        SourceSizelessOptimizer::new(&arena, arena.root(), Cancellation::None).unwrap();
    optimizer.force_copy_occupancy = copy;
    (0..6)
        .map(|_| {
            let limit = if go_small(&mut scenario, 3) == 0 {
                u64::from(u32::try_from(go_small(&mut scenario, 3000)).unwrap())
            } else {
                u64::MAX
            };
            let mut work =
                OptimizationWorkGuard::new(Cancellation::None, "sizelessOptimizer.optimize", limit)
                    .unwrap();
            let error = optimizer
                .optimize_transaction(&mut arena, 1.5, &mut random, Cancellation::None, &mut work)
                .is_err();
            let positions = arena
                .node_state
                .iter()
                .map(|state| {
                    let point = state.top_left.unwrap();
                    [point.x, point.y]
                })
                .collect();
            MatrixPass {
                error,
                work: work.used(),
                positions,
                occupancy: optimizer.occupied.sorted_cells(),
            }
        })
        .collect()
}

#[test]
fn sizeless_occupied_log_matches_snapshot() {
    let mut failures = 0;
    let mut successes = 0;
    for seed in 9000..9150 {
        let journal = trial(seed, false);
        let copy = trial(seed, true);
        assert_eq!(journal, copy, "seed {seed}");
        for (pass, state) in journal.into_iter().enumerate() {
            if state.error {
                failures += 1;
            } else {
                successes += 1;
            }
            println!(
                "TALA_SOURCE_SIZELESS_OCCUPANCY {}",
                serde_json::to_string(&(seed, pass, state)).unwrap()
            );
        }
    }
    assert!(failures > 0 && successes > 0);
}
