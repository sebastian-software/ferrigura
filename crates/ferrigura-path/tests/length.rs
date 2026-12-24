//! Public Bézier arc-length integration checks against scalar Simpson integration.

use ferrigura_jsmath::hypot;
use ferrigura_path::{cubic_length, quadratic_length};

const STEPS: usize = 2000;

fn scalar_length(speed: impl Fn(f64) -> f64) -> f64 {
    let h = 1.0 / STEPS as f64;
    let mut sum = speed(0.0) + speed(1.0);
    for i in 1..STEPS {
        let weight = if i % 2 == 1 { 4.0 } else { 2.0 };
        sum += weight * speed(i as f64 * h);
    }
    sum * h / 3.0
}

#[test]
fn quadratic_matches_scalar_for_special_and_finite_derivatives() {
    let values = [
        0.0,
        -0.0,
        f64::from_bits(1),
        f64::MIN_POSITIVE,
        0.1,
        -1.0,
        42.0,
        f64::MAX / 4.0,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for &ax in &values {
        for &ay in &values {
            for &(bx, by) in &[(0.0, 0.0), (-ax, -ay), (ay, ax), (1.0, -1.0)] {
                let expected =
                    scalar_length(|t| hypot((1.0 - t) * ax + t * bx, (1.0 - t) * ay + t * by));
                let actual = quadratic_length(ax, ay, bx, by);
                assert!(
                    actual.to_bits() == expected.to_bits()
                        || (actual.is_nan() && expected.is_nan()),
                    "{ax:?}, {ay:?}, {bx:?}, {by:?}: {actual:?} != {expected:?}"
                );
            }
        }
    }
}

#[test]
fn cubic_matches_scalar_for_special_and_finite_derivatives() {
    let values = [
        0.0,
        -0.0,
        f64::from_bits(1),
        f64::MIN_POSITIVE,
        0.1,
        -1.0,
        42.0,
        f64::MAX / 32.0,
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for &ax in &values {
        for &ay in &values {
            for &(bx, by, cx, cy) in &[
                (0.0, 0.0, 0.0, 0.0),
                (-ax, -ay, ax, ay),
                (ay, ax, -ay, -ax),
                (1.0, -1.0, 0.1, -0.1),
            ] {
                let expected = scalar_length(|t| {
                    let u = 1.0 - t;
                    hypot(
                        3.0 * (u * u * ax + 2.0 * u * t * bx + t * t * cx),
                        3.0 * (u * u * ay + 2.0 * u * t * by + t * t * cy),
                    )
                });
                let actual = cubic_length(ax, ay, bx, by, cx, cy);
                assert!(
                    actual.to_bits() == expected.to_bits()
                        || (actual.is_nan() && expected.is_nan()),
                    "{ax:?}, {ay:?}, {bx:?}, {by:?}, {cx:?}, {cy:?}: {actual:?} != {expected:?}"
                );
            }
        }
    }
}

#[test]
fn axis_aligned_paths_match_scalar_bit_for_bit() {
    let cases = [
        (10.0, 20.0, 30.0),
        (-10.0, 20.0, -30.0),
        (0.0, -0.0, 0.0),
        (1e-12, -5.5, 42.125),
        (1000.0, -1000.0, 1000.0),
    ];
    for (a, b, c) in cases {
        assert_eq!(
            quadratic_length(a, 0.0, b, 0.0).to_bits(),
            scalar_length(|t| hypot((1.0 - t) * a + t * b, 0.0)).to_bits()
        );
        assert_eq!(
            quadratic_length(0.0, a, 0.0, b).to_bits(),
            scalar_length(|t| hypot(0.0, (1.0 - t) * a + t * b)).to_bits()
        );
        assert_eq!(
            cubic_length(a, 0.0, b, 0.0, c, 0.0).to_bits(),
            scalar_length(|t| {
                let u = 1.0 - t;
                hypot(3.0 * (u * u * a + 2.0 * u * t * b + t * t * c), 0.0)
            })
            .to_bits()
        );
        assert_eq!(
            cubic_length(0.0, a, 0.0, b, 0.0, c).to_bits(),
            scalar_length(|t| {
                let u = 1.0 - t;
                hypot(0.0, 3.0 * (u * u * a + 2.0 * u * t * b + t * t * c))
            })
            .to_bits()
        );
    }
}

#[test]
fn right_angled_corners_match_scalar_bit_for_bit() {
    let values = [
        0.0,
        -0.0,
        f64::from_bits(1),
        -f64::MIN_POSITIVE,
        1e-160,
        28.284271247461902,
        -28.28427124746304,
        1234.5678,
        f64::MAX / 4.0,
    ];
    for a in values {
        for b in values {
            assert_eq!(
                quadratic_length(a, 0.0, -0.0, b).to_bits(),
                scalar_length(|t| hypot((1.0 - t) * a, t * b)).to_bits(),
                "{a:?}, {b:?}"
            );
            assert_eq!(
                quadratic_length(-0.0, a, b, 0.0).to_bits(),
                scalar_length(|t| hypot(t * b, (1.0 - t) * a)).to_bits(),
                "{a:?}, {b:?}"
            );
            // Only the magnitudes count.
            assert_eq!(
                quadratic_length(a, 0.0, 0.0, b).to_bits(),
                quadratic_length(-a, -0.0, 0.0, -b).to_bits(),
                "{a:?}, {b:?}"
            );
        }
    }
}
