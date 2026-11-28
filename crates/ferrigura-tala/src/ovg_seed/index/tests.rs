// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_aligned_owners,ovg_index_resource,ovg_resource,port_order}_test.go.

mod later;

use std::cell::Cell;
use std::collections::HashSet;

use crate::go_rand::{GoRand, fixture_pcg::GoFixturePcg};
use crate::ovg_seed::{PortOwner, Vertex, add_intersections_on_axes, ranked::merge_ports};

use super::*;

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn body(x: f64, y: f64, width: f64, height: f64) -> Bounds {
    Bounds {
        left: x,
        right: x + width,
        top: y,
        bottom: y + height,
    }
}

fn scope<'a>(bounds: &'a [Bounds], ids: Option<&'a [i64]>) -> IndexBounds<'a> {
    IndexBounds {
        bounds,
        nearby: 0,
        containers: None,
        entity_ids: ids,
    }
}

fn seed(ports: &[Vec<Point>]) -> VisibilitySeed {
    let mut vertices = Vec::new();
    let mut ports_by_node = Vec::new();
    for (node, ports) in ports.iter().enumerate() {
        let start = vertices.len();
        for &point in ports {
            vertices.push(Vertex {
                point,
                owners: vec![PortOwner {
                    node,
                    sides: 1,
                    center: false,
                }],
            });
        }
        ports_by_node.push((start..vertices.len()).collect());
    }
    VisibilitySeed {
        vertices,
        ports_by_node,
    }
}

fn sparse(blocked: bool) -> Vec<Bounds> {
    let mut bounds = vec![body(0.0, 0.0, 40.0, 40.0), body(200.0, 0.0, 40.0, 40.0)];
    for i in 0..1000 {
        bounds.push(body(10_000.0, f64::from(i * 100), 40.0, 40.0));
    }
    if blocked {
        bounds.push(body(80.0, 0.0, 20.0, 40.0));
    }
    bounds
}

fn sparse_seed(size: usize) -> VisibilitySeed {
    let mut ports = vec![Vec::new(); size];
    ports[0].push(p(40.0, 20.0));
    ports[1].push(p(200.0, 20.0));
    seed(&ports)
}

fn aligned_capture() -> (u64, u64) {
    let mut random = GoFixturePcg::new(53, 97);
    let ports: Vec<Vec<Point>> = (0..64)
        .map(|_| {
            (0..9)
                .map(|_| p(random.below(11) - 5.0, random.below(11) - 5.0))
                .collect()
        })
        .collect();
    let bounds = vec![body(0.0, 0.0, 40.0, 40.0); 64];
    let ids: Vec<_> = (1..=64).collect();
    let seed = seed(&ports);
    let mut guard = IndexWork::default();
    let index = PortIndex::new(&seed, scope(&bounds, Some(&ids)), false, &mut guard).unwrap();
    let mut digest = Digest::new();
    for x in -6..=6 {
        for y in -6..=6 {
            let point = p(f64::from(x), f64::from(y));
            let expected: Vec<_> = ports
                .iter()
                .enumerate()
                .filter(|(_, ports)| {
                    ports
                        .iter()
                        .any(|port| port.x == point.x || port.y == point.y)
                })
                .map(|(rank, _)| rank)
                .collect();
            let mut got = Vec::new();
            let mut aligned = index.aligned_owners(point);
            while let Some(rank) = aligned.next(&mut guard).unwrap() {
                got.push(rank);
            }
            assert_eq!(got, expected, "({x}, {y})");
            digest.add(got.len() as u64);
            for rank in got {
                digest.add(rank as u64);
            }
        }
    }
    (digest.0, guard.used)
}

#[test]
fn aligned_port_owners_match_full_ordered_pinned_scan() {
    aligned_capture();
}

#[test]
fn aligned_owners_observe_local_aggregate_and_cancellation_boundaries() {
    let duplicates = vec![0; 1000];
    let run = |guard: &mut IndexWork| {
        Aligned {
            by_x: &duplicates,
            by_y: &duplicates,
        }
        .next(guard)
    };
    let mut local = IndexWork::new(6, None, Cancellation::None);
    assert_eq!(
        run(&mut local),
        Err(IndexError::Work {
            requested: 7,
            limit: 6
        })
    );
    assert_eq!(local.used, 6);
    let mut remaining = 6;
    let mut aggregate = IndexWork::new(MAX_WORK, Some(&mut remaining), Cancellation::None);
    assert_eq!(run(&mut aggregate), Err(IndexError::Aggregate { limit: 6 }));
    assert_eq!(aggregate.used, 7);
    assert_eq!(remaining, 0);
    let polls = Cell::new(0);
    let cancelled = || {
        let count = polls.get();
        polls.set(count + 1);
        (count >= 6).then_some(CancelReason::Cancelled)
    };
    let mut cancellation = IndexWork::new(MAX_WORK, None, Cancellation::Poll(&cancelled));
    assert_eq!(
        run(&mut cancellation),
        Err(IndexError::Cancelled(CancelReason::Cancelled))
    );
    assert_eq!(cancellation.used, 6);
}

fn proximity_capture() -> (u64, u64) {
    let bounds = sparse(false);
    let mut guard = IndexWork::new(10_000, None, Cancellation::None);
    let index = ProximityIndex::new(&[20.0], scope(&bounds, None), &mut guard).unwrap();
    let mut hits = 0;
    for i in 0..1000 {
        let point = p(20.0, f64::from(i - 100));
        let got = index.near(&bounds, point, &mut guard).unwrap();
        assert_eq!(
            got,
            bounds.iter().any(|body| body.near(point)),
            "point {point:?}"
        );
        hits += u64::from(got);
    }
    (hits, guard.used)
}

#[test]
fn sparse_proximity_queries_charge_only_axis_candidates() {
    let (hits, used) = proximity_capture();
    assert_eq!((hits, used), (81, 3003));
}

fn port_capture(blocked: bool) -> (u64, u64) {
    let bounds = sparse(blocked);
    let scope = scope(&bounds, None);
    let seed = sparse_seed(bounds.len());
    let mut guard = IndexWork::new(20_000, None, Cancellation::None);
    let index = PortIndex::new(&seed, scope, true, &mut guard).unwrap();
    let mut hits = 0;
    for _ in 0..1000 {
        let visible = index
            .visible(&seed, scope, p(120.0, 20.0), 2, &mut guard)
            .unwrap();
        assert_eq!(visible, !blocked);
        hits += u64::from(visible);
    }
    (hits, guard.used)
}

#[test]
fn sparse_port_queries_charge_only_axis_blockers() {
    assert!(port_capture(false).1 < 20_000);
    assert!(port_capture(true).1 < 20_000);
}

#[test]
fn index_builders_charge_local_and_aggregate_and_cancel_mid_scan() {
    let bounds = sparse(false);
    let mut inventory = vec![Vec::new(); bounds.len()];
    inventory[0].push(p(20.0, 20.0));
    let seed = seed(&inventory);
    let scope = scope(&bounds, None);
    for is_port_index in [false, true] {
        let build = |guard: &mut IndexWork| {
            if is_port_index {
                PortIndex::new(&seed, scope, true, guard).map(|_| ())
            } else {
                ProximityIndex::new(&[20.0], scope, guard).map(|_| ())
            }
        };
        let mut local = IndexWork::new(10, None, Cancellation::None);
        assert_eq!(
            build(&mut local),
            Err(IndexError::Work {
                requested: 11,
                limit: 10
            })
        );
        assert_eq!(local.used, 10);
        let mut remaining = 10;
        let mut aggregate = IndexWork::new(MAX_WORK, Some(&mut remaining), Cancellation::None);
        assert_eq!(
            build(&mut aggregate),
            Err(IndexError::Aggregate { limit: 10 })
        );
        assert_eq!(aggregate.used, 11);
        assert_eq!(remaining, 0);
        let polls = Cell::new(0);
        let cancelled = || {
            let count = polls.get();
            polls.set(count + 1);
            let phase_polls = if is_port_index { 2 } else { 0 };
            (count >= 10 + phase_polls).then_some(CancelReason::Cancelled)
        };
        let mut cancellation = IndexWork::new(MAX_WORK, None, Cancellation::Poll(&cancelled));
        assert_eq!(
            build(&mut cancellation),
            Err(IndexError::Cancelled(CancelReason::Cancelled))
        );
        assert_eq!(cancellation.used, 10);
    }
}

#[test]
fn cartesian_candidate_preflight_preserves_nodes_and_work_on_rejection() {
    let mut empty = seed(&[]);
    let axes = HashSet::from([key(0.0), key(1.0)]);
    let mut work = IndexWork {
        candidate_limit: 3,
        ..IndexWork::default()
    };
    assert_eq!(
        add_intersections_on_axes(
            &mut empty,
            scope(&[], None),
            axes.clone(),
            axes.clone(),
            &mut work
        ),
        Err(IndexError::Candidates {
            requested: 4,
            limit: 3
        })
    );
    assert!(empty.vertices.is_empty());
    assert_eq!((work.candidates, work.used), (0, 0));
    let mut work = IndexWork::new(3, None, Cancellation::None);
    assert_eq!(
        add_intersections_on_axes(&mut empty, scope(&[], None), axes.clone(), axes, &mut work),
        Err(IndexError::Work {
            requested: 4,
            limit: 3
        })
    );
    assert!(empty.vertices.is_empty());
    assert_eq!((work.candidates, work.used), (4, 0));
}

#[test]
fn cartesian_preflight_checks_cancellation_before_reserving_resources() {
    let mut empty = seed(&[]);
    let axes = HashSet::from([key(0.0)]);
    let cancel = || Some(CancelReason::Cancelled);
    let mut work = IndexWork::new(MAX_WORK, None, Cancellation::Signal(&cancel));
    work.candidate_limit = 0;
    assert_eq!(
        add_intersections_on_axes(&mut empty, scope(&[], None), axes.clone(), axes, &mut work),
        Err(IndexError::Cancelled(CancelReason::Cancelled))
    );
    assert!(empty.vertices.is_empty());
    assert_eq!((work.candidates, work.used), (0, 0));
}

struct Digest(u64);

impl Digest {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, value: u64) {
        self.0 = (self.0 ^ value).wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn order_fixture(seed: i64) -> (Vec<i64>, Vec<Bounds>, Vec<Vec<Point>>) {
    let mut random = GoRand::new(seed);
    let mut ids = Vec::new();
    let mut bounds = Vec::new();
    let mut ports = Vec::new();
    for _ in 0..24 {
        ids.push(i64::try_from(random.int31n(1000)).unwrap());
        let x = f64::from(u32::try_from(random.int31n(20) * 50).unwrap());
        let y = f64::from(u32::try_from(random.int31n(20) * 50).unwrap());
        bounds.push(body(x, y, 40.0, 30.0));
        let mut owner_ports = Vec::new();
        let mut k = 0;
        // Go's fixture reevaluates the random bound at each loop condition.
        while k < 1 + random.int31n(6) {
            owner_ports.push(p(
                x + f64::from(u32::try_from(k * 10).unwrap()),
                y + f64::from(u32::try_from(random.int31n(3) * 15).unwrap()),
            ));
            k += 1;
        }
        ports.push(owner_ports);
    }
    (ids, bounds, ports)
}

#[derive(Debug, Eq, PartialEq)]
struct PortOrder {
    owners: Vec<[u64; 3]>,
    index_work: u64,
    limited_work: u64,
    limit_error: IndexError,
    merged: Vec<[u64; 2]>,
}

fn deterministic_capture(merge: bool) -> u64 {
    let mut digest = Digest::new();
    for fixture in 0..20 {
        let (ids, bounds, ports) = order_fixture(fixture);
        let mut previous = None;
        for iteration in 0..10 {
            let mut slots: Vec<_> = (0..ids.len()).collect();
            GoRand::new(iteration)
                .shuffle(&mut slots, || Ok::<_, ()>(()))
                .unwrap();
            let ids: Vec<_> = slots.iter().map(|&slot| ids[slot]).collect();
            let bounds: Vec<_> = slots.iter().map(|&slot| bounds[slot]).collect();
            let ports: Vec<_> = slots.iter().map(|&slot| ports[slot].clone()).collect();
            let scope = scope(&bounds, Some(&ids));
            let inventory = seed(&ports);
            let mut work = IndexWork::default();
            let index = PortIndex::new(&inventory, scope, false, &mut work).unwrap();
            let owners: Vec<_> = index
                .owners
                .iter()
                .map(|&slot| {
                    [
                        ids[slot] as u64,
                        bounds[slot].left.to_bits(),
                        bounds[slot].top.to_bits(),
                    ]
                })
                .collect();
            assert!(owners.windows(2).all(|pair| pair[0] <= pair[1]));
            let mut limited = IndexWork::new(work.used - 7, None, Cancellation::None);
            let Err(error) = PortIndex::new(&inventory, scope, false, &mut limited) else {
                panic!("sort work must fail");
            };
            let mut merged = seed(&vec![Vec::new(); ports.len()]);
            if merge {
                merge_ports(&mut merged, &inventory, scope, &mut IndexWork::default()).unwrap();
            }
            let merged = merged
                .vertices
                .iter()
                .map(|vertex| [vertex.point.x.to_bits(), vertex.point.y.to_bits()])
                .collect();
            let result = PortOrder {
                owners,
                index_work: work.used,
                limited_work: limited.used,
                limit_error: error,
                merged,
            };
            if let Some(previous) = &previous {
                assert_eq!(previous, &result, "fixture {fixture} iteration {iteration}");
            } else {
                previous = Some(result);
            }
        }
        let result = previous.unwrap();
        if merge {
            digest.add(result.merged.len() as u64);
            for [x, y] in result.merged {
                digest.add(x);
                digest.add(y);
            }
        } else {
            for fields in result.owners {
                for field in fields {
                    digest.add(field);
                }
            }
            digest.add(result.index_work);
            digest.add(result.limited_work);
            let IndexError::Work { requested, limit } = result.limit_error else {
                panic!("expected local sort limit");
            };
            digest.add(requested);
            digest.add(limit);
        }
    }
    digest.0
}

#[test]
fn port_index_owner_and_limit_order_are_independent_of_inventory_order() {
    deterministic_capture(false);
}

#[test]
fn merged_ports_follow_the_same_deterministic_owner_order() {
    deterministic_capture(true);
}

#[test]
fn reproduces_live_go_port_index_work_and_output() {
    let (aligned, aligned_work) = aligned_capture();
    let (proximity_hits, proximity_work) = proximity_capture();
    let (clear_hits, clear_work) = port_capture(false);
    let (blocked_hits, blocked_work) = port_capture(true);
    let index_order = deterministic_capture(false);
    let merged_order = deterministic_capture(true);
    let values = [
        aligned,
        aligned_work,
        proximity_hits,
        proximity_work,
        clear_hits,
        clear_work,
        blocked_hits,
        blocked_work,
        index_order,
        merged_order,
    ];
    let actual = values.map(|value| format!("{value:016x}"));
    let pinned = [
        "57a4f78c197fddcd",
        "0000000000007841",
        "0000000000000051",
        "0000000000000bbb",
        "00000000000003e8",
        "0000000000003aa7",
        "0000000000000000",
        "0000000000004662",
        "17db26fc79b9a949",
        "a4698ab6e103c82b",
    ];
    assert_eq!(actual, pinned);
    if let Some(oracle) = std::env::var_os("TALA_TEST_OVG_INDEX") {
        let expected: Vec<String> =
            serde_json::from_slice(&std::fs::read(oracle).unwrap()).unwrap();
        assert_eq!(actual.as_slice(), expected.as_slice());
    }
}
