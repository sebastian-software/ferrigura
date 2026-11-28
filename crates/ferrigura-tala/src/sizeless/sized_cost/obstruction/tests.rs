use super::*;
use crate::go_rand::{GoRand, fixture_pcg::GoFixturePcg};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn body([x, y, width, height]: [f64; 4]) -> Bounds {
    Bounds::rectangle(point(x, y), width, height)
}

#[test]
fn obstruction_envelope_rejects_only_strictly_separated_obstacles() {
    let envelope = ObstructionBounds::new(Some(body([30.0, 40.0, -20.0, -20.0])));
    let cases = [
        ([0.0, 25.0, 9.0, 5.0], true),
        ([31.0, 25.0, 9.0, 5.0], true),
        ([15.0, 10.0, 5.0, 9.0], true),
        ([15.0, 41.0, 5.0, 9.0], true),
        ([9.0, 25.0, -5.0, 5.0], true),
        ([15.0, 19.0, 5.0, -5.0], true),
        ([0.0, 25.0, 10.0, 5.0], false),
        ([30.0, 25.0, 9.0, 5.0], false),
        ([15.0, 10.0, 5.0, 10.0], false),
        ([15.0, 40.0, 5.0, 10.0], false),
        ([0.0, 0.0, 100.0, 100.0], false),
        ([15.0, 25.0, 5.0, 5.0], false),
        ([20.0, 30.0, 0.0, 0.0], false),
        ([31.0, 30.0, 0.0, 0.0], true),
    ];
    for (obstacle, expected) in cases {
        assert_eq!(
            envelope.excludes(Some(body(obstacle))),
            expected,
            "{obstacle:?}"
        );
    }
    assert!(!envelope.excludes(None));
    assert!(!envelope.excludes_geometry(None, 10.0, 20.0));
}

#[test]
fn obstruction_envelope_falls_back_for_unpositioned_or_overflow_prone_geometry() {
    let ordinary_body = Some(body([10.0, 20.0, 30.0, 40.0]));
    let ordinary = ObstructionBounds::new(ordinary_body);
    let mut fallbacks = vec![None, None];
    fallbacks.extend(
        [
            [f64::NAN, 0.0, 1.0, 1.0],
            [0.0, f64::NAN, 1.0, 1.0],
            [0.0, 0.0, f64::NAN, 1.0],
            [0.0, 0.0, 1.0, f64::NAN],
            [f64::INFINITY, 0.0, 1.0, 1.0],
            [0.0, f64::NEG_INFINITY, 1.0, 1.0],
            [0.0, 0.0, f64::INFINITY, 1.0],
            [0.0, 0.0, 1.0, f64::NEG_INFINITY],
            [f64::MAX, 0.0, f64::MAX, 1.0],
            [f64::MAX / 4.0, 0.0, 1.0, 1.0],
        ]
        .map(|values| Some(body(values))),
    );
    for (index, &fallback) in fallbacks.iter().enumerate() {
        let envelope = ObstructionBounds::new(fallback);
        assert!(!envelope.usable, "fallback {index}");
        assert!(!envelope.excludes(ordinary_body), "fallback {index}");
        assert!(
            !envelope.including(ordinary).excludes(ordinary_body),
            "fallback {index}"
        );
        if index + 1 < fallbacks.len() {
            assert!(!ordinary.excludes(fallback), "non-finite obstacle {index}");
        }
    }
    let zero = ObstructionBounds::new(Some(body([5.0, 5.0, 0.0, 0.0])));
    assert!(zero.usable);
    assert!(!zero.excludes(Some(body([5.0, 5.0, 0.0, 0.0]))));
    assert!(zero.excludes(Some(body([6.0, 5.0, 0.0, 0.0]))));
}

#[test]
fn obstruction_envelope_contains_every_generated_route_coordinate() {
    let mut random = GoFixturePcg::new(275, 637);
    let mut digest = FNV_OFFSET;
    for trial in 0..1000 {
        let mut next = || {
            [
                (random.below(1600) - 800.0) / 4.0,
                (random.below(1600) - 800.0) / 4.0,
                (random.below(800) - 400.0) / 4.0,
                (random.below(800) - 400.0) / 4.0,
            ]
        };
        let (a, b, center) = (next(), next(), next());
        let envelope = ObstructionBounds::new(Some(body(a)))
            .including(ObstructionBounds::new(Some(body(b))))
            .including(ObstructionBounds::new(Some(body(center))));
        let ObstructionBounds {
            left,
            top,
            right,
            bottom,
            ..
        } = envelope;
        for value in [left, top, right, bottom] {
            for byte in value.to_bits().to_le_bytes() {
                digest = (digest ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
            }
        }
        let xs = axis_coordinates([a[0], a[2]], [b[0], b[2]], [center[0], center[2]]);
        let ys = axis_coordinates([a[1], a[3]], [b[1], b[3]], [center[1], center[3]]);
        for x in xs {
            for y in ys {
                assert!(
                    (left..=right).contains(&x) && (top..=bottom).contains(&y),
                    "trial {trial} at ({x},{y})"
                );
            }
        }
        for values in [
            [left - 10.0, top, 9.0, bottom - top],
            [right + 10.0, top, -9.0, bottom - top],
            [left, top - 10.0, right - left, 9.0],
            [left, bottom + 10.0, right - left, -9.0],
        ] {
            let obstacle = body(values);
            assert!(envelope.excludes(Some(obstacle)));
            for _ in 0..32 {
                let a = point(xs[random.intn(xs.len())], ys[random.intn(ys.len())]);
                let b = point(xs[random.intn(xs.len())], ys[random.intn(ys.len())]);
                assert!(
                    !obstacle.blocks(a, b),
                    "trial {trial} rejected a blocking obstacle"
                );
            }
        }
    }
    // Captured from the pinned Go test without altering its fixture stream.
    assert_eq!(digest, 0x2889_e460_93f0_a4ac);
}

fn axis_coordinates(
    [a, width_a]: [f64; 2],
    [b, width_b]: [f64; 2],
    [center, width_center]: [f64; 2],
) -> [f64; 11] {
    let end_a = a + width_a;
    let end_b = b + width_b;
    let lower = a.min(b);
    let upper = end_a.max(end_b);
    [
        a,
        end_a,
        a + width_a / 2.0,
        b,
        end_b,
        b + width_b / 2.0,
        center,
        center + width_center,
        center + width_center / 2.0,
        lower + (a.max(b) - lower).abs() / 2.0,
        upper - (end_a.min(end_b) - upper).abs() / 2.0,
    ]
}

#[test]
fn obstruction_envelope_matches_reference_for_seeded_special_values() {
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        5.0,
        10.0,
        25.0,
        40.0,
        -30.0,
        1e300,
        -1e300,
        f64::MAX,
        -f64::MAX,
        f64::from_bits(1),
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    let mut random = GoFixturePcg::new(3, 3);
    let mut digest = FNV_OFFSET;
    let mut hits = 0;
    for _ in 0..200_000 {
        let mut envelope = ObstructionBounds::new(Some(body(std::array::from_fn(|_| {
            values[random.intn(values.len())]
        }))));
        if random.intn(2) == 0 {
            envelope = ObstructionBounds::new(Some(body([10.0, 20.0, 30.0, 40.0])));
        }
        let obstacle = body(std::array::from_fn(|_| values[random.intn(values.len())]));
        let got = envelope.excludes(Some(obstacle));
        assert_eq!(got, reference_excludes(envelope, obstacle));
        hits += usize::from(got);
        digest = (digest ^ u64::from(got)).wrapping_mul(FNV_PRIME);
    }
    assert_eq!((hits, digest), (46_431, 0x64ff_f9a2_d19e_e2d0));
}

fn reference_excludes(envelope: ObstructionBounds, obstacle: Bounds) -> bool {
    if !envelope.usable
        || ![obstacle.left, obstacle.right, obstacle.top, obstacle.bottom]
            .into_iter()
            .all(f64::is_finite)
    {
        return false;
    }
    let x0 = obstacle.left.min(obstacle.right);
    let x1 = obstacle.left.max(obstacle.right);
    let y0 = obstacle.top.min(obstacle.bottom);
    let y1 = obstacle.top.max(obstacle.bottom);
    x1 < envelope.left || envelope.right < x0 || y1 < envelope.top || envelope.bottom < y0
}

#[test]
fn recorded_obstruction_geometry_matches_live_boxes() {
    let mut random = GoRand::new(7);
    let special = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        10.0,
        100.0,
        -100.0,
        1e300,
        -1e300,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::MAX,
    ];
    fn choose(random: &mut GoRand, special: &[f64]) -> f64 {
        if random.int31n(3) == 0 {
            special[random.int31n(special.len())]
        } else {
            f64::from(i32::try_from(random.int31n(400)).unwrap() - 200)
        }
    }
    let mut digest = FNV_OFFSET;
    let mut hits = 0;
    for _ in 0..20_000 {
        let first = body(std::array::from_fn(|_| choose(&mut random, &special)));
        let second = body(std::array::from_fn(|_| choose(&mut random, &special)));
        let envelope =
            ObstructionBounds::new(Some(first)).including(ObstructionBounds::new(Some(second)));
        let width = choose(&mut random, &special);
        let height = choose(&mut random, &special);
        let origin = (random.int31n(10) != 0)
            .then(|| point(choose(&mut random, &special), choose(&mut random, &special)));
        let got = envelope.excludes_geometry(origin, width, height);
        let live = origin.map(|point| body([point.x, point.y, width, height]));
        assert_eq!(got, envelope.excludes(live));
        hits += usize::from(got);
        digest = (digest ^ u64::from(got)).wrapping_mul(FNV_PRIME);
    }
    assert_eq!((hits, digest), (3_232, 0xff3f_b298_5b74_d601));
}
