// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_aligned_owners_test.go.

use std::cell::Cell;

use super::*;
use crate::{
    go_rand::fixture_pcg::GoFixturePcg,
    layout_graph::source_views::{route_stage::ovg::OvgBuildLimits, tests::arena},
    limits::{CancelReason, Cancellation},
};

#[test]
fn source_ovg_aligned_owner_queries_match_ordered_port_scan_and_source_work() {
    let mut arena = arena(64, &[]);
    let mut ovg = SourceOvg::new(Vec::new());
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
    let mut inputs =
        SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
    let mut random = GoFixturePcg::new(53, 97);
    for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
        node.width = 40.0;
        node.height = 40.0;
        arena.node_state[slot].top_left = None;
        let ports = (0..9)
            .map(|_| {
                let point = Point {
                    x: random.below(11) - 5.0,
                    y: random.below(11) - 5.0,
                };
                ovg.add_point(point, &mut inputs, &mut stage).unwrap()
            })
            .collect();
        ovg.ports.insert(slot, ports);
    }
    let mut work =
        SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
    let index = PortIndex::new(&ovg, &arena, None, &HashSet::new(), &mut work, &mut stage).unwrap();
    assert!(index.owners.iter().all(|owner| owner.bounds.is_none()));
    let build = work.usage()[3];
    assert_eq!(build, 7_620);
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let add = |digest: &mut u64, cell: u64| {
        *digest = (*digest ^ cell).wrapping_mul(1_099_511_628_211);
    };
    for x in -6..=6 {
        for y in -6..=6 {
            let point = Point {
                x: f64::from(x),
                y: f64::from(y),
            };
            let expected: Vec<_> = index
                .owners
                .iter()
                .enumerate()
                .filter(|(_, owner)| {
                    owner
                        .points
                        .iter()
                        .any(|p| p.x == point.x || p.y == point.y)
                })
                .map(|(index, _)| index)
                .collect();
            let (x_key, y_key) = point_key(point);
            let mut cursor =
                AlignedOwners::from_axes([index.columns.get(&x_key), index.rows.get(&y_key)]);
            let start = work.usage()[3];
            let mut actual = Vec::new();
            while let Some(owner) = cursor.next(|| work.step(&mut stage)).unwrap() {
                actual.push(owner);
            }
            assert_eq!(actual, expected, "query ({x}, {y})");
            add(&mut digest, actual.len() as u64);
            for owner in actual {
                add(&mut digest, owner as u64);
            }
            add(&mut digest, work.usage()[3] - start);
        }
    }
    assert_eq!(digest, 0xd866_db6b_e257_88d0);
    println!("TALA_OVG_ALIGNED_OWNERS queries {build} {digest:016x}");
}

#[test]
fn source_ovg_aligned_owner_scan_charges_and_interrupts_inside_duplicate_rows() {
    let row = [0; 1_000];
    for (kind, expected, local, aggregate) in [
        ("local", Error::WorkLimit, 6, 0),
        ("aggregate", Error::WorkLimit, 7, 6),
        ("cancellation", Error::Cancelled, 6, 0),
    ] {
        let checks = Cell::new(0);
        let stop = || {
            checks.set(checks.get() + 1);
            // One setup poll and six accepted steps precede refusal.
            (checks.get() >= 8).then_some(CancelReason::Cancelled)
        };
        let cancellation = if kind == "cancellation" {
            Cancellation::Poll(&stop)
        } else {
            Cancellation::None
        };
        let ceiling = if kind == "aggregate" { 6 } else { u64::MAX };
        let mut stage = SourceRouteGuard::new(Cancellation::None, ceiling).unwrap();
        let mut work = if kind == "aggregate" {
            SourceOvgBuild::new(cancellation, OvgBuildLimits::default(), &stage).unwrap()
        } else {
            let limits = OvgBuildLimits {
                work: if kind == "local" {
                    6
                } else {
                    OvgBuildLimits::default().work
                },
                ..OvgBuildLimits::default()
            };
            SourceOvgBuild::without_stage(cancellation, limits).unwrap()
        };
        let mut cursor = AlignedOwners([&row, &row]);
        assert_eq!(cursor.next(|| work.step(&mut stage)), Err(expected));
        assert_eq!(work.usage()[3], local);
        assert_eq!(stage.used(), aggregate);
        assert_eq!(cursor.0.map(<[usize]>::len), [995, 1_000]);
        if kind == "cancellation" {
            assert_eq!(checks.get(), 8);
        }
        println!(
            "TALA_OVG_ALIGNED_OWNERS {kind} {local} {aggregate} {} {}",
            cursor.0[0].len(),
            cursor.0[1].len()
        );
    }
}
