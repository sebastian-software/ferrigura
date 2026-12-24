// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_fastpath_test.go.

use super::super::super::{
    intersections::{PortIndex, source_proximity},
    ports::SourceOvg,
};
use super::*;
use crate::fast_hash::FastHashMap;

const UNLIMITED: u64 = MAX_OVG_WORK;

#[derive(Clone, Copy)]
struct Limits {
    work: u64,
    stage: Option<u64>,
}

fn draw_limits(random: &mut GoRand, work: u64, with_stage: bool) -> Limits {
    let shared = random.int31n(2) == 0;
    let stage = random.int31n(2 * work as usize + 1) as u64;
    Limits {
        work,
        stage: (shared && with_stage).then_some(stage),
    }
}

fn int63n(random: &mut GoRand, limit: u64) -> u64 {
    let maximum = (1 << 63) - 1 - (1 << 63) % limit;
    loop {
        let value = random.int63();
        if limit.is_power_of_two() {
            return value & (limit - 1);
        }
        if value <= maximum {
            return value % limit;
        }
    }
}

fn guard(
    context: Cancellation<'_>,
    limits: Limits,
    literal: bool,
) -> (SourceOvgBuild<'_>, SourceRouteGuard<'_>) {
    let stage = SourceRouteGuard::new(context, limits.stage.unwrap_or(u64::MAX)).unwrap();
    let caps = OvgBuildLimits {
        work: limits.work,
        ..Default::default()
    };
    let mut work = if limits.stage.is_some() {
        SourceOvgBuild::new(context, caps, &stage).unwrap()
    } else {
        SourceOvgBuild::without_stage(context, caps).unwrap()
    };
    work.literal_steps = literal;
    (work, stage)
}

fn setup(context: Cancellation<'_>) -> (SourceOvgBuild<'_>, SourceRouteGuard<'_>) {
    guard(
        context,
        Limits {
            work: UNLIMITED,
            stage: None,
        },
        false,
    )
}

fn ports(graph: &GraphArena, context: Cancellation<'_>) -> SourceOvg {
    let root = graph.root();
    let (mut work, mut stage) = setup(context);
    let mut ovg = SourceOvg::new(graph.view(root).nodes.clone());
    ovg.add_ports(graph, root, &mut work, &mut stage).unwrap();
    ovg
}

fn node_points(ovg: &SourceOvg) -> Vec<Point> {
    ovg.active
        .iter()
        .map(|&slot| ovg.vertices[slot].point)
        .collect()
}

fn edge_points(ovg: &SourceOvg) -> Vec<[Point; 2]> {
    ovg.edges
        .iter()
        .map(|edge| edge.ends.map(|slot| ovg.vertices[slot].point))
        .collect()
}

fn point_digest(points: impl IntoIterator<Item = Point>) -> u64 {
    let mut digest = DIGEST_SEED;
    for point in points {
        digest_words(&mut digest, [point.x.to_bits(), point.y.to_bits()]);
    }
    digest
}

struct Outcome {
    ovg: SourceOvg,
    result: Result<(), Error>,
    work: [u64; 4],
    pending: u64,
    stage: u64,
}

fn run(
    mut ovg: SourceOvg,
    context: Cancellation<'_>,
    limits: Limits,
    literal: bool,
    action: impl FnOnce(
        &mut SourceOvg,
        &mut SourceOvgBuild<'_>,
        &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error>,
) -> Outcome {
    let (mut work, mut stage) = guard(context, limits, literal);
    let result = action(&mut ovg, &mut work, &mut stage);
    Outcome {
        ovg,
        result,
        work: work.usage(),
        pending: work.pending_stage_work,
        stage: stage.used(),
    }
}

impl Outcome {
    fn compare(&self, reference: &Self) {
        assert_eq!(self.result, reference.result);
        assert_eq!(self.work, reference.work);
        assert_eq!(
            [self.pending, self.stage],
            [reference.pending, reference.stage]
        );
    }

    fn observe(&self, key: &str, trial: usize, attempt: usize, boundary: bool, edges: bool) {
        let [candidates, nodes, links, work] = self.work;
        let failed = u8::from(self.result.is_err());
        if boundary && failed != 0 {
            println!("TALA_OVG_FASTPATH_ROW {key}/{trial}/{attempt} {failed} {work}");
            return;
        }
        let mut points = if edges {
            edge_points(&self.ovg).into_iter().flatten().collect()
        } else {
            node_points(&self.ovg)
        };
        if boundary {
            points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        }
        let len = points.len();
        let digest = point_digest(points);
        println!(
            "TALA_OVG_FASTPATH_ROW {key}/{trial}/{attempt} {failed} {work} {nodes} {links} {candidates} {} {} {len} {digest:016x}",
            self.pending, self.stage
        );
    }
}

#[test]
fn source_ovg_intersection_candidates_counted_matches_stepped() {
    let signal = || None;
    let context = Cancellation::Signal(&signal);
    let mut random = GoRand::new(3);
    for trial in 0..240 {
        let count = 4 + random.int31n(24);
        let graph = make_arena(&graph_bodies(&mut random, count), &[]);
        let root = graph.root();
        let base = ports(&graph, context);
        let points = node_points(&base);
        let sorted = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values.dedup();
            values
        };
        let xs = sorted(points.iter().map(|point| point.x).collect());
        let ys = sorted(points.iter().map(|point| point.y).collect());
        let (mut work, mut stage) = setup(context);
        let active = &graph.view(root).nodes;
        let fixed = base
            .fixed_overlaps(&graph, root, &mut work, &mut stage)
            .unwrap();
        let index =
            PortIndex::new(&base, &graph, Some(active), &fixed, &mut work, &mut stage).unwrap();
        let near = source_proximity(&graph, active, &xs, &mut work, &mut stage).unwrap();
        let compare = |attempt, limits| {
            let execute = |workers, literal| {
                run(
                    ports(&graph, context),
                    context,
                    limits,
                    literal,
                    |ovg, work, stage| {
                        ovg.add_intersection_candidates(
                            &graph, &xs, &ys, &index, &near, workers, work, stage,
                        )
                    },
                )
            };
            let workers = if trial % 2 == 0 { 1 } else { 2.min(xs.len()) };
            let counted = execute(workers, false);
            let stepped = execute(1, true);
            counted.compare(&stepped);
            assert_eq!(node_points(&counted.ovg), node_points(&stepped.ovg));
            counted.observe("intersection", trial, attempt, false, false);
            counted
        };
        let full = compare(
            0,
            Limits {
                work: UNLIMITED,
                stage: None,
            },
        );
        full.result.unwrap();
        let total = full.work[3];
        if total != 0 {
            for attempt in 1..=4 {
                let limit = int63n(&mut random, total + 1);
                compare(attempt, draw_limits(&mut random, limit, true));
            }
        }
    }
}

#[test]
fn source_ovg_boundary_connections_counted_matches_stepped() {
    let signal = || None;
    let context = Cancellation::Signal(&signal);
    let mut random = GoRand::new(5);
    for trial in 0..150 {
        let count = 2 + random.int31n(20);
        let graph = make_arena(&graph_bodies(&mut random, count), &[]);
        let (mut work, mut stage) = setup(context);
        let mut bounds = ports(&graph, context)
            .bounds(&graph, &mut work, &mut stage)
            .unwrap();
        if random.int31n(3) == 0 {
            bounds[0][0] += random.int31n(30) as f64;
            bounds[1][0] += random.int31n(30) as f64;
        }
        let compare = |attempt, limits| {
            let execute = |literal| {
                run(
                    ports(&graph, context),
                    context,
                    limits,
                    literal,
                    |ovg, work, stage| {
                        ovg.add_port_boundary_connections(&graph, graph.root(), bounds, work, stage)
                    },
                )
            };
            let counted = execute(false);
            let stepped = execute(true);
            counted.compare(&stepped);
            assert_eq!(node_points(&counted.ovg), node_points(&stepped.ovg));
            counted.observe("boundary", trial, attempt, true, false);
            counted
        };
        let full = compare(
            0,
            Limits {
                work: UNLIMITED,
                stage: None,
            },
        );
        full.result.unwrap();
        for attempt in 1..=3 {
            let limit = int63n(&mut random, full.work[3] + 1);
            compare(attempt, draw_limits(&mut random, limit, true));
        }
    }
}

fn complete_points(graph: &GraphArena, context: Cancellation<'_>) -> SourceOvg {
    let (mut work, mut stage) = setup(context);
    let root = graph.root();
    let mut ovg = ports(graph, context);
    ovg.add_intersections(graph, root, &mut work, &mut stage)
        .unwrap();
    let bounds = ovg.bounds(graph, &mut work, &mut stage).unwrap();
    ovg.add_port_boundary_connections(graph, root, bounds, &mut work, &mut stage)
        .unwrap();
    // The source's twin constructor copies ports and points, but starts
    // each connection sweep with a fresh fixed-overlap cache.
    ovg.fixed_overlap_cache.get_mut().unwrap().clear();
    ovg
}

#[test]
fn source_ovg_connect_nodes_counted_matches_stepped() {
    let signal = || None;
    let context = Cancellation::Signal(&signal);
    let mut random = GoRand::new(13);
    for trial in 0..120 {
        let count = 2 + random.int31n(16);
        let graph = make_arena(&graph_bodies(&mut random, count), &[]);
        let root = graph.root();
        for attempt in 0..4 {
            let limit = if attempt == 0 {
                UNLIMITED
            } else {
                random.int31n(40_000) as u64
            };
            let limits = draw_limits(&mut random, limit, attempt != 0);
            let execute = |literal| {
                run(
                    complete_points(&graph, context),
                    context,
                    limits,
                    literal,
                    |ovg, work, stage| ovg.connect_nodes(&graph, root, work, stage),
                )
            };
            let counted = execute(false);
            let stepped = execute(true);
            counted.compare(&stepped);
            assert_eq!(edge_points(&counted.ovg), edge_points(&stepped.ovg));
            counted.observe("connect", trial, attempt, false, true);
            if attempt == 0 {
                counted.result.unwrap();
                if counted.ovg.edges.is_empty() {
                    break;
                }
            }
        }
    }
}

#[test]
fn source_ovg_edge_fill_points_counted_matches_stepped() {
    let signal = || None;
    let context = Cancellation::Signal(&signal);
    let mut random = GoRand::new(19);
    for trial in 0..120 {
        let count = 2 + random.int31n(16);
        let bodies = graph_bodies(&mut random, count);
        let mut edges = Vec::new();
        for _ in 0..random.int31n(2 * bodies.len()) {
            let from = random.int31n(bodies.len());
            let to = random.int31n(bodies.len());
            if from != to {
                edges.push([from, to]);
            }
        }
        if edges.is_empty() {
            continue;
        }
        let graph = make_arena(&bodies, &edges);
        let root = graph.root();
        let (mut work, mut stage) = setup(context);
        let base = ports(&graph, context);
        let fixed = base
            .fixed_overlaps(&graph, root, &mut work, &mut stage)
            .unwrap();
        let index = PortIndex::new(
            &base,
            &graph,
            Some(&graph.view(root).nodes),
            &fixed,
            &mut work,
            &mut stage,
        )
        .unwrap();
        let hierarchies = FastHashMap::default();
        let mut total = 0;
        for attempt in 0..4 {
            let limit = if attempt == 0 {
                UNLIMITED
            } else {
                int63n(&mut random, total + 1)
            };
            let limits = draw_limits(&mut random, limit, attempt != 0);
            let execute = |literal| {
                run(
                    ports(&graph, context),
                    context,
                    limits,
                    literal,
                    |ovg, work, stage| {
                        ovg.add_edge_fill_points(&graph, root, &hierarchies, &index, work, stage)
                    },
                )
            };
            let counted = execute(false);
            let stepped = execute(true);
            counted.compare(&stepped);
            assert_eq!(node_points(&counted.ovg), node_points(&stepped.ovg));
            counted.observe("edge_fill", trial, attempt, false, false);
            if attempt == 0 {
                counted.result.unwrap();
                total = counted.work[3];
            }
        }
    }
}
