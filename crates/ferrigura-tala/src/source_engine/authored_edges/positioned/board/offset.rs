// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_alignment.go.

use super::{Board, MAX_GRAPH_SIZE, Point};

#[derive(Debug, PartialEq)]
pub(super) struct OffsetBounds {
    pub(super) axes: [[f64; 2]; 2],
}

impl OffsetBounds {
    pub(super) fn full() -> Self {
        Self {
            axes: [[-2.0 * MAX_GRAPH_SIZE, 2.0 * MAX_GRAPH_SIZE]; 2],
        }
    }

    pub(super) fn new(board: &Board<'_>) -> Self {
        let mut bounds = Self::full();
        for node in &board.nodes {
            let [x, y, w, h] = node.body;
            include(&mut bounds.axes[0], x, w, true);
            include(&mut bounds.axes[1], y, h, true);
        }
        for point in board.edges.iter().flat_map(|edge| &edge.path) {
            include(&mut bounds.axes[0], point.x, 0.0, false);
            include(&mut bounds.axes[1], point.y, 0.0, false);
        }
        bounds
    }

    pub(super) fn contains(&self, point: Point) -> bool {
        self.axes
            .iter()
            .zip([point.x, point.y])
            .all(|(&[lo, hi], value)| value == value.trunc() && value >= lo && value <= hi)
    }

    pub(super) fn select(&self, offsets: &[Point]) -> Point {
        let zero = Point { x: 0.0, y: 0.0 };
        let original: f64 = offsets.iter().map(|point| walking(*point)).sum();
        if original == 0.0 {
            return zero;
        }
        let xs = median_axis(offsets.iter().map(|point| point.x));
        let ys = median_axis(offsets.iter().map(|point| point.y));
        let mut candidates = vec![zero];
        for x in [xs.floor(), xs.ceil()] {
            for y in [ys.floor(), ys.ceil()] {
                candidates.push(Point { x, y });
            }
        }
        candidates.extend(
            offsets
                .iter()
                .filter(|p| p.x == p.x.trunc() && p.y == p.y.trunc())
                .copied(),
        );
        let mut best = zero;
        let mut best_fixed = -1;
        let mut best_travel = original;
        for probe in candidates {
            let [[min_x, max_x], [min_y, max_y]] = self.axes;
            let point = Point {
                x: min_x.max(max_x.min(probe.x)),
                y: min_y.max(max_y.min(probe.y)),
            };
            let mut fixed = 0;
            let mut total = 0.0;
            for anchor in offsets {
                fixed += i32::from(*anchor == point);
                total += (anchor.x - point.x).abs() + (anchor.y - point.y).abs();
            }
            if total > original {
                continue;
            }
            let shift = walking(point);
            let best_shift = walking(best);
            if fixed > best_fixed
                || fixed == best_fixed
                    && (total < best_travel
                        || total == best_travel
                            && (shift < best_shift
                                || shift == best_shift
                                    && (point.x < best.x || point.x == best.x && point.y < best.y)))
            {
                best_fixed = fixed;
                best_travel = total;
                best = point;
            }
        }
        best
    }
}

fn include([lo, hi]: &mut [f64; 2], value: f64, extent: f64, shape: bool) {
    *lo = lo.max((-MAX_GRAPH_SIZE - value).ceil());
    *hi = hi.min((MAX_GRAPH_SIZE - value - extent).floor());
    if shape && value.trunc() != value {
        if value > 0.0 {
            *lo = lo.max(-value.floor());
        } else {
            *hi = hi.min(-value.ceil());
        }
    }
}

fn median_axis(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable_by(f64::total_cmp);
    values[(values.len() - 1) / 2].max(0.0_f64.min(values[values.len() / 2]))
}

fn walking(point: Point) -> f64 {
    point.x.abs() + point.y.abs()
}

pub(super) fn offset([x0, y0, w0, h0]: [f64; 4], [x1, y1, w1, h1]: [f64; 4]) -> Point {
    Point {
        x: x0.trunc() - x1.trunc() + (w0.trunc() - w1.trunc()) / 2.0,
        y: y0.trunc() - y1.trunc() + (h0.trunc() - h1.trunc()) / 2.0,
    }
}
