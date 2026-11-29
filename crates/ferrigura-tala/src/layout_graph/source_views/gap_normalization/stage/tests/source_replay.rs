// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/gap_noop_replay_test.go.

use super::*;
use crate::go_rand::GoRand;

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

fn replay_graph(seed: i64, with_container: bool) -> GraphArena {
    let mut rng = GoRand::new(seed);
    let mut bounds = Vec::new();
    for row in 0..6 {
        for column in 0..8 {
            let width = 20.0 + draw(&mut rng, 40);
            let height = 20.0 + draw(&mut rng, 40);
            let x = f64::from(column * 400) + draw(&mut rng, 3) * 10.0;
            let y = f64::from(row * 400) + draw(&mut rng, 3) * 10.0;
            bounds.push([x, y, width, height]);
        }
    }
    let mut edges = Vec::new();
    for _ in 0..8 {
        let first = rng.int31n(bounds.len());
        let second = rng.int31n(bounds.len());
        if first != second {
            edges.push([first, second]);
        }
    }
    let container = bounds.len();
    if with_container {
        bounds.push([4050.0, 50.0, 1300.0, 200.0]);
        for index in 0..3 {
            bounds.push([4100.0 + f64::from(index) * 600.0, 100.0, 30.0, 30.0]);
        }
        edges.push([container + 1, container + 2]);
    }
    let mut graph = positioned(&bounds, &edges);
    let root = graph.root();
    if with_container {
        graph.node_state[container].is_container = true;
        for child in (container + 1)..bounds.len() {
            graph.ordered_graph.nodes[child].parent = Some(container);
            graph
                .containers_mut(root)
                .entry(Some(container))
                .or_default()
                .push(child);
        }
    }
    graph.compute_cell_size(root);
    graph
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    changed: bool,
    work: i64,
    positions: Vec<[u64; 4]>,
}

fn normalize(mut graph: GraphArena, replay: bool) -> Outcome {
    let view = graph.root();
    let cancellation = Cancellation::None;
    let mut work = WorkGuard::new(cancellation, "GapReplayTest", MAX_TRANSACTION_WORK).unwrap();
    let changed = graph
        .normalize_source_gaps_with_guard(view, cancellation, &mut work, replay)
        .unwrap();
    let positions = graph
        .view(view)
        .nodes
        .iter()
        .map(|&node| {
            let area = body(&graph, node).unwrap();
            [area.x, area.y, area.width, area.height].map(f64::to_bits)
        })
        .collect();
    Outcome {
        changed,
        work: work.used(),
        positions,
    }
}

#[test]
fn source_gap_replay_matches_the_original_baseline_geometries_and_work() {
    for with_container in [false, true] {
        for seed in 1..=8 {
            let baseline = normalize(replay_graph(seed, with_container), false);
            let replay = normalize(replay_graph(seed, with_container), true);
            assert_eq!(replay, baseline, "container {with_container}, seed {seed}");
            println!(
                "FERRIGURA_GAP_REPLAY {with_container} {seed} {} {} {}",
                baseline.changed,
                baseline.work,
                serde_json::to_string(&baseline.positions).unwrap()
            );
        }
    }
}
