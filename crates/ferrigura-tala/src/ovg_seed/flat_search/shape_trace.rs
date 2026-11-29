// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/trace.go, lib/shape/{shape,outline,shape_diamond,shape_hexagon,
// shape_cylinder,shape_step,shape_circle,shape_oval}.go, and lib/svg/path.go.

use crate::limits::Cancellation;
use crate::{Error, Point};

use super::super::ports::{PortShape, cylinder_arc_depth, step_wedge_width};
use super::flavors::segment_intersection;
use super::work::{GuardedScan, RouteScan};
use super::{Rectangle, euclidean};

mod bezier;
mod d2_shapes;
mod ellipse;
pub(crate) use d2_shapes::trace_d2_shape_border;

/// A positioned outline at the route tracing stage.
#[derive(Clone, Copy, Debug)]
pub enum ShapeOutline {
    Rectangle,
    Diamond,
    Hexagon,
    Circle,
    Oval,
    Cylinder,
    Step,
}

impl From<PortShape> for ShapeOutline {
    fn from(value: PortShape) -> Self {
        match value {
            PortShape::Square | PortShape::Table(_) => Self::Rectangle,
            PortShape::Diamond => Self::Diamond,
            PortShape::Circle => Self::Circle,
            PortShape::Oval => Self::Oval,
            PortShape::Cylinder => Self::Cylinder,
            PortShape::Hexagon => Self::Hexagon,
            PortShape::Step => Self::Step,
        }
    }
}

/// The rendered outline and its enclosing unmodified node box.
#[derive(Clone, Copy, Debug)]
pub struct PositionedOutline {
    pub shape: ShapeOutline,
    pub area: Rectangle,
}

/// Moves the start and end points to the two rendered outlines in routing
/// order. Curved routes may also be traced using their approach control point.
/// # Errors
/// Returns invalid graph for inconsistent route endpoints and a work limit
/// when the stage cannot trace every route. Mutations publish together.
pub fn trace_shape_borders(
    outlines: &[PositionedOutline],
    edges: &[[usize; 2]],
    paths: &mut [Vec<Point>],
    remaining: &mut usize,
) -> Result<(), Error> {
    trace_shape_borders_with_cancellation(outlines, edges, paths, remaining, Cancellation::None)
}

/// Traces both ends of each route in order and checks cancellation again
/// before publishing any endpoint.
///
/// # Errors
/// Returns invalid graph for inconsistent routes or non-finite route points.
/// Cancellation and work exhaustion leave the original route storage intact.
pub fn trace_shape_borders_with_cancellation(
    outlines: &[PositionedOutline],
    edges: &[[usize; 2]],
    paths: &mut [Vec<Point>],
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let mut work = GuardedScan::new(remaining, cancellation);
    work.check()?;
    if edges.len() != paths.len()
        || edges.iter().flatten().any(|&index| index >= outlines.len())
        || paths.iter().any(|path| path.len() == 1)
        || paths
            .iter()
            .flatten()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Err(Error::InvalidGraph);
    }
    let mut staged = Vec::with_capacity(paths.len());
    for (&[source, target], path) in edges.iter().zip(paths.iter()) {
        work.step()?;
        if path.is_empty() {
            staged.push(None);
            continue;
        }
        let end = path.len() - 1;
        let start = trace_shape_border(outlines[source], path[0], path[1]);
        let previous = if end == 1 { start } else { path[end - 1] };
        let finish = trace_shape_border(outlines[target], path[end], previous);
        staged.push(Some([start, finish]));
        work.step()?;
    }
    work.check()?;
    for (path, ends) in paths.iter_mut().zip(staged) {
        if let Some([start, finish]) = ends {
            path[0] = start;
            *path.last_mut().unwrap() = finish;
        }
    }
    Ok(())
}

/// Traces from the adjacent route point through the current box port and
/// returns the closest actual outline intersection in pinned Go precision.
#[must_use]
pub fn trace_shape_border(outline: PositionedOutline, port: Point, adjacent: Point) -> Point {
    let PositionedOutline { shape, area } = outline;
    let draw = match shape {
        ShapeOutline::Rectangle => return port,
        ShapeOutline::Diamond => Outline::diamond,
        ShapeOutline::Hexagon => Outline::hexagon,
        ShapeOutline::Circle | ShapeOutline::Oval => Outline::ellipse,
        ShapeOutline::Cylinder => Outline::cylinder,
        ShapeOutline::Step => Outline::step,
    };
    trace_outline(area, port, adjacent, draw)
}

fn trace_outline(area: Rectangle, port: Point, adjacent: Point, draw: fn(&mut Outline)) -> Point {
    let scale = if port.x == adjacent.x {
        area.height
    } else {
        area.width
    };
    let delta = Point {
        x: port.x - adjacent.x,
        y: port.y - adjacent.y,
    };
    let length = (delta.x * delta.x + delta.y * delta.y).sqrt();
    let unit = 1.0 / length;
    let extension = length + scale;
    let end = Point {
        x: adjacent.x + delta.x * unit * extension,
        y: adjacent.y + delta.y * unit * extension,
    };
    let mut outline = Outline::new(area, [adjacent, end], port);
    draw(&mut outline);
    Point {
        x: float32(outline.closest.x).round(),
        y: float32(outline.closest.y).round(),
    }
}

struct Outline {
    body: Rectangle,
    scale: Point,
    outline_start: Point,
    cursor: Point,
    trace: [Point; 2],
    port: Point,
    minimum: f64,
    closest: Point,
}

impl Outline {
    fn new(body: Rectangle, trace: [Point; 2], port: Point) -> Self {
        Self {
            body,
            scale: Point {
                x: body.width,
                y: body.height,
            },
            outline_start: port,
            cursor: port,
            trace,
            port,
            minimum: f64::INFINITY,
            closest: port,
        }
    }

    fn locate(&self, absolute: bool, [x, y]: [f64; 2]) -> Point {
        let base = if absolute {
            Point {
                x: self.body.x,
                y: self.body.y,
            }
        } else {
            self.cursor
        };
        let round = |value| {
            let snapped = (float32(value * 10_000.0) / 10_000.0).round();
            if snapped == 0.0 { 0.0 } else { snapped }
        };
        Point {
            x: round(base.x + self.scale.x * x),
            y: round(base.y + self.scale.y * y),
        }
    }

    fn start_at(&mut self, point: [f64; 2]) {
        self.cursor = self.locate(true, point);
        self.outline_start = self.cursor;
    }

    fn line(&mut self, absolute: bool, to: [f64; 2]) {
        let end = self.locate(absolute, to);
        self.line_to(end);
    }

    fn line_to(&mut self, end: Point) {
        let [from, to] = self.trace;
        if let Some(point) = outline_segment_intersection(self.cursor, end, from, to) {
            self.consider(point);
        }
        self.cursor = end;
    }

    fn cubic(&mut self, absolute: bool, control: [[f64; 2]; 3]) {
        let [first, second, last] = control.map(|p| self.locate(absolute, p));
        bezier::intersections([self.cursor, first, second, last], self.trace, |point| {
            self.consider(point)
        });
        self.cursor = last;
    }

    fn consider(&mut self, point: Point) {
        let distance = euclidean(self.port, point);
        if distance < self.minimum {
            self.minimum = distance;
            self.closest = point;
        }
    }

    fn diamond(&mut self) {
        self.scale.x /= 77.0;
        self.scale.y /= 76.9;
        self.start_at([38.5, 76.9]);
        self.cubic(false, [[-0.3, 0.0], [-0.5, -0.1], [-0.7, -0.3]]);
        self.line(true, [0.3, 39.2]);
        self.cubic(false, [[-0.4, -0.4], [-0.4, -1.0], [0.0, -1.4]]);
        self.line(true, [37.8, 0.3]);
        self.cubic(false, [[0.4, -0.4], [1.0, -0.4], [1.4, 0.0]]);
        self.line(false, [37.5, 37.5]);
        self.cubic(false, [[0.4, 0.4], [0.4, 1.0], [0.0, 1.4]]);
        self.line(true, [39.2, 76.6]);
        self.cubic(true, [[39.0, 76.8], [38.8, 76.9], [38.5, 76.9]]);
        self.line_to(self.outline_start);
    }

    fn hexagon(&mut self) {
        let shoulder = 43.6 / 87.3;
        self.start_at([0.25, 0.0]);
        for point in [
            [0.0, shoulder],
            [0.25, 1.0],
            [0.75, 1.0],
            [1.0, shoulder],
            [0.75, 0.0],
        ] {
            self.line(true, point);
        }
        self.line_to(self.outline_start);
    }
    fn ellipse(&mut self) {
        ellipse::intersections(self.body, self.trace, |point| self.consider(point));
    }

    fn cylinder(&mut self) {
        self.scale = Point { x: 1.0, y: 1.0 };
        let Rectangle { width, height, .. } = self.body;
        let arc = cylinder_arc_depth(height);
        let middle = width / 2.0;
        let left = width * 0.45;
        let right = width - left;
        let shaft = height - arc * 2.0;
        self.start_at([0.0, arc]);
        self.cubic(true, [[0.0, 0.0], [left, 0.0], [middle, 0.0]]);
        self.cubic(true, [[right, 0.0], [width, 0.0], [width, arc]]);
        self.line(false, [0.0, shaft]);
        self.cubic(true, [[width, height], [right, height], [middle, height]]);
        self.cubic(true, [[left, height], [0.0, height], [0.0, height - arc]]);
        self.line(false, [0.0, -shaft]);
        self.line_to(self.outline_start);
    }

    fn step(&mut self) {
        self.scale = Point { x: 1.0, y: 1.0 };
        let Rectangle { width, height, .. } = self.body;
        let wedge = step_wedge_width(width);
        self.start_at([0.0, 0.0]);
        for point in [
            [width - wedge, 0.0],
            [width, height / 2.0],
            [width - wedge, height],
            [0.0, height],
            [wedge, height / 2.0],
        ] {
            self.line(true, point);
        }
        self.line_to(self.outline_start);
    }
}

fn outline_segment_intersection(u0: Point, u1: Point, v0: Point, v1: Point) -> Option<Point> {
    if !cfg!(target_arch = "aarch64") {
        return segment_intersection(u0, u1, v0, v1);
    }

    // Go's arm64 compiler fuses the subtracted product in
    // internal/geomath.SegmentIntersection. At a shared vertex this can
    // move a segment parameter across the inclusive endpoint check.
    let udx = u1.x - u0.x;
    let vdx = v1.x - v0.x;
    let uvdx = v0.x - u0.x;
    let udy = u1.y - u0.y;
    let vdy = v1.y - v0.y;
    let uvdy = v0.y - u0.y;
    let denominator = (-udx).mul_add(vdy, udy * vdx);
    if denominator == 0.0 {
        return None;
    }
    let s = (-uvdx).mul_add(vdy, vdx * uvdy) / denominator;
    let t = (-uvdx).mul_add(udy, udx * uvdy) / denominator;
    if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
        return None;
    }
    Some(Point {
        x: u0.x + (s * udx).round(),
        y: u0.y + (s * udy).round(),
    })
}

#[allow(clippy::cast_possible_truncation)]
fn float32(value: f64) -> f64 {
    f64::from(value as f32)
}

#[cfg(test)]
mod tests;
