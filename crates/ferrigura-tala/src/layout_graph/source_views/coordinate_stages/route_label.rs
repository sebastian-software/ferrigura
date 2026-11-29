// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/{label/label.go,geo/{math,point,route,vector}.go}.

use crate::Point;
use crate::route_output::{RoutedLabel, round_label_coordinate};

use super::super::cluster_optimization::source_mul_add;

impl RoutedLabel {
    pub(crate) fn source_top_left(self, route: &[Point], stroke_width: f64) -> Option<Point> {
        let (fraction, normal) = self.anchor.fraction_and_normal(self.percentage);
        let legs = route.windows(2).map(|pair| {
            let [from, to] = [pair[0], pair[1]];
            (from, to, leg_length(from, to))
        });
        let total_length = legs.clone().map(|(_, _, length)| length).sum::<f64>();
        let mut remaining = fraction * total_length;

        let mut last = None;
        for (from, to, length) in legs {
            if remaining <= length {
                return Some(self.source_top_left_at(
                    from,
                    to,
                    remaining / length,
                    normal,
                    stroke_width,
                ));
            }
            remaining -= length;
            last = Some((from, to, length));
        }
        last.map(|(from, to, length)| {
            self.source_top_left_at(from, to, 1.0 + remaining / length, normal, stroke_width)
        })
    }

    fn source_top_left_at(
        self,
        from: Point,
        to: Point,
        fraction: f64,
        normal: f64,
        stroke_width: f64,
    ) -> Point {
        let inverse = 1.0 - fraction;
        let mut x = source_mul_add(from.x, inverse, to.x * fraction);
        let mut y = source_mul_add(from.y, inverse, to.y * fraction);
        if normal != 0.0 {
            let padding = source_mul_add(stroke_width, 0.5, 5.0);
            let offset_x = source_mul_add(self.width, 0.5, padding);
            let offset_y = source_mul_add(self.height, 0.5, padding);
            let normal_x = from.y - to.y;
            let normal_y = to.x - from.x;
            // The ARM64 Go compiler fuses the other square in the inlined
            // GetUnitNormalVector than in Route.Length and GetPointAtDistance.
            let length = if from.x == to.x {
                normal_x.abs()
            } else if from.y == to.y {
                normal_y.abs()
            } else {
                source_mul_add(normal_y, normal_y, normal_x * normal_x).sqrt()
            };
            x = source_mul_add(normal_x / length * normal, offset_x, x);
            y = source_mul_add(normal_y / length * normal, offset_y, y);
        }
        Point {
            x: round_label_coordinate(source_mul_add(self.width, -0.5, x)),
            y: round_label_coordinate(source_mul_add(self.height, -0.5, y)),
        }
    }
}

pub(crate) fn source_label_route_length<E>(
    route: &[Point],
    mut step: impl FnMut() -> Result<(), E>,
) -> Result<f64, E> {
    let mut length = 0.0;
    for points in route.windows(2) {
        step()?;
        length += leg_length(points[0], points[1]);
    }
    Ok(length)
}

fn leg_length(from: Point, to: Point) -> f64 {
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
