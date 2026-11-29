// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/ovg_lines_test.go.

use super::*;
use crate::{
    go_rand::GoRand,
    layout_graph::source_views::route_stage::{ovg::OvgBuildLimits, tree_lane::TreeVisibility},
    limits::Cancellation,
};

fn random_point(random: &mut GoRand, choices: usize, values: usize, scale: f64) -> Point {
    let mut coordinate = || match random.int31n(choices) {
        0 => f64::NAN,
        1 => -0.0,
        2 => 0.0,
        _ => f64::from(u32::try_from(random.int31n(values)).unwrap()) * scale,
    };
    Point {
        x: coordinate(),
        y: coordinate(),
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn hash(digest: &mut u64, values: impl IntoIterator<Item = u64>) {
    for value in values {
        *digest = (*digest ^ value).wrapping_mul(1_099_511_628_211);
    }
}

fn bits(value: f64) -> u64 {
    if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    }
}

#[test]
fn raw_ovg_lines_match_source_maps_for_signed_zero_and_nan() {
    let mut random = GoRand::new(23);
    let mut digest = FNV_OFFSET;
    let mut scratch = lines::LineScratch::default();
    for trial in 0..500 {
        let mut ovg = SourceOvg::new(Vec::new());
        for _ in 0..random.int31n(60) {
            ovg.insert_vertex(random_point(&mut random, 12, 7, 10.0));
        }
        hash(&mut digest, [ovg.active.len() as u64]);
        scratch.eligible.clone_from(&ovg.active);
        scratch.group(&ovg);
        for (horizontal, groups) in [
            (true, &mut scratch.horizontal),
            (false, &mut scratch.vertical),
        ] {
            hash(&mut digest, [groups.len() as u64]);
            let at = |slot| coordinate(ovg.point(slot), usize::from(horizontal));
            for index in 0..groups.len() {
                let (position, nodes) = groups.line(index);
                hash(&mut digest, [bits(position), nodes.len() as u64]);
                hash(&mut digest, nodes.iter().map(|&slot| slot as u64));
                if position.is_nan() {
                    assert!(nodes.is_empty(), "trial {trial}");
                } else {
                    let reference: Vec<_> = ovg
                        .active
                        .iter()
                        .copied()
                        .filter(|&slot| at(slot) == position)
                        .collect();
                    assert_eq!(nodes, reference, "trial {trial}");
                    assert_eq!(position.to_bits(), at(*reference.last().unwrap()).to_bits());
                }
            }
        }
    }
    assert_eq!(digest, 0x3377_566e_8293_140f);
    println!("TALA_OVG_STORAGE lines 500 {digest:016x}");
}

#[test]
fn raw_ovg_lines_match_source_maps_after_vertex_reservation() {
    let mut random = GoRand::new(31);
    let mut digest = FNV_OFFSET;
    for trial in 0..200 {
        let mut ovg = SourceOvg::new(Vec::new());
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work =
            SourceOvgBuild::without_stage(Cancellation::None, OvgBuildLimits::default()).unwrap();
        for _ in 0..random.int31n(40) {
            let point = random_point(&mut random, 10, 9, 1.0);
            ovg.add_point(point, &mut work, &mut stage).unwrap();
        }

        let before = ovg.active.clone();
        let probes: [_; 200] = std::array::from_fn(|_| {
            let point = random_point(&mut random, 10, 9, 1.0);
            (point, ovg.vertex_at(point))
        });
        let additions = 1 + random.int31n(50);
        ovg.reserve_point_capacity(additions);
        assert_eq!(ovg.active, before, "trial {trial}");
        hash(&mut digest, [ovg.active.len() as u64]);
        for &slot in &ovg.active {
            let point = ovg.point(slot);
            hash(&mut digest, [bits(point.x), bits(point.y)]);
        }
        hash(&mut digest, [additions as u64]);
        for (probe, expected) in probes {
            let actual = ovg.vertex_at(probe);
            assert_eq!(actual, expected, "trial {trial} {probe:?}");
            if probe.x.is_nan() || probe.y.is_nan() {
                assert!(actual.is_none());
            }
            let mapped = actual.map_or(0, |slot| {
                ovg.active.iter().position(|&node| node == slot).unwrap() as u64 + 1
            });
            hash(&mut digest, [bits(probe.x), bits(probe.y), mapped]);
        }
    }
    assert_eq!(digest, 0xc88b_f378_14b9_3f08);
    println!("TALA_OVG_STORAGE reserve 200 {digest:016x}");
}
