// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labelgeom/arrowhead.go, d2target/d2target.go,
// lib/geo/{math,point,route,vector}.go and lib/label/label.go.

use super::{Anchor, PADDING, round_label_coordinate};
use crate::geometry::{go_max, source_mul_add};
use crate::{Error, Point};

pub(crate) fn route_label_top_left(
    points: &[Point],
    anchor: Anchor,
    percentage: f64,
    stroke: f64,
    [width, height]: [f64; 2],
) -> Result<Point, Error> {
    let (fraction, direction) = anchor.fraction_and_normal(percentage);
    let mut remaining = fraction * route_length(points);
    let mut last = None;
    for leg in points.windows(2) {
        let [start, end] = [leg[0], leg[1]];
        let length = source_leg_length(start, end);
        last = Some((start, end, length));
        if remaining <= length {
            return Ok(place_label(
                start,
                end,
                remaining / length,
                direction,
                stroke,
                [width, height],
            ));
        }
        remaining -= length;
    }
    let (start, end, length) = last.ok_or(Error::InvalidGraph)?;
    Ok(place_label(
        start,
        end,
        1.0 + remaining / length,
        direction,
        stroke,
        [width, height],
    ))
}

fn place_label(
    start: Point,
    end: Point,
    fraction: f64,
    side: f64,
    stroke: f64,
    [width, height]: [f64; 2],
) -> Point {
    let inverse = 1.0 - fraction;
    let mut point = Point {
        x: source_mul_add(start.x, inverse, end.x * fraction),
        y: source_mul_add(start.y, inverse, end.y * fraction),
    };
    if side != 0.0 {
        let normal = unit_normal(start, end);
        let gap = source_mul_add(stroke, 0.5, PADDING);
        let offset_x = source_mul_add(width, 0.5, gap);
        let offset_y = source_mul_add(height, 0.5, gap);
        point.x = source_mul_add(normal.x * side, offset_x, point.x);
        point.y = source_mul_add(normal.y * side, offset_y, point.y);
    }
    Point {
        x: round_label_coordinate(source_mul_add(-width, 0.5, point.x)),
        y: round_label_coordinate(source_mul_add(-height, 0.5, point.y)),
    }
}

pub(crate) fn endpoint_label_top_left(
    route: &[Point],
    endpoint: usize,
    arrowheads: [&str; 2],
    stroke: f64,
    size: [f64; 2],
) -> Result<Point, Error> {
    let [width, height] = size.map(f64::trunc);
    let last = route.len().checked_sub(2).ok_or(Error::InvalidGraph)?;
    let leg = if endpoint == 0 { 0 } else { last };
    let normal = unit_normal(route[leg + 1], route[leg]);
    let shift = source_mul_add(
        normal.y.abs(),
        source_mul_add(width, 0.5, PADDING),
        normal.x.abs() * source_mul_add(height, 0.5, PADDING),
    );
    let length = route_length(route);
    let along = if length > 0.0 { shift / length } else { 0.0 };
    let percentage = if endpoint == 0 { along } else { 1.0 - along };
    let mut point = route_label_top_left(
        route,
        Anchor::UnlockedTop,
        percentage,
        stroke,
        [width, height],
    )?;
    let arrowhead = if endpoint == 1 && arrowheads[1] != "none" {
        arrowheads[1]
    } else {
        arrowheads[0]
    };
    let height = arrowhead_height(arrowhead, stroke);
    if height > 0.0 {
        let offset = source_mul_add(-stroke, 0.5, source_mul_add(height, 0.5, 2.0)) - PADDING;
        if offset > 0.0 {
            point.x = source_mul_add(normal.x, offset, point.x);
            point.y = source_mul_add(normal.y, offset, point.y);
        }
    }
    Ok(point)
}

fn arrowhead_height(name: &str, stroke: f64) -> f64 {
    let (base, multiplier) = match name {
        "arrow" | "triangle" => (4.0, 4.0),
        "unfilled-triangle" => (7.0, 4.0),
        "line" => (0.0, 8.0),
        "filled-diamond" => (7.0, 3.5),
        "diamond" | "cf-one" | "cf-many" | "cf-one-required" | "cf-many-required" => (9.0, 4.5),
        "cross" => (7.0, 5.0),
        "circle" | "filled-circle" => (8.0, 5.0),
        "box" | "filled-box" => (6.0, 5.0),
        _ => (0.0, 0.0),
    };
    source_mul_add(go_max(2.0, stroke), multiplier, base)
}

fn route_length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|leg| source_leg_length(leg[0], leg[1]))
        .sum()
}

fn unit_normal(start: Point, end: Point) -> Point {
    let length = source_leg_length(start, end);
    Point {
        x: (start.y - end.y) / length,
        y: (end.x - start.x) / length,
    }
}

pub(crate) fn source_label_route_length<E>(
    route: &[Point],
    mut step: impl FnMut() -> Result<(), E>,
) -> Result<f64, E> {
    let mut length = 0.0;
    for points in route.windows(2) {
        step()?;
        length += source_leg_length(points[0], points[1]);
    }
    Ok(length)
}

pub(crate) fn source_leg_length(from: Point, to: Point) -> f64 {
    let x = from.x - to.x;
    let y = from.y - to.y;
    if from.x == to.x {
        y.abs()
    } else if from.y == to.y {
        x.abs()
    } else {
        source_mul_add(y, y, x * x).sqrt()
    }
}
