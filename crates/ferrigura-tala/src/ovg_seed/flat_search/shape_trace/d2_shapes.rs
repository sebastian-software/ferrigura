// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, lib/shape/shape_{parallelogram,document,queue,page,
// package,callout,stored_data,person,c4_person,cloud}.go.

use super::{Outline, Point, Rectangle, cylinder_arc_depth, ellipse, trace_outline};
use crate::node_shape::D2ShapeKind;

pub(crate) fn trace_d2_shape_border(
    kind: D2ShapeKind,
    area: Rectangle,
    port: Point,
    adjacent: Point,
) -> Point {
    use D2ShapeKind::*;
    let draw = match kind {
        Parallelogram => Outline::parallelogram,
        Document => Outline::document,
        Cylinder => Outline::cylinder,
        Queue => Outline::queue,
        Page => Outline::page,
        Package => Outline::package,
        Step => Outline::step,
        Callout => Outline::callout,
        StoredData => Outline::stored_data,
        Person => Outline::person,
        C4Person => Outline::c4_person,
        Diamond => Outline::diamond,
        Oval | Circle => Outline::ellipse,
        Hexagon => Outline::hexagon,
        Cloud => Outline::cloud,
        Square | RealSquare | Table | Class | Text | Code | Image => return port,
    };
    trace_outline(area, port, adjacent, draw)
}

impl Outline {
    fn unscaled_size(&mut self) -> [f64; 2] {
        self.scale = Point { x: 1.0, y: 1.0 };
        [self.body.width, self.body.height]
    }

    fn horizontal(&mut self, absolute: bool, x: f64) {
        let mut end = self.locate(absolute, [x, 0.0]);
        if absolute {
            end.y = self.cursor.y;
        }
        self.line_to(end);
    }

    fn vertical(&mut self, absolute: bool, y: f64) {
        let mut end = self.locate(absolute, [0.0, y]);
        if absolute {
            end.x = self.cursor.x;
        }
        self.line_to(end);
    }

    fn parallelogram(&mut self) {
        let [width, height] = self.unscaled_size();
        let wedge = if width <= 26.0 { width / 2.0 } else { 26.0 };
        self.start_at([wedge, 0.0]);
        self.line(true, [width, 0.0]);
        self.line(true, [width - wedge, height]);
        self.line(true, [0.0, height]);
        self.line(true, [0.0, height]);
        self.line_to(self.outline_start);
    }

    fn document(&mut self) {
        let bottom = 16.3 / 18.925;
        let lower = 12.8 / 18.925;
        let upper = 19.8 / 18.925;
        self.start_at([0.0, bottom]);
        self.line(true, [0.0, 0.0]);
        self.line(true, [1.0, 0.0]);
        self.line(true, [1.0, bottom]);
        self.cubic(
            true,
            [[5.0 / 6.0, lower], [2.0 / 3.0, lower], [0.5, bottom]],
        );
        self.cubic(
            true,
            [[1.0 / 3.0, upper], [1.0 / 6.0, upper], [0.0, bottom]],
        );
        self.line_to(self.outline_start);
    }

    fn queue(&mut self) {
        let [width, height] = self.unscaled_size();
        let arc = cylinder_arc_depth(width);
        let control = height * 0.45;
        let shaft = width - 2.0 * arc;
        self.start_at([arc, 0.0]);
        self.horizontal(false, shaft);
        self.cubic(
            true,
            [[width, 0.0], [width, control], [width, height / 2.0]],
        );
        self.cubic(
            true,
            [
                [width, height - control],
                [width, height],
                [width - arc, height],
            ],
        );
        self.horizontal(false, -shaft);
        self.cubic(
            true,
            [[0.0, height], [0.0, height - control], [0.0, height / 2.0]],
        );
        self.cubic(true, [[0.0, control], [0.0, 0.0], [arc, 0.0]]);
        self.line_to(self.outline_start);
    }

    fn page(&mut self) {
        let [width, height] = self.unscaled_size();
        self.start_at([0.5, 0.0]);
        self.horizontal(true, width - 20.8164);
        self.cubic(
            true,
            [
                [width - 19.6456, 0.0],
                [width - 18.521, 0.456_297],
                [width - 17.6811, 1.272_02],
            ],
        );
        self.line(true, [width - 1.3647, 17.12]);
        self.cubic(
            true,
            [[width - 0.4923, 17.9674], [width, 19.1318], [width, 20.348]],
        );
        self.vertical(true, height - 0.5);
        self.cubic(
            true,
            [
                [width, height - 0.2239],
                [width - 0.2239, height],
                [width - 0.5, height],
            ],
        );
        self.horizontal(true, 0.499_999);
        self.cubic(
            true,
            [
                [0.223_857, height],
                [0.0, height - 0.2239],
                [0.0, height - 0.5],
            ],
        );
        self.vertical(true, 0.499_999);
        self.cubic(true, [[0.0, 0.223_857], [0.223_857, 0.0], [0.5, 0.0]]);
        self.line_to(self.outline_start);
    }

    fn package(&mut self) {
        let [width, height] = self.unscaled_size();
        let mut top_width = width * 0.5;
        if width >= 100.0 {
            top_width = top_width.clamp(50.0, 150.0);
        }
        let top_height = (height * 0.2).min(55.0);
        self.start_at([0.0, 0.0]);
        self.line(true, [top_width, 0.0]);
        self.line(true, [top_width, top_height]);
        self.line(true, [width, top_height]);
        self.line(true, [width, height]);
        self.line(true, [0.0, height]);
        self.line_to(self.outline_start);
    }

    fn callout(&mut self) {
        let [width, height] = self.unscaled_size();
        let tip_width = (width / 2.0).min(30.0);
        let tip_height = (height / 2.0).min(45.0);
        self.start_at([0.0, 0.0]);
        self.vertical(false, height - tip_height);
        self.horizontal(false, width / 2.0);
        self.vertical(false, tip_height);
        self.line(false, [tip_width, -tip_height]);
        self.horizontal(false, width / 2.0 - tip_width);
        self.vertical(false, -(height - tip_height));
        self.horizontal(false, -width);
        self.line_to(self.outline_start);
    }

    fn stored_data(&mut self) {
        let [width, height] = self.unscaled_size();
        let wedge = (width / 2.0).min(15.0);
        let control_x = wedge * 0.27;
        let control_y = height * 0.27;
        self.start_at([wedge, 0.0]);
        self.horizontal(false, width - wedge);
        self.cubic(
            true,
            [
                [width - control_x, 0.0],
                [width - wedge, control_y],
                [width - wedge, height / 2.0],
            ],
        );
        self.cubic(
            true,
            [
                [width - wedge, height - control_y],
                [width - control_x, height],
                [width, height],
            ],
        );
        self.horizontal(false, -(width - wedge));
        self.cubic(
            true,
            [
                [wedge - control_x, height],
                [0.0, height - control_y],
                [0.0, height / 2.0],
            ],
        );
        self.cubic(
            true,
            [[0.0, control_y], [wedge - control_x, 0.0], [wedge, 0.0]],
        );
        self.line_to(self.outline_start);
    }

    fn person(&mut self) {
        self.scale.x /= 68.3;
        self.scale.y /= 77.4;
        self.start_at([68.3, 77.4]);
        self.horizontal(true, 0.0);
        self.vertical(false, -1.1);
        self.cubic(false, [[0.0, -13.2], [7.5, -25.1], [19.3, -30.8]]);
        self.cubic(true, [[12.8, 40.9], [8.9, 33.4], [8.9, 25.2]]);
        self.cubic(true, [[8.9, 11.3], [20.2, 0.0], [34.1, 0.0]]);
        self.cubic(false, [[13.9, 0.0], [25.2, 11.3], [25.2, 25.2]]);
        self.cubic(false, [[0.0, 8.2], [-3.8, 15.6], [-10.4, 20.4]]);
        self.cubic(false, [[11.8, 5.7], [19.3, 17.6], [19.3, 30.8]]);
        self.vertical(false, 1.0);
        self.horizontal(true, 68.3);
        self.line_to(self.outline_start);
    }

    fn c4_person(&mut self) {
        let [width, height] = self.unscaled_size();
        let head_radius = width * 0.22;
        let body_top = head_radius + head_radius * 0.8;
        let body_height = height - body_top;
        let radius = (width * 0.175).min(body_height * 0.25);
        let control = 4.0 * (std::f64::consts::SQRT_2 - 1.0) / 3.0 * radius;
        self.start_at([0.0, body_top + radius]);
        self.cubic(
            false,
            [[0.0, -control], [control, -radius], [radius, -radius]],
        );
        self.horizontal(false, width - 2.0 * radius);
        self.cubic(false, [[control, 0.0], [radius, control], [radius, radius]]);
        self.vertical(false, body_height - 2.0 * radius);
        self.cubic(
            false,
            [[0.0, control], [-control, radius], [-radius, radius]],
        );
        self.horizontal(false, -(width - 2.0 * radius));
        self.cubic(
            false,
            [[-control, 0.0], [-radius, -control], [-radius, -radius]],
        );
        self.line_to(self.outline_start);
        let center = Point {
            x: self.body.x + width / 2.0,
            y: self.body.y + head_radius,
        };
        ellipse::intersections_at(center, [head_radius; 2], self.trace, |point| {
            self.consider(point)
        });
    }

    fn cloud(&mut self) {
        self.scale.x /= 834.0;
        self.scale.y /= 523.0;
        self.start_at([137.833, 182.833]);
        self.cubic(false, [[0.0, 5.556], [-5.556, 11.111], [-11.111, 11.111]]);
        self.cubic(
            false,
            [[-70.833, 6.944], [-126.389, 77.778], [-126.389, 163.889]],
        );
        self.cubic(false, [[0.0, 91.667], [62.5, 165.278], [141.667, 165.278]]);
        self.horizontal(false, 537.5);
        self.cubic(
            false,
            [[84.723, 0.0], [154.167, -79.167], [154.167, -175.0]],
        );
        self.cubic(
            false,
            [[0.0, -91.667], [-63.89, -168.056], [-144.444, -173.611]],
        );
        self.cubic(false, [[-5.556, 0.0], [-11.111, -4.167], [-12.5, -11.111]]);
        self.cubic(
            false,
            [[-18.056, -93.055], [-101.39, -162.5], [-198.611, -162.5]],
        );
        self.cubic(
            false,
            [[-63.889, 0.0], [-120.834, 29.167], [-156.944, 75.0]],
        );
        self.cubic(false, [[-4.167, 5.556], [-11.111, 6.945], [-15.278, 5.556]]);
        self.cubic(
            false,
            [[-13.889, -5.556], [-29.166, -8.333], [-45.833, -8.333]],
        );
        self.cubic(
            true,
            [[196.167, 71.722], [143.389, 120.333], [137.833, 182.833]],
        );
        self.line_to(self.outline_start);
    }
}
