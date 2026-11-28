// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, lib/geo/bezier.go.

use crate::Point;

const PRECISION: f64 = 0.0001;

pub(super) fn intersections(
    curve: [Point; 4],
    trace: [Point; 2],
    mut intersect: impl FnMut(Point),
) {
    let [from, to] = trace;
    let dy = to.y - from.y;
    let dx = to.x - from.x;
    let line_offset = from.x * (from.y - to.y) + from.y * (to.x - from.x);
    let x = coefficients(curve.map(|p| p.x));
    let y = coefficients(curve.map(|p| p.y));
    let mut crossing = std::array::from_fn(|index| dy * x[index] - dx * y[index]);
    crossing[3] += line_offset;
    let apply = |[a, b, c, d]: [f64; 4], t| a * t * t * t + b * t * t + c * t + d;
    for t in cubic_roots(crossing) {
        let point = Point {
            x: apply(x, t),
            y: apply(y, t),
        };
        let s = if dx != 0.0 {
            (point.x - from.x) / dx
        } else {
            (point.y - from.y) / dy
        };
        if in_segment(t) && in_segment(s) {
            intersect(point);
        }
    }
}

fn coefficients([a, b, c, d]: [f64; 4]) -> [f64; 4] {
    [
        -a + 3.0 * b - 3.0 * c + d,
        3.0 * a - 6.0 * b + 3.0 * c,
        -3.0 * a + 3.0 * b,
        a,
    ]
}

fn compare(a: f64, b: f64) -> i8 {
    if (a - b).abs() < PRECISION {
        0
    } else if a < b {
        -1
    } else {
        1
    }
}

fn in_segment(value: f64) -> bool {
    compare(value, 0.0) >= 0 && compare(value, 1.0) <= 0
}

fn ordered(mut roots: [f64; 3]) -> [f64; 3] {
    loop {
        let mut flipped = false;
        for index in 0..roots.len() - 1 {
            let first = roots[index];
            let second = roots[index + 1];
            if compare(second, 0.0) >= 0 && (compare(first, second) > 0 || compare(first, 0.0) < 0)
            {
                roots.swap(index, index + 1);
                flipped = true;
            }
        }
        if !flipped {
            return roots;
        }
    }
}

fn valid_root(value: f64) -> f64 {
    if in_segment(value) { value } else { -1.0 }
}

fn cubic_roots([a, b, c, d]: [f64; 4]) -> [f64; 3] {
    if compare(a, 0.0) == 0 {
        if compare(b, 0.0) == 0 {
            return ordered([valid_root(-(d / c)), -1.0, -1.0]);
        }
        let quadratic = c.powi(2) - 4.0 * b * d;
        if compare(quadratic, 0.0) >= 0 {
            let root = quadratic.sqrt();
            return ordered([
                valid_root(-((root + c) / (2.0 * b))),
                (root - c) / (2.0 * b),
                -1.0,
            ]);
        }
    }
    let [b, c, d] = [b / a, c / a, d / a];
    let q = (3.0 * c - b.powi(2)) / 9.0;
    let r = (9.0 * b * c - 27.0 * d - 2.0 * b.powi(3)) / 54.0;
    let discriminant = q.powi(3) + r.powi(2);
    let roots = if compare(discriminant, 0.0) >= 0 {
        let cube_root = |n: f64| {
            let sign = if n < 0.0 { -1.0 } else { 1.0 };
            sign * n.abs().powf(1.0 / 3.0)
        };
        let s = cube_root(r + discriminant.sqrt());
        let t = cube_root(r - discriminant.sqrt());
        let first = -b / 3.0 + (s + t);
        if compare((3.0_f64.sqrt() * (s - t) / 2.0).abs(), 0.0) == 0 {
            let second = -b / 3.0 - (s + t) / 2.0;
            [first, second, second]
        } else {
            [first, -1.0, -1.0]
        }
    } else {
        let theta = (r / (-q.powi(3)).sqrt()).acos();
        let factor = 2.0 * (-q).sqrt();
        [0.0, 2.0, 4.0]
            .map(|angle| factor * ((theta + angle * std::f64::consts::PI) / 3.0).cos() - b / 3.0)
    };
    ordered(roots.map(valid_root))
}
