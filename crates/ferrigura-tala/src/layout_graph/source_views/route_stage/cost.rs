// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{cluster_route_guard,cost,tuning}.go.

use super::{GraphArena, SourceRouteWork};
use crate::balance::non_shared_crossing_by;
use crate::layout_graph::geometry::source_orientation;
use crate::ovg_seed::flat_search::cost_by_turns;
use crate::{Error, Point};

const CROSSING_WEIGHT: f64 = 0.110_592;

impl GraphArena {
    pub(crate) fn source_estimate_route_cost(
        &self,
        points: &[Point],
        current: Option<usize>,
        all_edges: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<f64, Error> {
        estimate_route_cost(
            points,
            current,
            all_edges,
            |edge| self.port_path(edge),
            work,
        )
    }
}

pub(super) fn estimate_route_cost<'a>(
    points: &[Point],
    current: Option<usize>,
    all_edges: &[usize],
    path: impl Fn(usize) -> &'a [Point],
    work: &mut impl SourceRouteWork,
) -> Result<f64, Error> {
    let mut length = 0.0;
    for pair in points.windows(2) {
        work.step()?;
        length += route_distance(pair[0], pair[1]);
    }
    let cost = length * cost_by_turns(points.len().saturating_sub(2));
    let mut crossings = 0_i64;
    for &other in all_edges {
        work.step()?;
        if current == Some(other) {
            continue;
        }
        let path = path(other);
        for first in points.windows(2) {
            for second in path.windows(2) {
                work.step()?;
                crossings += i64::from(non_shared_crossing_by(first, second, source_orientation));
            }
        }
    }
    Ok(source_add_product(cost, CROSSING_WEIGHT, crossings as f64))
}

pub(super) fn route_distance(first: Point, second: Point) -> f64 {
    let dx = first.x - second.x;
    let dy = first.y - second.y;
    if first.x == second.x {
        dy.abs()
    } else if first.y == second.y {
        dx.abs()
    } else {
        source_add_product(dx * dx, dy, dy).sqrt()
    }
}

/// Go's ARM64 compiler combines a product with the preceding sum.
pub(super) fn source_add_product(sum: f64, a: f64, b: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, sum)
    } else {
        sum + a * b
    }
}
