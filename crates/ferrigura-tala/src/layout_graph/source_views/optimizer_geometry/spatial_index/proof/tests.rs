// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::{
    go_rand::GoRand,
    layout_graph::{
        LayoutEdge, LayoutNode, Shape, source_views::cluster_optimization::source_mul_add,
    },
};

mod legacy_fill;
mod sized_move;

#[test]
fn source_find_closest_unoccupied_matches_legacy() {
    let mut rng = GoRand::new(23);
    let mut budget = 0;
    let mut successes = 0;
    let mut counted = 0;
    for trial in 0..1500 {
        let cell = [5.0, 10.0, 20.0, 30.0, 7.0][rng.int31n(5)];
        let size = 2 + rng.int31n(18);
        let mut graph = spacing_graph(&mut rng, size, cell);
        let view = graph.root();
        let node = rng.int31n(size);
        let origin = graph.node_state[node]
            .top_left
            .get_or_insert(Point { x: 0.0, y: 0.0 });
        let origin = *origin;
        let fixed_origin = (rng.int31n(4) == 0).then(|| random_point(&mut rng, 30, 10.0, -200.0));
        let mut spatial = OptimizerSpatialIndex::default();
        spatial.rebuild(&graph, view, &mut work(u64::MAX)).unwrap();
        let limit = match rng.int31n(3) {
            0 => rng.int31n(3000) as u64,
            1 => rng.int31n(60_000) as u64,
            _ => u64::MAX,
        };
        let mut guard = work(limit);
        let mut legacy_guard = work(limit);
        let checked = rng.int31n(2) == 0;
        let mut offsets = CheckedOffsets::default();
        let mut legacy_offsets = CheckedOffsets::default();
        for call in 0..2 {
            let mut median = random_point(&mut rng, 80, 5.0, -200.0);
            if rng.int31n(3) == 0 {
                median = origin;
            }
            let minimize_self = rng.int31n(5) != 0;
            let incidence = &mut graph.ordered_graph.nodes[node].incident_edges;
            if call == 1 && !incidence.is_empty() && rng.int31n(2) == 0 {
                incidence.pop();
            }
            let request = NearestPlacement {
                view,
                node,
                median,
                fixed_origin,
                minimize_self,
            };
            let actual = spatial
                .closest_unoccupied(&graph, request, checked.then_some(&mut offsets), &mut guard)
                .map_err(GuardedOptimizerError::into_layout_error);
            let legacy = spatial
                .walk_nearest(
                    &graph,
                    request,
                    checked.then_some(&mut legacy_offsets),
                    &mut legacy_guard,
                    false,
                )
                .map_err(GuardedOptimizerError::into_layout_error)
                .and_then(|distance| distance.ok_or(Error::UnsupportedGraph));
            assert_eq!(actual, legacy, "trial {trial}, call {call}");
            assert_eq!(
                guard.used(),
                legacy_guard.used(),
                "trial {trial}, call {call}"
            );
            assert_eq!(
                offsets.len(),
                legacy_offsets.len(),
                "trial {trial}, call {call}"
            );
            for (actual, expected) in offsets.points().iter().zip(legacy_offsets.points()) {
                assert_eq!(
                    [actual.x.to_bits(), actual.y.to_bits()],
                    [expected.x.to_bits(), expected.y.to_bits()],
                    "trial {trial}, call {call}"
                );
            }
            match actual {
                Ok(_) => {
                    successes += 1;
                    counted += usize::from(spatial.counted_for(&graph, view, node));
                }
                Err(Error::WorkLimit) => {
                    budget += 1;
                    break;
                }
                Err(Error::UnsupportedGraph) => break,
                Err(error) => panic!("trial {trial}, call {call}: {error}"),
            }
        }
    }
    assert!(successes > 0 && budget > 0 && counted > 0);
}

#[test]
fn closest_search_preserves_the_first_signed_zero_offset() {
    let mut graph = spacing_graph(&mut GoRand::new(0), 1, 10.0);
    let view = graph.root();
    graph.node_state[0].top_left = Some(Point { x: 200.0, y: 200.0 });
    let mut index = OptimizerSpatialIndex::default();
    index.rebuild(&graph, view, &mut work(u64::MAX)).unwrap();
    let mut checked = CheckedOffsets::default();
    assert!(checked.register(Point { x: -0.0, y: 0.0 }).unwrap());
    let distance = index
        .closest_unoccupied(
            &graph,
            NearestPlacement {
                view,
                node: 0,
                median: Point { x: 0.0, y: 0.0 },
                fixed_origin: None,
                minimize_self: false,
            },
            Some(&mut checked),
            &mut work(u64::MAX),
        )
        .unwrap();
    assert_eq!(distance, 1);
    assert_eq!(checked.len(), 2);
    assert_eq!(checked.points()[0].x.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(checked.points()[1], Point { x: 10.0, y: 0.0 });
}

#[test]
fn source_scan_table_matches_overlap_scan() {
    let mut rng = GoRand::new(5);
    let mut overlaps = 0;
    let mut clear = 0;
    for trial in 0..400 {
        let size = 2 + rng.int31n(14);
        let mut graph = spacing_graph(&mut rng, size, 10.0);
        let node = rng.int31n(size);
        graph.node_state[node]
            .top_left
            .get_or_insert(Point { x: 0.0, y: 0.0 });
        let view = graph.root();
        let mut table = ScanTable::default();
        assert!(table.build(&graph, view, node));
        for _ in 0..60 {
            let point = Point {
                x: (rng.int31n(120) as f64) * 5.0 - 300.0 + rng.int31n(3) as f64 / 2.0,
                y: (rng.int31n(120) as f64) * 5.0 - 300.0,
            };
            let cases = [&[][..], &[node][..]];
            for (exceptions, (hit, work, complete)) in
                cases.into_iter().zip(table_at(&mut table, &graph, point))
            {
                let mut charged = 0;
                let expected =
                    graph.scan_optimizer_overlap(view, node, point, exceptions, |units| {
                        charged += units;
                        Ok(())
                    });
                assert_eq!(complete, expected.is_ok(), "trial {trial}, {point:?}");
                assert_eq!(hit, expected.unwrap(), "trial {trial}, {point:?}");
                assert_eq!(charged, work, "trial {trial}, {point:?}");
                if hit {
                    overlaps += 1;
                } else {
                    clear += 1;
                }
            }
        }
    }
    assert!(overlaps > 0 && clear > 0);
}

#[test]
fn source_fill_placement_points_large_nodes_matches_legacy() {
    let mut rng = GoRand::new(41);
    let mut budget = 0;
    let mut successes = 0;
    for trial in 0..300 {
        let cell = [3.0, 5.0, 10.0, 20.0][rng.int31n(4)];
        let size = 2 + rng.int31n(6);
        let mut graph = spacing_graph(&mut rng, size, cell);
        let node = rng.int31n(size);
        graph.node_state[node]
            .top_left
            .get_or_insert(Point { x: 0.0, y: 0.0 });
        let fixed_origin = (rng.int31n(3) == 0).then(|| random_point(&mut rng, 20, 10.0, -100.0));
        if rng.int31n(4) == 0 {
            mark_herd(&mut graph, node);
        }
        let mut counted = SizedCandidatesScratch::default();
        let mut stepped = SizedCandidatesScratch::default();
        let limit = if rng.int31n(2) == 0 {
            rng.int31n(30_000) as u64
        } else {
            u64::MAX
        };
        let mut counted_guard = work(limit);
        let mut stepped_guard = work(limit);
        for call in 0..3 {
            let median = Point {
                x: rng.int31n(60) as f64 * 5.0 - 150.0 + rng.int31n(4) as f64 / 4.0,
                y: rng.int31n(60) as f64 * 5.0 - 150.0,
            };
            let request = SizedCandidateRequest {
                view: graph.root(),
                node,
                median,
                fixed_origin,
                nearest: rng.int31n(6) as i32,
                minimize_self: rng.int31n(4) != 0,
            };
            let actual = counted
                .generate(&graph, request, &mut counted_guard)
                .map(|points| &*points);
            let before = stepped.generate_stepped(&graph, request, &mut stepped_guard);
            assert_eq!(
                counted_guard.used(),
                stepped_guard.used(),
                "trial {trial}, call {call}"
            );
            match (actual, before) {
                (Ok(actual), Ok(before)) => {
                    assert_eq!(actual.len(), before.len(), "trial {trial}, call {call}");
                    for (actual, before) in actual.iter().zip(before) {
                        assert_eq!(
                            [actual.x.to_bits(), actual.y.to_bits()],
                            [before.x.to_bits(), before.y.to_bits()],
                            "trial {trial}, call {call}"
                        );
                    }
                    assert_eq!(
                        counted.retained_count(),
                        stepped.retained_count(),
                        "trial {trial}, call {call}"
                    );
                    successes += 1;
                }
                (Err(actual), Err(before)) => {
                    assert_eq!(actual, before, "trial {trial}, call {call}");
                    budget += 1;
                    break;
                }
                (actual, before) => {
                    panic!("trial {trial}, call {call}: {actual:?} versus {before:?}")
                }
            }
        }
    }
    assert!(successes > 0 && budget > 0);
}

#[test]
fn source_optimizer_reused_scorer_matches_scalar_edge_length() {
    use crate::{
        layout_graph::source_views::scoring::{PositionedScoreSweep, SourceEdgeLengthOptions},
        limits::Cancellation,
    };

    let mut rng = GoRand::new(17);
    let options = SourceEdgeLengthOptions::POSITIONED;
    let mut fingerprint = 0xcbf2_9ce4_8422_2325u64;
    let trace = std::env::var_os("TALA_TRACE_OPTIMIZER_SCORER").is_some();
    for trial in 0..300 {
        let size = 2 + rng.int31n(10);
        let mut graph = spacing_graph(&mut rng, size, 10.0);
        for state in &mut graph.node_state {
            if state.top_left.is_none() {
                state.top_left = Some(random_point(&mut rng, 50, 10.0, -150.0));
            }
        }
        let node = rng.int31n(size);
        let mut scorer = PositionedScoreSweep::new(node, options);
        for attempt in 0..4 {
            graph.node_state[node].top_left = Some(random_point(&mut rng, 50, 10.0, -150.0));
            let score = scorer.score(&mut graph, Cancellation::None, None).unwrap();
            let scalar = graph
                .source_node_edge_length(node, options, Cancellation::None)
                .unwrap();
            assert_eq!(
                score.to_bits(),
                scalar.to_bits(),
                "trial {trial}, move {attempt}"
            );
            let id = graph.ordered_graph.nodes[node].id;
            let row = format!("{trial} {attempt} {id} {:016x}", score.to_bits());
            for byte in row.bytes().chain(*b"\n") {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            if trace {
                println!("TALA_SOURCE_OPTIMIZER_SCORER {row}");
            }
        }
    }
    if cfg!(target_arch = "aarch64") {
        assert_eq!(fingerprint, 0x16db_2bd8_12b6_2ef2);
    } else if cfg!(target_arch = "x86_64") {
        assert_eq!(fingerprint, 0x498d_5e31_da1f_a0e7);
    }
}

fn spacing_graph(rng: &mut GoRand, size: usize, cell: f64) -> GraphArena {
    let mut nodes = Vec::new();
    let mut positions = Vec::new();
    let mut spacing = Vec::new();
    let mut edges = Vec::new();
    for slot in 0..size {
        let mut width = 10.0 + rng.int31n(160) as f64;
        let mut height = 10.0 + rng.int31n(120) as f64;
        if rng.int31n(3) == 0 {
            width += rng.int31n(8) as f64 / 8.0;
            height = source_mul_add(0.3, rng.int31n(4) as f64, height);
        }
        let point = random_point(rng, 50, 10.0, -150.0);
        let mut shape = Shape::Square;
        let mut margin = [0.0; 4];
        let mut loop_offsets = None;
        match rng.int31n(6) {
            0 => {
                let side = [1, 3, 0, 2][rng.int31n(4)];
                let label_width = 5.0 + rng.int31n(40) as f64;
                let label_height = 5.0 + rng.int31n(30) as f64;
                margin[side] = if side % 2 == 0 {
                    label_width
                } else {
                    label_height
                } + 10.0;
            }
            1 => {
                let mut offsets = [None; 9];
                let side = rng.int31n(8);
                offsets[side] = Some(10.0 + rng.int31n(60) as f64);
                loop_offsets = Some(std::boxed::Box::new(offsets));
            }
            2 => shape = Shape::Table,
            _ => {}
        }
        positions.push((rng.int31n(8) != 0).then_some(point));
        spacing.push((margin, loop_offsets));
        nodes.push(LayoutNode {
            id: (slot + 1) as i64,
            input_index: slot,
            absolute_id: (slot + 1).to_string(),
            parent: None,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape,
            width,
            height,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        });
    }
    for from in 0..size {
        for to in (from + 1)..size {
            if rng.int31n(4) == 0 {
                let slot = edges.len();
                nodes[from].incident_edges.push(slot);
                nodes[to].incident_edges.push(slot);
                edges.push(LayoutEdge {
                    id: -((slot + 1) as i64),
                    absolute_id: slot.to_string(),
                    from,
                    to,
                    source_arrow: false,
                    target_arrow: false,
                    reversed_for_layout: false,
                    min_width: rng.int31n(3) as f64 * 40.0,
                    min_height: rng.int31n(3) as f64 * 30.0,
                    label: None,
                    is_curve: false,
                    border_radius: None,
                });
            }
        }
    }
    let mut graph = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes,
        edges,
    });
    let view = graph.root();
    graph.view_mut(view).cell_size = cell;
    for ((state, top_left), (margin, offsets)) in
        graph.node_state.iter_mut().zip(positions).zip(spacing)
    {
        state.top_left = top_left;
        state.margin = margin;
        state.raw_loop_offsets = offsets;
    }
    graph
}

fn random_point(rng: &mut GoRand, domain: usize, step: f64, base: f64) -> Point {
    Point {
        x: rng.int31n(domain) as f64 * step + base,
        y: rng.int31n(domain) as f64 * step + base,
    }
}

fn work(limit: u64) -> OptimizationWorkGuard<'static> {
    OptimizationWorkGuard::uncancellable("LocalOptimize", limit)
}
