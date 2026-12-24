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
        return batched_length(speed, |t| {
            let u = f64x4::ONE - t;
            (u * v_ax + t * v_bx).abs()
        });
    }
    if ax == 0.0 && bx == 0.0 {
        let v_ay = f64x4::splat(ay);
        let v_by = f64x4::splat(by);
        return batched_length(speed, |t| {
            let u = f64x4::ONE - t;
            (u * v_ay + t * v_by).abs()
        });
    }
    // A right angle between two axis-parallel tangents, as a rounded corner has: each component is
    // one derivative times its weight.
    if (ay == 0.0 && bx == 0.0) || (ax == 0.0 && by == 0.0) {
        let start = f64x4::splat(ax + ay);
        let end = f64x4::splat(bx + by);
        return batched_length(speed, |t| simd_hypot((f64x4::ONE - t) * start, t * end));
    }
    let v_ax = f64x4::splat(ax);
    let v_ay = f64x4::splat(ay);
    let v_bx = f64x4::splat(bx);
    let v_by = f64x4::splat(by);
    batched_length(speed, |t| {
        let u = f64x4::ONE - t;
        simd_hypot(u * v_ax + t * v_bx, u * v_ay + t * v_by)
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
        return batched_length(speed, |t| {
            let u = f64x4::ONE - t;
            (three * (u * u * v_ax + two * u * t * v_bx + t * t * v_cx)).abs()
        });
    }
    if ax == 0.0 && bx == 0.0 && cx == 0.0 {
        let v_ay = f64x4::splat(ay);
        let v_by = f64x4::splat(by);
        let v_cy = f64x4::splat(cy);
        return batched_length(speed, |t| {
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
        simd_hypot(
            three * (u2 * v_ax + two_ut * v_bx + t2 * v_cx),
            three * (u2 * v_ay + two_ut * v_by + t2 * v_cy),
        )
    })
}

#[inline]
fn simd_hypot(x: f64x4, y: f64x4) -> f64x4 {
    let x = x.abs();
    let y = y.abs();
    let max = x.fast_max(y);
    // For a nonzero maximum, its normalized component is exactly one. A zero
    // maximum produces NaN here, which must become the positive zero of V8 hypot.
    let ratio = x.fast_min(y) / max;
    let values = (ratio * ratio + f64x4::ONE).sqrt() * max;
    values.is_nan().select(f64x4::ZERO, values)
}

/// [`scalar_length`] with eight samples of the speed at a time from `speeds`, which gives the
/// values of `speed` for finite components: `hypot(v, 0)` is `|v|` bit for bit.
fn batched_length(speed: impl Fn(f64) -> f64, speeds: impl Fn(f64x4) -> f64x4) -> f64 {
    let h = 1.0 / STEPS as f64;
    let vh = f64x4::splat(h);
    let weights = f64x4::from([4.0, 2.0, 4.0, 2.0]);
    let four = f64x4::splat(4.0);
    let mut sum = speed(0.0) + speed(1.0);
    let mut i = 1;
    let mut index = f64x4::from([1.0, 2.0, 3.0, 4.0]);
    while i + 7 < STEPS {
        let next = index + four;
        for batch in [index, next] {
            for value in (weights * speeds(batch * vh)).to_array() {
                sum += value;
            }
        }
        index = next + four;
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
