// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/moves_reuse_test.go.

use super::*;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;

const FRACTIONS: [f64; 7] = [0.0, 0.0, 0.0, 0.1, 0.3, 1.0 / 3.0, 0.7];

fn draw(rng: &mut GoRand, limit: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(limit)).unwrap())
}

fn coordinate(rng: &mut GoRand, cells: usize, step: f64) -> f64 {
    draw(rng, cells) * step + FRACTIONS[rng.int31n(FRACTIONS.len())]
}

fn edges(rng: &mut GoRand, count: usize, draws: usize) -> Vec<[usize; 2]> {
    (0..draws)
        .map(|_| [rng.int31n(count), rng.int31n(count)])
        .filter(|[from, to]| from != to)
        .collect()
}

fn graph(rows: &[[f64; 4]], edges: &[[usize; 2]], parent: Option<usize>) -> GraphArena {
    let mut graph = arena(rows.len(), edges);
    let view = graph.root();
    for (node, &[x, y, width, height]) in rows.iter().enumerate() {
        graph.node_state[node].top_left = Some(Point { x, y });
        let raw = &mut graph.ordered_graph.nodes[node];
        raw.width = width;
        raw.height = height;
    }
    for edge in &mut graph.ordered_graph.edges {
        edge.target_arrow = false;
    }
    if let Some(parent) = parent {
        let child = rows.len() - 1;
        graph.containers_mut(view).get_mut(&None).unwrap().pop();
        graph.containers_mut(view).insert(Some(parent), vec![child]);
        let raw = &mut graph.ordered_graph.nodes[child];
        raw.id = 100;
        raw.parent = Some(parent);
        graph.node_state[parent].is_container = true;
    }
    graph.compute_cell_size(view);
    graph
}

#[test]
fn original_compaction_move_retains_duplicate_candidate_work_and_outcomes() {
    for seed in 1..=200 {
        for sized in [false, true] {
            let mut rng = GoRand::new(seed);
            let rows = (0..8)
                .map(|_| {
                    [
                        coordinate(&mut rng, 6, 40.0),
                        coordinate(&mut rng, 6, 40.0),
                        20.0,
                        20.0,
                    ]
                })
                .collect::<Vec<_>>();
            let edges = edges(&mut rng, 8, 10);
            let mut graph = graph(&rows, &edges, None);
            let view = graph.root();
            let original = graph.node_state[0].top_left.unwrap();
            let mut points = Vec::new();
            for _ in 0..(3 + rng.int31n(6)) {
                let point = Point {
                    x: coordinate(&mut rng, 8, 20.0),
                    y: coordinate(&mut rng, 8, 20.0),
                };
                points.push(point);
                while rng.int31n(3) == 0 {
                    points.push(point);
                }
            }
            points.extend([original, original]);
            let cancellation = Cancellation::None;
            let sweep = NodeSweep {
                geometry: AxisGeometry {
                    axis: CompactionAxis::Horizontal,
                    include_sizes: sized,
                },
                factor: 1.0,
                behind: &[],
                abductions: None,
                cancellation,
            };
            let mut guard =
                OptimizationWorkGuard::new(cancellation, "MoveTest", MAX_OPTIMIZATION_WORK_UNITS)
                    .unwrap();
            let moved = graph
                .move_source_compaction_node(
                    view,
                    0,
                    &points,
                    &sweep,
                    &mut guard,
                    &mut GraphArena::score_source_compaction,
                )
                .unwrap();
            let point = graph.node_state[0].top_left.unwrap();
            println!(
                "FERRIGURA_COMPACTION_BASELINE_MOVE {seed} {sized} {moved} {:016x} {:016x} {}",
                point.x.to_bits(),
                point.y.to_bits(),
                guard.used()
            );
        }
    }
}

#[test]
fn original_compaction_group_shifts_preserve_order_and_fractional_positions() {
    for seed in 1..=120 {
        for horizontal in [false, true] {
            for sized in [false, true] {
                let mut rng = GoRand::new(seed);
                let mut cells = [0; 36];
                for i in 0..cells.len() {
                    let j = rng.int31n(i + 1);
                    cells[i] = cells[j];
                    cells[j] = i32::try_from(i).unwrap();
                }
                let count = 6 + rng.int31n(8);
                let mut rows = cells[..count]
                    .iter()
                    .map(|&cell| {
                        let width = 20.0 + draw(&mut rng, 40);
                        let height = 20.0 + draw(&mut rng, 40);
                        let x =
                            f64::from(cell % 6) * 120.0 + FRACTIONS[rng.int31n(FRACTIONS.len())];
                        let y =
                            f64::from(cell / 6) * 120.0 + FRACTIONS[rng.int31n(FRACTIONS.len())];
                        [x, y, width, height]
                    })
                    .collect::<Vec<_>>();
                let parent = (rng.int31n(2) == 0).then(|| {
                    let parent = rng.int31n(count);
                    let [x, y, _, _] = rows[parent];
                    rows.push([x + 2.0, y + 2.0, 4.0, 4.0]);
                    parent
                });
                let draws = count + rng.int31n(count);
                let edges = edges(&mut rng, count, draws);
                let mut graph = graph(&rows, &edges, parent);
                let view = graph.root();
                let geometry = AxisGeometry {
                    axis: if horizontal {
                        CompactionAxis::Horizontal
                    } else {
                        CompactionAxis::Vertical
                    },
                    include_sizes: sized,
                };
                let cancellation = Cancellation::None;
                let behind = graph
                    .compaction_visibility(view, geometry, cancellation)
                    .unwrap();
                let factor = source_mul_add(draw(&mut rng, 3), 0.7, 1.0);
                graph
                    .inflate_compaction_axis(view, geometry, factor, &behind, false)
                    .unwrap();
                let options = ShiftOptions {
                    geometry,
                    factor,
                    behind: &behind,
                    edge_abductions: None,
                    cancellation,
                };
                let mut outcomes = Vec::new();
                for _ in 0..6 {
                    let changed = graph
                        .shift_compaction_subgraphs(
                            view,
                            options,
                            &mut GraphArena::score_source_compaction,
                        )
                        .unwrap();
                    outcomes.push(changed);
                    if !changed {
                        break;
                    }
                }
                let geometry = graph
                    .view(view)
                    .nodes
                    .iter()
                    .flat_map(|&node| {
                        let point = graph.node_state[node].top_left.unwrap();
                        [point.x.to_bits(), point.y.to_bits()]
                    })
                    .collect::<Vec<_>>();
                println!(
                    "FERRIGURA_COMPACTION_BASELINE_SHIFT {seed} {horizontal} {sized} {} {}",
                    serde_json::to_string(&outcomes).unwrap(),
                    serde_json::to_string(&geometry).unwrap()
                );
            }
        }
    }
}
