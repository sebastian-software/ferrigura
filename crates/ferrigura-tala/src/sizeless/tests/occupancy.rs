// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimizer_unoccupied,optimizer_work,sizeless_optimizer}_test.go.

use std::cell::Cell as Counter;

use super::*;
use crate::go_rand::fixture_legacy::LegacyRand;
use crate::limits::CancelReason;
use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PassState {
    seed: i64,
    pass: usize,
    limit: u64,
    failed: bool,
    positions: Vec<Cell>,
    occupied: Vec<(i32, i32, usize)>,
    work: u64,
}

fn sample(random: &mut LegacyRand) -> (Graph, Vec<Cell>) {
    let size = usize::try_from(2 + random.intn(10)).unwrap();
    let nodes = (0..size)
        .map(|node| {
            let width = 10 + u32::try_from(random.intn(120)).unwrap();
            let height = 10 + u32::try_from(random.intn(90)).unwrap();
            // The upstream helper gives every node intermediate geometry before
            // this named test replaces each position with a random raster location.
            let _ = random.intn(40);
            let _ = random.intn(40);
            crate::Node {
                id: (node + 1).to_string(),
                width: f64::from(width),
                height: f64::from(height),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rectangle".to_owned(),
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            }
        })
        .collect::<Vec<_>>();
    let mut edges = Vec::new();
    for (from, source) in nodes.iter().enumerate() {
        for target in nodes.iter().skip(from + 1) {
            if random.intn(4) == 0 {
                // Edge minimum dimensions are read only by the sized phase.
                let _ = random.intn(3);
                let _ = random.intn(3);
                edges.push(crate::Edge {
                    id: edges.len().to_string(),
                    source: source.id.clone(),
                    target: target.id.clone(),
                    source_arrow: false,
                    target_arrow: false,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                });
            }
        }
    }
    let positions = (0..size)
        .map(|_| {
            (
                i32::try_from(random.intn(12)).unwrap(),
                i32::try_from(random.intn(12)).unwrap(),
            )
        })
        .collect();
    (
        Graph {
            nodes,
            edges,
            direction: None,
        },
        positions,
    )
}

fn state(
    seed: i64,
    pass: usize,
    limit: u64,
    result: Result<(), Error>,
    positions: &[Cell],
    occupied: &HashMap<Cell, usize>,
    work: u64,
) -> PassState {
    let mut occupied = occupied
        .iter()
        .map(|(&(x, y), &node)| (x, y, node + 1))
        .collect::<Vec<_>>();
    occupied.sort_unstable();
    PassState {
        seed,
        pass,
        limit,
        failed: result.is_err(),
        positions: positions.to_vec(),
        occupied,
        work,
    }
}

fn pass_with_snapshot(
    optimizer: &mut SizelessOptimizer<'_>,
    positions: &mut [Cell],
    rng: &mut GoRand,
    work: &mut Work<'_>,
) -> Result<(), Error> {
    let mut saved = Vec::new();
    capture_optimizer_bodies(positions.iter().copied(), &mut saved, work)?;
    work.steps(optimizer.occupied.len())?;
    let map = optimizer.occupied.clone();
    let result = optimize_pass(
        &optimizer.cost,
        positions,
        1.5,
        rng,
        &mut OccupiedCells {
            cells: &mut optimizer.occupied,
            log: None,
        },
        work,
    )
    .and_then(|()| work.finish());
    if result.is_err() {
        positions.copy_from_slice(&saved);
        optimizer.occupied.clear();
        optimizer.occupied.extend(map);
    }
    result
}

#[test]
fn sizeless_occupied_journal_matches_cloned_snapshots_for_the_source_corpus() {
    let mut passed = 0;
    let mut failed = 0;
    let mut recovered = 0;
    let mut receipt = 0xcbf2_9ce4_8422_2325_u64;
    for seed in 9000..9150 {
        let mut random = LegacyRand::new(seed);
        let (graph, mut positions) = sample(&mut random);
        let adjacency = placement_adjacency(&graph).unwrap();
        let mut journal = SizelessOptimizer::new(simple_grid_cost(&graph, &adjacency), &positions);
        let mut snapshot = SizelessOptimizer::new(simple_grid_cost(&graph, &adjacency), &positions);
        let mut positions_copy = positions.clone();
        let mut rng = GoRand::new(seed);
        let mut rng_copy = GoRand::new(seed);
        let mut previous_failed = false;
        for pass in 0..6 {
            let limit = if random.intn(3) == 0 {
                random.intn(3000)
            } else {
                u64::MAX
            };
            let before = positions.clone();
            let occupied_before = journal.occupied.clone();
            let mut work = SizelessOptimizer::pass_work(Cancellation::None, limit).unwrap();
            let mut work_copy = SizelessOptimizer::pass_work(Cancellation::None, limit).unwrap();
            let result = journal.pass_guarded(&mut positions, 1.5, &mut rng, &mut work);
            let copy_result = pass_with_snapshot(
                &mut snapshot,
                &mut positions_copy,
                &mut rng_copy,
                &mut work_copy,
            );
            assert_eq!(result, copy_result, "seed {seed}, pass {pass}");
            assert_eq!(
                work.0.used(),
                work_copy.0.used(),
                "seed {seed}, pass {pass}"
            );

            let row = state(
                seed,
                pass,
                limit,
                result,
                &positions,
                &journal.occupied,
                work.0.used(),
            );
            let row_copy = state(
                seed,
                pass,
                limit,
                copy_result,
                &positions_copy,
                &snapshot.occupied,
                work_copy.0.used(),
            );
            assert_eq!(row, row_copy, "seed {seed}, pass {pass}");
            if row.failed {
                assert_eq!(positions, before);
                assert_eq!(journal.occupied, occupied_before);
                failed += 1;
            } else {
                passed += 1;
                if previous_failed {
                    recovered += 1;
                }
            }
            previous_failed = row.failed;

            for byte in serde_json::to_vec(&row).unwrap() {
                receipt = (receipt ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!((failed, passed, recovered), (138, 762, 76));
    // The pinned unmodified Go optimizer emits these same 900 states.
    assert_eq!(receipt, 0x194a_753e_c3ec_f998);
}

#[test]
fn sizeless_early_guard_cancellation_preserves_the_occupied_nodes() {
    let mut graph = simple_optimizer_graph();
    graph.nodes.truncate(2);
    graph.edges.truncate(1);
    for node in &mut graph.nodes {
        node.width = 10.0;
        node.height = 10.0;
    }
    let adjacency = placement_adjacency(&graph).unwrap();
    let mut positions = [(0, 0), (2, 0)];
    let original = positions;
    let mut optimizer = SizelessOptimizer::new(simple_grid_cost(&graph, &adjacency), &positions);
    let polls = Counter::new(0);
    let cancel = || {
        polls.set(polls.get() + 1);
        (polls.get() > 1).then_some(CancelReason::Cancelled)
    };
    let mut work =
        SizelessOptimizer::pass_work(Cancellation::Poll(&cancel), MAX_OPTIMIZATION_WORK).unwrap();

    let result = optimizer.pass_guarded(&mut positions, 0.0, &mut GoRand::new(1), &mut work);
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(work.0.location(), "sizelessOptimizer.optimize");
    assert_eq!(work.0.used(), 0);
    assert_eq!(polls.get(), 2);
    assert_eq!(positions, original);
    assert_eq!(optimizer.occupied.len(), graph.nodes.len());
    for (node, position) in positions.iter().enumerate() {
        assert_eq!(optimizer.occupied.get(position), Some(&node));
    }
}
