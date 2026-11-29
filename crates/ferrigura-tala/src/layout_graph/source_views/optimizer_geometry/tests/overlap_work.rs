// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_work_test.go.

use super::*;
use crate::go_rand::GoRand;

fn draw(rng: &mut GoRand, bound: usize) -> f64 {
    f64::from(u32::try_from(rng.int31n(bound)).unwrap())
}

fn random_optimizer_graph(rng: &mut GoRand, count: usize) -> GraphArena {
    let bounds = (0..count)
        .map(|_| {
            [
                10.0 + draw(rng, 120),
                10.0 + draw(rng, 90),
                draw(rng, 40) * 10.0 - 100.0,
                draw(rng, 40) * 10.0 - 100.0,
            ]
        })
        .collect::<Vec<_>>();
    let mut edges = Vec::new();
    let mut padding = Vec::new();
    for from in 0..count {
        for to in (from + 1)..count {
            if rng.int31n(4) == 0 {
                edges.push([from, to]);
                padding.push([draw(rng, 3) * 40.0, draw(rng, 3) * 40.0]);
            }
        }
    }
    let mut graph = arena(count, &edges);
    for (node, [width, height, x, y]) in bounds.into_iter().enumerate() {
        let body = &mut graph.ordered_graph.nodes[node];
        body.width = width;
        body.height = height;
        graph.node_state[node].top_left = Some(Point { x, y });
    }
    for (edge, [width, height]) in graph.ordered_graph.edges.iter_mut().zip(padding) {
        edge.min_width = width;
        edge.min_height = height;
    }
    graph.compute_cell_size(graph.root());
    graph
}

#[test]
fn source_optimizer_overlap_matches_stepped_at_every_original_limit() {
    let mut rng = GoRand::new(11);
    let mut outcomes = [0; 3];
    for trial in 0..500 {
        let count = 2 + rng.int31n(12);
        let graph = random_optimizer_graph(&mut rng, count);
        let node = rng.int31n(count);
        let point = Point {
            x: draw(&mut rng, 60) * 10.0 - 200.0,
            y: draw(&mut rng, 60) * 10.0 - 200.0,
        };
        let exceptions = (0..count)
            .filter(|_| rng.int31n(5) == 0)
            .collect::<Vec<_>>();
        let limit = if rng.int31n(2) == 0 {
            rng.int31n(60) as u64
        } else {
            u64::MAX
        };
        let work =
            || OptimizationWorkGuard::new(Cancellation::None, "LocalOptimize", limit).unwrap();
        let mut optimized = work();
        let mut stepped = work();
        let got = graph.optimizer_does_overlap(node, point, &exceptions, &mut optimized);
        let want = graph.scan_optimizer_overlap(graph.root(), node, point, &exceptions, |amount| {
            stepped
                .add(amount)
                .map_err(OptimizationError::into_layout_error)
        });
        assert_eq!(got, want, "trial {trial}");
        assert_eq!(optimized.used(), stepped.used(), "trial {trial}");
        let kind = match got {
            Err(Error::WorkLimit) => 0,
            Ok(true) => 1,
            Ok(false) => 2,
            unexpected => panic!("trial {trial}: unexpected {unexpected:?}"),
        };
        outcomes[kind] += 1;
        println!(
            "FERRIGURA_OPTIMIZER_OVERLAP {trial} {} {limit} {kind} {}",
            graph.ordered_graph.nodes[node].id,
            optimized.used()
        );
    }
    assert!(outcomes.into_iter().all(|count| count > 0));
}
