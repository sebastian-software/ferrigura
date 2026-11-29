// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg,ovg_resource,tuning}.go.

use super::{
    SourceOvgBuild, SourceRouteGuard,
    edge_fill::{near_counted, tight_bounds},
    ports::SourceOvg,
};
use crate::layout_graph::geometry::Bounds;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::{Error, Point};

const PADDING: f64 = 20.0;
const LAYERS: std::ops::RangeInclusive<u8> = 1..=3;

impl SourceOvg {
    pub(crate) fn bounds(
        &self,
        arena: &GraphArena,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<Bounds, Error> {
        tight_bounds(arena, &self.inside, work, stage)
    }

    pub(crate) fn add_boundary_layers(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        [[left, right], [top, bottom]]: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let active = &arena.view(view).nodes;
        for layer in LAYERS {
            work.step(stage)?;
            let offset = PADDING * f64::from(layer);
            // Go ranges over the slice length at the start of each layer.
            for index in 0..self.active.len() {
                work.step(stage)?;
                let Point { x, y } = self.vertices[self.active[index]].point;
                // At a corner the later horizontal condition wins.
                let candidate = if x == right {
                    Point { x: x + offset, y }
                } else if x == left {
                    Point { x: x - offset, y }
                } else if y == bottom {
                    Point { x, y: y + offset }
                } else if y == top {
                    Point { x, y: y - offset }
                } else {
                    continue;
                };
                self.add_independent_boundary_point(arena, active, candidate, work, stage)?;
            }
        }
        Ok(())
    }

    pub(crate) fn add_corners(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        [[left, right], [top, bottom]]: Bounds,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.check()?;
        let active = &arena.view(view).nodes;
        for layer in LAYERS {
            work.step(stage)?;
            let offset = PADDING * f64::from(layer);
            let [left, right, top, bottom] =
                [left - offset, right + offset, top - offset, bottom + offset];
            for [x, y] in [[left, top], [right, top], [right, bottom], [left, bottom]] {
                self.add_independent_boundary_point(arena, active, Point { x, y }, work, stage)?;
            }
        }
        work.check()
    }

    fn add_independent_boundary_point(
        &mut self,
        arena: &GraphArena,
        active: &[usize],
        point: Point,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        let (near, steps) = near_counted(arena, active, point)?;
        work.step_many(stage, steps)?;
        if !near {
            self.add_point(point, work, stage)?;
        }
        Ok(())
    }
}
