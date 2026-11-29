// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_work_test.go.

use super::*;
use crate::layout_graph::source_views::LongDistanceNeighborRequirements;

#[test]
fn source_fill_placement_points_matches_pinned_legacy_order_and_work() {
    let mut rng = GoRand::new(7);
    let mut successes = 0;
    let mut failures = 0;
    let trace = std::env::var_os("TALA_LEGACY_FILL_TRACE").is_some();
    let mut receipts = include_str!("legacy-fill-receipts.txt").lines();
    for trial in 0..300 {
        let size = 2 + rng.int31n(8);
        let mut graph = random_optimizer_graph(&mut rng, size);
        let view = graph.root();
        let fixed_origin = (rng.int31n(3) == 0).then(|| random_point(&mut rng, 20, 10.0, -100.0));
        let node = rng.int31n(size);
        let has_requirements = rng.int31n(3) == 0;
        if has_requirements {
            add_fixture_requirements(&mut rng, &mut graph, node, size);
        }
        let herd = rng.int31n(4) == 0;
        if herd {
            mark_herd(&mut graph, node);
        }
        let limit = if rng.int31n(2) == 0 {
            rng.int31n(4000) as u64
        } else {
            u64::MAX
        };
        let mut guard = work(limit);
        let mut stepped_guard = work(limit);
        let mut scratch = SizedCandidatesScratch::default();
        let mut stepped = SizedCandidatesScratch::default();
        let mut witness = FillWitness::new();
        witness.start(trial, &graph, node, fixed_origin, has_requirements, limit);
        for call in 0..4 {
            let request = SizedCandidateRequest {
                view,
                node,
                median: random_point(&mut rng, 60, 5.0, -150.0),
                fixed_origin,
                nearest: rng.int31n(4) as i32,
                minimize_self: rng.int31n(4) != 0,
            };
            let actual = scratch
                .generate(&graph, request, &mut guard)
                .map(|points| &*points)
                .map_err(GuardedOptimizerError::into_layout_error);
            let legacy = stepped
                .generate_stepped(&graph, request, &mut stepped_guard)
                .map_err(GuardedOptimizerError::into_layout_error);
            assert_eq!(
                guard.used(),
                stepped_guard.used(),
                "trial {trial}, call {call}"
            );
            let status = match (actual.as_deref(), legacy) {
                (Ok(actual), Ok(legacy)) => {
                    assert_eq!(actual.len(), legacy.len(), "trial {trial}, call {call}");
                    for (point, before) in actual.iter().zip(legacy) {
                        assert_eq!(
                            [point.x.to_bits(), point.y.to_bits()],
                            [before.x.to_bits(), before.y.to_bits()],
                            "trial {trial}, call {call}",
                        );
                    }
                    successes += 1;
                    0
                }
                (Err(Error::WorkLimit), Err(Error::WorkLimit)) => {
                    failures += 1;
                    1
                }
                (actual, legacy) => {
                    panic!("trial {trial}, call {call}: {actual:?} versus {legacy:?}")
                }
            };
            witness.record(call, request, guard.used(), status, actual.ok());
            let retained = scratch.retained_count();
            if status == 0 {
                assert_eq!(
                    retained,
                    stepped.retained_count(),
                    "trial {trial}, call {call}"
                );
            }
            witness.add([retained as u64]);
            if status != 0 {
                break;
            }
        }
        let record = witness.report(trial);
        if trace {
            println!("TALA_SOURCE_LEGACY_FILL {record}");
        }
        assert_eq!(Some(record.as_str()), receipts.next(), "trial {trial}");
    }
    assert!(receipts.next().is_none());
    assert!(successes > 0 && failures > 0);
}

fn add_fixture_requirements(rng: &mut GoRand, graph: &mut GraphArena, node: usize, size: usize) {
    let requirements = &mut graph.node_state[node].long_distance_neighbors;
    for other in 0..size {
        if other != node && rng.int31n(2) == 0 {
            requirements.insert(
                other,
                LongDistanceNeighborRequirements {
                    edge_count: 3,
                    max_width: rng.int31n(200) as i64,
                    max_height: rng.int31n(200) as i64,
                },
            );
        }
    }
}

fn random_optimizer_graph(rng: &mut GoRand, size: usize) -> GraphArena {
    let mut nodes = Vec::with_capacity(size);
    let mut positions = Vec::with_capacity(size);
    for slot in 0..size {
        let width = (10 + rng.int31n(120)) as f64;
        let height = (10 + rng.int31n(90)) as f64;
        positions.push(random_point(rng, 40, 10.0, -100.0));
        nodes.push(LayoutNode {
            id: (slot + 1) as i64,
            input_index: slot,
            absolute_id: (slot + 1).to_string(),
            parent: None,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape: Shape::Square,
            width,
            height,
            label: None,
            desired_width: None,
            desired_height: None,
            fixed_top_left: None,
            packing_decoration: Default::default(),
        });
    }
    let mut edges = Vec::new();
    for from in 0..size {
        for to in from + 1..size {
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
                    min_width: (rng.int31n(3) * 40) as f64,
                    min_height: (rng.int31n(3) * 40) as f64,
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
    graph.compute_cell_size(view);
    for (state, position) in graph.node_state.iter_mut().zip(positions) {
        state.top_left = Some(position);
    }
    graph
}

struct FillWitness {
    digest: u64,
    calls: usize,
    limits: u64,
    points: usize,
}

impl FillWitness {
    fn new() -> Self {
        Self {
            digest: 0xcbf2_9ce4_8422_2325,
            calls: 0,
            limits: 0,
            points: 0,
        }
    }

    fn add(&mut self, words: impl IntoIterator<Item = u64>) {
        for word in words {
            self.digest = (self.digest ^ word).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn point(&mut self, point: Option<Point>) {
        if let Some(point) = point {
            self.add([1, point.x.to_bits(), point.y.to_bits()]);
        } else {
            self.add([0]);
        }
    }

    fn start(
        &mut self,
        trial: usize,
        graph: &GraphArena,
        node: usize,
        fixed_origin: Option<Point>,
        has_requirements: bool,
        limit: u64,
    ) {
        let view = graph.view(graph.root());
        let nodes = &graph.ordered_graph.nodes;
        self.add([
            trial as u64,
            view.nodes.len() as u64,
            view.edges.len() as u64,
            view.cell_size.to_bits(),
            nodes[node].id as u64,
            limit,
        ]);
        self.point(fixed_origin);
        for &slot in &view.nodes {
            let body = &nodes[slot];
            self.add([body.id as u64, body.width.to_bits(), body.height.to_bits()]);
            self.point(graph.node_state[slot].top_left);
        }
        for &slot in &view.edges {
            let edge = &graph.ordered_graph.edges[slot];
            self.add([
                nodes[edge.from].id as u64,
                nodes[edge.to].id as u64,
                edge.min_width as u64,
                edge.min_height as u64,
            ]);
        }
        let state = &graph.node_state[node];
        let requirements = &state.long_distance_neighbors;
        self.add([
            u64::from(state.herd.is_some()),
            u64::from(has_requirements),
            requirements.len() as u64,
        ]);
        for &other in &view.nodes {
            if let Some(required) = requirements.get(&other) {
                self.add([
                    nodes[other].id as u64,
                    required.edge_count as u64,
                    required.max_width as u64,
                    required.max_height as u64,
                ]);
            }
        }
    }

    fn record(
        &mut self,
        call: u64,
        request: SizedCandidateRequest,
        work: u64,
        status: u64,
        points: Option<&[Point]>,
    ) {
        let points = points.unwrap_or_default();
        self.calls += 1;
        self.limits += status;
        self.points += points.len();
        self.add([
            call,
            f64::from(request.nearest).to_bits(),
            u64::from(request.minimize_self),
            work,
            status,
            points.len() as u64,
        ]);
        self.point(Some(request.median));
        for point in points {
            self.add([point.x.to_bits(), point.y.to_bits()]);
        }
    }

    fn report(self, trial: usize) -> String {
        format!(
            "{trial} calls={} limited={} points={} digest={:016x}",
            self.calls, self.limits, self.points, self.digest,
        )
    }
}
