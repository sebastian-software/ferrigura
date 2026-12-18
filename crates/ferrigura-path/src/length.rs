//! Bézier length with the renderer's composite Simpson rule.

use ferrigura_jsmath::hypot;
use wide::f64x4;

const STEPS: usize = 2000;

/// Integrates the speed of a quadratic Bézier with endpoint derivatives `(ax, ay)` and `(bx, by)`.
///
/// Samples are accumulated in scalar order to preserve the renderer's floating-point results.
#[must_use]
pub fn quadratic_length(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let speed = |t: f64| hypot((1.0 - t) * ax + t * bx, (1.0 - t) * ay + t * by);
    // This bound ensures the interpolated components and their magnitudes remain finite.
    // Nonfinite and extreme inputs retain V8 hypot's original special-value behavior.
    if ![ax, ay, bx, by].iter().all(|v| v.abs() <= f64::MAX / 4.0) {
        return scalar_length(speed);
    }
    if ay == 0.0 && by == 0.0 {
        let v_ax = f64x4::splat(ax);
        let v_bx = f64x4::splat(bx);
        return batched_axis_length(speed, |t| {
            let u = f64x4::ONE - t;
            (u * v_ax + t * v_bx).abs()
        });
    }
    if ax == 0.0 && bx == 0.0 {
        let v_ay = f64x4::splat(ay);
        let v_by = f64x4::splat(by);
        return batched_axis_length(speed, |t| {
            let u = f64x4::ONE - t;
            (u * v_ay + t * v_by).abs()
        });
    }
    let v_ax = f64x4::splat(ax);
    let v_ay = f64x4::splat(ay);
    let v_bx = f64x4::splat(bx);
    let v_by = f64x4::splat(by);
    batched_length(speed, |t| {
        let u = f64x4::ONE - t;
        (u * v_ax + t * v_bx, u * v_ay + t * v_by)
    })
}

/// Integrates a cubic Bézier using its three successive control-point differences.
///
/// Samples are accumulated in scalar order to preserve the renderer's floating-point results.
#[must_use]
pub fn cubic_length(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> f64 {
    let speed = |t: f64| {
        let u = 1.0 - t;
        hypot(
            3.0 * (u * u * ax + 2.0 * u * t * bx + t * t * cx),
            3.0 * (u * u * ay + 2.0 * u * t * by + t * t * cy),
        )
    };
    // Keep all intermediate components finite; exceptional inputs use V8 hypot directly.
    if ![ax, ay, bx, by, cx, cy]
        .iter()
        .all(|v| v.abs() <= f64::MAX / 32.0)
    {
        return scalar_length(speed);
    }
    let three = f64x4::splat(3.0);
    let two = f64x4::splat(2.0);
    if ay == 0.0 && by == 0.0 && cy == 0.0 {
        let v_ax = f64x4::splat(ax);
        let v_bx = f64x4::splat(bx);
        let v_cx = f64x4::splat(cx);
        return batched_axis_length(speed, |t| {
            let u = f64x4::ONE - t;
            (three * (u * u * v_ax + two * u * t * v_bx + t * t * v_cx)).abs()
        });
    }
    if ax == 0.0 && bx == 0.0 && cx == 0.0 {
        let v_ay = f64x4::splat(ay);
        let v_by = f64x4::splat(by);
        let v_cy = f64x4::splat(cy);
        return batched_axis_length(speed, |t| {
            let u = f64x4::ONE - t;
            (three * (u * u * v_ay + two * u * t * v_by + t * t * v_cy)).abs()
        });
    }
    let v_ax = f64x4::splat(ax);
    let v_ay = f64x4::splat(ay);
    let v_bx = f64x4::splat(bx);
    let v_by = f64x4::splat(by);
    let v_cx = f64x4::splat(cx);
    let v_cy = f64x4::splat(cy);
    batched_length(speed, |t| {
        let u = f64x4::ONE - t;
        let u2 = u * u;
        let two_ut = two * u * t;
        let t2 = t * t;
        (
            three * (u2 * v_ax + two_ut * v_bx + t2 * v_cx),
            three * (u2 * v_ay + two_ut * v_by + t2 * v_cy),
        )
    })
}

#[inline]
fn simd_hypot(x: f64x4, y: f64x4) -> [f64; 4] {
    let x = x.abs();
    let y = y.abs();
    let max = x.fast_max(y);
    // For a nonzero maximum, its normalized component is exactly one. A zero
    // maximum produces NaN here, which must become the positive zero of V8 hypot.
    let ratio = x.fast_min(y) / max;
    let values = (ratio * ratio + f64x4::ONE).sqrt() * max;
    values.is_nan().select(f64x4::ZERO, values).to_array()
}

/// Fast path when one derivative component is identically zero: `hypot(v, 0) == |v|` bit-for-bit
/// for all finite `v`, avoiding every SIMD division and square root.
fn batched_axis_length(speed: impl Fn(f64) -> f64, magnitude: impl Fn(f64x4) -> f64x4) -> f64 {
    let h = 1.0 / STEPS as f64;
    let vh = f64x4::splat(h);
    let mut sum = speed(0.0) + speed(1.0);
    let mut i = 1;
    while i + 7 < STEPS {
        let t0 = f64x4::from([i as f64, (i + 1) as f64, (i + 2) as f64, (i + 3) as f64]) * vh;
        let t1 = f64x4::from([
            (i + 4) as f64,
            (i + 5) as f64,
            (i + 6) as f64,
            (i + 7) as f64,
        ]) * vh;
        let v0 = magnitude(t0).to_array();
        let v1 = magnitude(t1).to_array();
        sum += 4.0 * v0[0];
        sum += 2.0 * v0[1];
        sum += 4.0 * v0[2];
        sum += 2.0 * v0[3];
        sum += 4.0 * v1[0];
        sum += 2.0 * v1[1];
        sum += 4.0 * v1[2];
        sum += 2.0 * v1[3];
        i += 8;
    }
    while i < STEPS {
        sum += (if i % 2 == 1 { 4.0 } else { 2.0 }) * speed(i as f64 * h);
        i += 1;
    }
    sum * h / 3.0
}

fn batched_length(speed: impl Fn(f64) -> f64, components: impl Fn(f64x4) -> (f64x4, f64x4)) -> f64 {
    let h = 1.0 / STEPS as f64;
    let vh = f64x4::splat(h);
    let mut sum = speed(0.0) + speed(1.0);
    let mut i = 1;
    while i + 7 < STEPS {
        let t0 = f64x4::from([i as f64, (i + 1) as f64, (i + 2) as f64, (i + 3) as f64]) * vh;
        let t1 = f64x4::from([
            (i + 4) as f64,
            (i + 5) as f64,
            (i + 6) as f64,
            (i + 7) as f64,
        ]) * vh;
        let (x0, y0) = components(t0);
        let (x1, y1) = components(t1);
        let v0 = simd_hypot(x0, y0);
        let v1 = simd_hypot(x1, y1);
        sum += 4.0 * v0[0];
        sum += 2.0 * v0[1];
        sum += 4.0 * v0[2];
        sum += 2.0 * v0[3];
        sum += 4.0 * v1[0];
        sum += 2.0 * v1[1];
        sum += 4.0 * v1[2];
        sum += 2.0 * v1[3];
        i += 8;
    }
    while i < STEPS {
        sum += (if i % 2 == 1 { 4.0 } else { 2.0 }) * speed(i as f64 * h);
        i += 1;
    }
    sum * h / 3.0
}

fn scalar_length(speed: impl Fn(f64) -> f64) -> f64 {
    let h = 1.0 / STEPS as f64;
    let mut sum = speed(0.0) + speed(1.0);
    for i in 1..STEPS {
        let weight = if i % 2 == 1 { 4.0 } else { 2.0 };
        sum += weight * speed(i as f64 * h);
    }
    sum * h / 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_scalar_for_special_and_finite_derivatives() {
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
            // Quadratic horizontal & vertical.
            assert_eq!(
                quadratic_length(a, 0.0, b, 0.0).to_bits(),
                scalar_length(|t| hypot((1.0 - t) * a + t * b, 0.0)).to_bits()
            );
            assert_eq!(
                quadratic_length(0.0, a, 0.0, b).to_bits(),
                scalar_length(|t| hypot(0.0, (1.0 - t) * a + t * b)).to_bits()
            );
            // Cubic horizontal & vertical.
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
}
