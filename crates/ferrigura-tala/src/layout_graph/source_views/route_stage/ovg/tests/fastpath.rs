// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_fastpath_test.go.

mod counting;

use super::*;

const DIGEST_SEED: u64 = 14695981039346656037;

fn digest_words(digest: &mut u64, words: impl IntoIterator<Item = u64>) {
    for word in words {
        *digest = (*digest ^ word).wrapping_mul(1099511628211);
    }
}

#[test]
fn source_ovg_step_many_matches_literal_steps_and_stage_accounting() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut random = GoRand::new(11);
    let mut digest = DIGEST_SEED;
    let mut operations = 0;
    for trial in 0..400 {
        let stage_limit = random.int31n(5000);
        let own_limit = random.int31n(5000);
        let stage_used = random.int31n(stage_limit + 1) as u64;
        let with_stage = random.int31n(4) != 0;
        let start_work = random.int31n(own_limit + 1) as u64;
        let limits = OvgBuildLimits {
            work: own_limit as u64,
            ..OvgBuildLimits::default()
        };
        let make_guard = || {
            let mut stage = SourceRouteGuard::new(cancellation, stage_limit as u64).unwrap();
            let mut guard = if with_stage {
                stage.add(stage_used).unwrap();
                SourceOvgBuild::new(cancellation, limits, &stage).unwrap()
            } else {
                SourceOvgBuild::without_stage(cancellation, limits).unwrap()
            };
            guard.work = start_work;
            (guard, stage)
        };
        let (mut batched, mut aggregate) = make_guard();
        let (mut literal, mut literal_aggregate) = make_guard();
        for operation in 0..60 {
            let mut count = random.int31n(3000) as u64;
            if random.int31n(3) == 0 {
                count = random.int31n(5) as u64;
            }
            let got = batched.step_many(&mut aggregate, count);
            let expected = (0..count).try_for_each(|_| literal.step(&mut literal_aggregate));
            assert_eq!(got, expected, "trial {trial}, operation {operation}");
            assert_eq!(batched.usage(), literal.usage());
            assert_eq!(batched.pending_stage_work, literal.pending_stage_work);
            assert_eq!(batched.stage_room, literal.stage_room);
            assert_eq!(aggregate.used(), literal_aggregate.used());
            assert_eq!(aggregate.limit_refused(), literal_aggregate.limit_refused());
            operations += 1;
            digest_words(
                &mut digest,
                [
                    trial,
                    operation,
                    count,
                    u64::from(got.is_err()),
                    batched.work,
                    batched.pending_stage_work,
                    batched.stage_room.unwrap_or(0),
                    aggregate.used(),
                ],
            );
            if got.is_err() {
                break;
            }
        }
    }
    println!("TALA_OVG_FASTPATH step_many {operations} {digest:016x}");
}

use super::super::fast_geometry::{NearScan, SegmentBox};
use crate::layout_graph::geometry::{Bounds, segment_intersects_box};
use crate::layout_graph::source_views::{GraphArena, SequenceId, SequenceView, tests::arena};

struct Body {
    point: Point,
    size: [f64; 2],
    parent: Option<usize>,
    container: bool,
    invisible: bool,
    sequence: Option<usize>,
}

fn coordinate(random: &mut GoRand, grid: usize, limit: usize) -> f64 {
    let integer = (random.int31n(limit / grid) * grid) as f64;
    integer + if random.int31n(4) == 0 { 0.5 } else { 0.0 }
}

fn graph_bodies(random: &mut GoRand, count: usize) -> Vec<Body> {
    let grid = if random.int31n(2) == 0 { 40 } else { 1 };
    let mut bodies = Vec::with_capacity(count);
    let mut authored = 0;
    while authored < count {
        let width = (10 + random.int31n(60)) as f64;
        let height = (10 + random.int31n(60)) as f64;
        if random.int31n(6) == 0 && authored + 2 < count {
            let point = Point {
                x: coordinate(random, grid, 600),
                y: coordinate(random, grid, 600),
            };
            let parent = bodies.len();
            bodies.push(Body {
                point,
                size: [width + 120.0, height + 120.0],
                parent: None,
                container: true,
                invisible: false,
                sequence: None,
            });
            for _ in 0..1 + random.int31n(2) {
                authored += 1;
                bodies.push(Body {
                    point: Point {
                        x: point.x + coordinate(random, grid, 100),
                        y: point.y + coordinate(random, grid, 100),
                    },
                    size: [width, height],
                    parent: Some(parent),
                    container: false,
                    invisible: false,
                    sequence: None,
                });
            }
        } else {
            let body = Body {
                point: Point {
                    x: coordinate(random, grid, 700),
                    y: coordinate(random, grid, 700),
                },
                size: [width, height],
                parent: None,
                container: false,
                invisible: random.int31n(10) == 0,
                sequence: None,
            };
            // The standalone AddNode path drops occupied top-left points.
            if !bodies.iter().any(|other| other.point == body.point) {
                bodies.push(body);
            }
        }
        authored += 1;
    }
    for body in &mut bodies {
        if random.int31n(5) == 0 {
            body.sequence = Some(random.int31n(2));
        }
    }
    bodies
}

fn make_arena(bodies: &[Body], edges: &[[usize; 2]]) -> GraphArena {
    let mut arena = arena(bodies.len() + 2, edges);
    let root = arena.root();
    arena.view_mut(root).nodes.truncate(bodies.len());
    arena.containers_mut(root).clear();
    for (slot, state) in arena.node_state.iter_mut().enumerate().skip(bodies.len()) {
        state.graph = None;
        arena.sequence_records.push(SequenceView {
            vessel: Some(slot),
            ..SequenceView::default()
        });
    }
    for (slot, body) in bodies.iter().enumerate() {
        let state = &mut arena.node_state[slot];
        state.top_left = Some(body.point);
        state.is_container = body.container;
        state.invisible = body.invisible;
        state.sequence = body.sequence.map(SequenceId);
        let node = &mut arena.ordered_graph.nodes[slot];
        [node.width, node.height] = body.size;
        node.parent = body.parent;
        if let Some(sequence) = body.sequence {
            arena.sequence_records[sequence].nodes.push(slot);
        }
        if body.container || body.parent.is_some() {
            arena
                .containers_mut(root)
                .entry(body.parent)
                .or_default()
                .push(slot);
        }
    }
    arena
}

#[test]
fn source_ovg_near_scan_matches_stepped_graph_node_scan() {
    let signal = || None;
    let cancellation = Cancellation::Signal(&signal);
    let mut random = GoRand::new(9);
    let mut digest = DIGEST_SEED;
    let mut operations = 0;
    for _ in 0..200 {
        let count = 1 + random.int31n(12);
        let bodies = graph_bodies(&mut random, count);
        let graph = make_arena(&bodies, &[]);
        let scan = NearScan::new(&graph, &graph.view(graph.root()).nodes);
        let mut aggregate = SourceRouteGuard::new(cancellation, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(cancellation, OvgBuildLimits::default()).unwrap();
        for _ in 0..50 {
            let point = Point {
                x: random.int31n(900) as f64 - 100.0,
                y: random.int31n(900) as f64 - 100.0,
            };
            let before = work.work;
            let mut want = false;
            for body in &bodies {
                work.step(&mut aggregate).unwrap();
                if !body.container
                    && body.point.x - 20.0 <= point.x
                    && point.x <= body.point.x + body.size[0] + 20.0
                    && body.point.y - 20.0 <= point.y
                    && point.y <= body.point.y + body.size[1] + 20.0
                {
                    want = true;
                    break;
                }
            }
            let (near, units) = scan.counted(point).unwrap();
            assert_eq!((near, units), (want, work.work - before));
            operations += 1;
            digest_words(
                &mut digest,
                [point.x.to_bits(), point.y.to_bits(), u64::from(near), units],
            );
        }
    }
    println!("TALA_OVG_FASTPATH near_scan {operations} {digest:016x}");
}

#[test]
fn source_ovg_segment_box_matches_passes_through() {
    fn value(random: &mut GoRand) -> f64 {
        match random.int31n(12) {
            0 => f64::from_bits(0x7ff8_0000_0000_0001),
            1 => -0.0,
            _ => random.int31n(9) as f64 * 5.0 - 10.0,
        }
    }

    let mut random = GoRand::new(29);
    let mut digest = DIGEST_SEED;
    for _ in 0..20_000 {
        let [width, height] = [value(&mut random), value(&mut random)];
        let bounds: Option<Bounds> = (random.int31n(10) != 0).then(|| {
            let [x, y] = [value(&mut random), value(&mut random)];
            [[x, x + width], [y, y + height]]
        });
        let first = Point {
            x: value(&mut random),
            y: value(&mut random),
        };
        let mut second = Point {
            x: value(&mut random),
            y: value(&mut random),
        };
        if random.int31n(2) == 0 {
            second.x = first.x;
        }
        let fast = SegmentBox::new(bounds).passes_through(first, second);
        assert_eq!(
            fast,
            segment_intersects_box(Some(first), Some(second), bounds)
        );
        digest_words(&mut digest, [u64::from(fast)]);
    }
    println!("TALA_OVG_FASTPATH segment_box 20000 {digest:016x}");
}
