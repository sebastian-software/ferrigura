// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{sized_optimizer,optimizer_unoccupied}.go.

use super::*;
use crate::sizeless::{CheckedOffsets, MAX_PLACEMENT_CANDIDATES};

#[derive(Clone, Copy)]
pub(crate) struct NearestPlacement {
    pub(crate) view: ViewId,
    pub(crate) node: usize,
    pub(crate) median: Point,
    pub(crate) fixed_origin: Option<Point>,
    pub(crate) minimize_self: bool,
}

impl OptimizerSpatialIndex {
    pub(crate) fn closest_unoccupied(
        &mut self,
        arena: &GraphArena,
        input: NearestPlacement,
        mut checked: Option<&mut CheckedOffsets>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<i32, GuardedOptimizerError> {
        let state = arena
            .node_state
            .get(input.node)
            .ok_or(Error::InvalidGraph)?;
        state.graph.ok_or(Error::InvalidGraph)?;
        if state.top_left.is_none() {
            return Err(Error::InvalidGraph.into());
        }
        let cell = arena.view(input.view).cell_size;
        if cell <= 0.0 || !cell.is_finite() {
            return Err(Error::InvalidGraph.into());
        }
        if checked
            .as_ref()
            .is_some_and(|checked| checked.len() > MAX_PLACEMENT_CANDIDATES)
        {
            return Err(Error::WorkLimit.into());
        }
        self.scan_table_for = None;
        if self.counted_for(arena, input.view, input.node)
            && self.scan_table.build(arena, input.view, input.node)
        {
            self.scan_table_for = Some((input.view, input.node));
            let mark = checked.as_ref().map_or(0, |set| set.len());
            let mut counted = OptimizationWorkGuard::uncancellable(work.location(), u64::MAX);
            let original_polls = self.polls;
            let result =
                self.walk_nearest(arena, input, checked.as_deref_mut(), &mut counted, true);
            self.polls = original_polls;
            if let Ok(distance) = result {
                match work.add(counted.used()) {
                    Ok(()) => return distance.ok_or_else(|| Error::UnsupportedGraph.into()),
                    Err(error)
                        if matches!(
                            error.kind,
                            OptimizationErrorKind::Limit(_)
                                | OptimizationErrorKind::ArithmeticOverflow
                        ) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if let Some(checked) = &mut checked {
                checked.truncate(mark);
            }
        }
        self.walk_nearest(arena, input, checked, work, false)?
            .ok_or_else(|| Error::UnsupportedGraph.into())
    }

    pub(super) fn walk_nearest(
        &mut self,
        arena: &GraphArena,
        input: NearestPlacement,
        mut checked: Option<&mut CheckedOffsets>,
        work: &mut OptimizationWorkGuard<'_>,
        counted: bool,
    ) -> Result<Option<i32>, GuardedOptimizerError> {
        let cell = arena.view(input.view).cell_size;
        let mut search = Search {
            arena,
            input,
            cell,
            counted,
            index: self,
        };
        for distance in 0..=100 {
            work.step()?;
            let extent = f64::from(distance) * cell;
            let mut x = extent;
            let mut y = 0.0;
            while x >= -extent {
                work.step()?;
                let above = Point { x, y: -y };
                if y != 0.0
                    && search.within_origin(search.round_offset(above))
                    && search.find_unoccupied(above, checked.as_deref_mut(), work)?
                {
                    return Ok(Some(distance));
                }
                let below = Point { x, y };
                if search.within_origin(search.round_offset(below))
                    && search.find_unoccupied(below, checked.as_deref_mut(), work)?
                {
                    return Ok(Some(distance));
                }
                if x > 0.0 {
                    y += cell;
                } else {
                    y -= cell;
                }
                x -= cell;
            }
        }
        Ok(None)
    }
}

struct Search<'a> {
    arena: &'a GraphArena,
    input: NearestPlacement,
    cell: f64,
    counted: bool,
    index: &'a mut OptimizerSpatialIndex,
}

impl Search<'_> {
    fn within_origin(&self, point: Point) -> bool {
        self.input
            .fixed_origin
            .is_none_or(|origin| point.x >= origin.x && point.y >= origin.y)
    }

    fn round_offset(&self, offset: Point) -> Point {
        let round = |coordinate: f64| (coordinate / self.cell).round() * self.cell;
        Point {
            x: round(self.input.median.x + offset.x),
            y: round(self.input.median.y + offset.y),
        }
    }

    fn find_unoccupied(
        &mut self,
        offset: Point,
        mut checked: Option<&mut CheckedOffsets>,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        work.step()?;
        if register_offset(offset, checked.as_deref_mut())? && !self.is_occupied(offset, work)? {
            return Ok(true);
        }
        if !self.input.minimize_self {
            return Ok(false);
        }
        let body = &self.arena.ordered_graph.nodes[self.input.node];
        let mut x = offset.x - body.width;
        while x <= offset.x {
            let mut y = offset.y - body.height;
            while y <= offset.y {
                work.step()?;
                let point = Point { x, y };
                if point != offset
                    && register_offset(point, checked.as_deref_mut())?
                    && !self.is_occupied(point, work)?
                {
                    return Ok(true);
                }
                y += self.cell;
            }
            x += self.cell;
        }
        Ok(false)
    }

    fn is_occupied(
        &mut self,
        offset: Point,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<bool, GuardedOptimizerError> {
        let point = self.round_offset(offset);
        if self
            .input
            .fixed_origin
            .is_some_and(|origin| point.x < origin.x || point.y < origin.y)
        {
            return Ok(true);
        }
        if self.counted {
            if !finite(point) {
                return Err(Error::InvalidGraph.into());
            }
            work.step()?;
            if self.index.lookup(point).is_some() {
                return Ok(true);
            }
            let scan = self.index.scan_table.scan(self.arena, point);
            if !scan.complete {
                return Err(Error::InvalidGraph.into());
            }
            work.add(scan.units + scan.others)?;
            return Ok(scan.overlaps);
        }
        if self
            .index
            .is_occupied(self.arena, self.input.view, point, work)?
            .is_some()
        {
            return Ok(true);
        }
        self.index
            .does_overlap(self.arena, self.input.node, point, &[self.input.node], work)
    }
}

fn register_offset(point: Point, checked: Option<&mut CheckedOffsets>) -> Result<bool, Error> {
    match checked {
        None => Ok(true),
        Some(set) => set.register(point),
    }
}
