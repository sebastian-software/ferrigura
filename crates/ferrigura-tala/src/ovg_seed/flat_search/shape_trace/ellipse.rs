// SPDX-License-Identifier: MPL-2.0
// D2 TALA b463ea5, lib/geo/{ellipse,point}.go.

use crate::Point;

use super::Rectangle;

pub(super) fn intersections(area: Rectangle, trace: [Point; 2], hit: impl FnMut(Point)) {
    let a = area.width / 2.0;
    let b = area.height / 2.0;
    let center = Point {
        x: area.x + a,
        y: area.y + b,
    };
    intersections_at(center, [a, b], trace, hit);
}

pub(super) fn intersections_at(
    center: Point,
    [a, b]: [f64; 2],
    [first, last]: [Point; 2],
    mut hit: impl FnMut(Point),
) {
    if a <= 0.0 || b <= 0.0 {
        return;
    }
    let from = Point {
        x: first.x - center.x,
        y: first.y - center.y,
    };
    let to = Point {
        x: last.x - center.x,
        y: last.y - center.y,
    };
    let mut translate = |point: Point| {
        hit(Point {
            x: point.x + center.x,
            y: point.y + center.y,
        })
    };
    let a_squared = a * a;
    let b_squared = b * b;
    if from.x == to.x {
        let y = b * (a_squared - from.x * from.x).sqrt() / a;
        let within = |point| from.y.min(to.y) <= point && point <= from.y.max(to.y);
        if within(y) {
            translate(Point { x: from.x, y });
        }
        if y != 0.0 && within(-y) {
            translate(Point { x: from.x, y: -y });
        }
        return;
    }
    let slope = (to.y - from.y) / (to.x - from.x);
    let intercept = from.y - slope * from.x;
    let denominator = a_squared * slope * slope + b_squared;
    let root = (a_squared * b_squared * (denominator - intercept * intercept)).sqrt();
    let x = -slope * intercept * a_squared;
    let y = intercept * b_squared;
    let first = Point {
        x: (x + root) / denominator,
        y: (y + slope * root) / denominator,
    };
    let second = Point {
        x: (x - root) / denominator,
        y: (y - slope * root) / denominator,
    };
    for point in [Some(first), (first != second).then_some(second)]
        .into_iter()
        .flatten()
    {
        if distance_to_segment(point, from, to) < 0.0001 {
            translate(point);
        }
    }
}

fn distance_to_segment(point: Point, from: Point, to: Point) -> f64 {
    let x = to.x - from.x;
    let y = to.y - from.y;
    let dot = (point.x - from.x) * x + (point.y - from.y) * y;
    let length = x * x + y * y;
    let parameter = if length == 0.0 { -1.0 } else { dot / length };
    let closest = if parameter < 0.0 {
        from
    } else if parameter > 1.0 {
        to
    } else {
        Point {
            x: from.x + parameter * x,
            y: from.y + parameter * y,
        }
    };
    let x = point.x - closest.x;
    let y = point.y - closest.y;
    (x * x + y * y).sqrt()
}
