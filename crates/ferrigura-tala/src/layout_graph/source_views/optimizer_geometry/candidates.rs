// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{sized_optimizer,optimizer_placements}.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::layout_graph::source_views::preflight::REFERENCE_LIMIT;
use crate::sizeless::MAX_PLACEMENT_CANDIDATES;

const MAX_WINDOW_BITS: i64 = 1 << 20;

#[derive(Clone, Copy)]
pub(crate) struct SizedCandidateRequest {
    pub(crate) view: ViewId,
    pub(crate) node: usize,
    pub(crate) median: Point,
    pub(crate) fixed_origin: Option<Point>,
    pub(crate) nearest: i32,
    pub(crate) minimize_self: bool,
}

#[derive(Default)]
pub(crate) struct SizedCandidatesScratch {
    window: CellWindow,
    seen: FastHashSet<[u32; 2]>,
    retained: usize,
    points: Vec<Point>,
    columns: AxisPlaces,
    rows: AxisPlaces,
}

/// One candidate coordinate on one axis.
#[derive(Clone, Copy)]
struct AxisPlace {
    rounded: f64,
    key: u32,
    /// The key in the window of cells, past its size where the window does not reach.
    within: u32,
    /// Whether the coordinate is the offset itself.
    at_offset: bool,
    below_floor: bool,
}

/// The coordinates each offset on one axis gives, one list after the other.
#[derive(Default)]
struct AxisPlaces {
    places: Vec<AxisPlace>,
    ends: Vec<usize>,
}

impl AxisPlaces {
    /// Puts the offset itself first in each list, then the places of the body's extent before it.
    fn fill(
        &mut self,
        input: SizedCandidateRequest,
        [median, extent]: [f64; 2],
        floor: Option<f64>,
        origin: u32,
        [cell, step]: [f64; 2],
    ) {
        self.places.clear();
        self.ends.clear();
        let distance = input.nearest + 1;
        for index in -distance..=distance {
            let offset = f64::from(index) * step;
            let place = |at: f64| {
                let rounded = rounded_coordinate(median + at, cell);
                let key = (rounded / cell) as i64 as u32;
                AxisPlace {
                    rounded,
                    key,
                    within: key.wrapping_sub(origin),
                    at_offset: at == offset,
                    below_floor: floor.is_some_and(|floor| rounded < floor),
                }
            };
            self.places.push(place(offset));
            if input.minimize_self {
                let mut at = offset - extent;
                while at <= offset {
                    self.places.push(place(at));
                    at += step;
                }
            }
            self.ends.push(self.places.len());
        }
    }

    fn of(&self, offset: i32) -> &[AxisPlace] {
        let offset = offset as usize;
        let start = offset.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.places[start..self.ends[offset]]
    }
}

impl SizedCandidatesScratch {
    pub(crate) fn generate(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<&mut [Point], GuardedOptimizerError> {
        let state = arena
            .node_state
            .get(input.node)
            .ok_or(Error::InvalidGraph)?;
        if state.top_left.is_none() || !(0..=100).contains(&input.nearest) {
            return Err(Error::InvalidGraph.into());
        }
        let cell = arena.view(input.view).cell_size;
        if cell <= 0.0 || !cell.is_finite() {
            return Err(Error::InvalidGraph.into());
        }
        self.clear_retained(work)?;
        self.reset(arena, input, cell);
        let mut counted = OptimizationWorkGuard::uncancellable(work.location(), u64::MAX);
        let result = self
            .count_points(arena, input, cell, &mut counted)
            .and_then(|()| self.tail(arena, input, cell, &mut counted));
        if result.is_ok()
            && let Some(units) = counted.used().checked_add(self.points.len() as u64)
        {
            match work.add(units) {
                Ok(()) => return Ok(&mut self.points),
                Err(error) if budget_error(error) => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.reset(arena, input, cell);
        self.generate_points(arena, input, cell, work)?;
        work.add(self.points.len() as u64)?;
        Ok(&mut self.points)
    }

    pub(super) fn retained_count(&self) -> usize {
        self.retained
    }

    #[cfg(test)]
    pub(super) fn generate_stepped(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<&[Point], GuardedOptimizerError> {
        let cell = arena.view(input.view).cell_size;
        for _ in 0..self.retained {
            work.step()?;
            self.retained -= 1;
        }
        self.reset(arena, input, cell);
        self.generate_points(arena, input, cell, work)?;
        work.add(self.points.len() as u64)?;
        Ok(&self.points)
    }

    fn clear_retained(
        &mut self,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        if self.retained != 0
            && let Err(error) = work.add(self.retained as u64)
        {
            if !budget_error(error) {
                return Err(error.into());
            }
            for _ in 0..self.retained {
                work.step()?;
                self.retained -= 1;
            }
        }
        Ok(())
    }

    fn reset(&mut self, arena: &GraphArena, input: SizedCandidateRequest, cell: f64) {
        let body = &arena.ordered_graph.nodes[input.node];
        let span_x = (body.width / cell).ceil();
        let span_y = (body.height / cell).ceil();
        let center_x = (input.median.x / cell).round();
        let center_y = (input.median.y / cell).round();
        if !(span_x + span_y + center_x + center_y).is_finite()
            || center_x.abs() > (1_u64 << 40) as f64
            || center_y.abs() > (1_u64 << 40) as f64
            || span_x > (1_u32 << 20) as f64
            || span_y > (1_u32 << 20) as f64
        {
            self.window.reset([0; 2], [0; 2]);
        } else {
            let reach = i64::from(input.nearest) + 3;
            self.window.reset(
                [
                    center_x as i64 - reach - span_x as i64 - 1,
                    center_y as i64 - reach - span_y as i64 - 1,
                ],
                [2 * reach + span_x as i64 + 3, 2 * reach + span_y as i64 + 3],
            );
        }
        self.seen.clear();
        self.retained = 0;
        self.points.clear();
    }

    fn generate_points(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        cell: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let distance = input.nearest + 1;
        for x in (-distance..=distance).rev() {
            work.step()?;
            for y in 0..=distance - x.abs() {
                work.step()?;
                if y != 0 {
                    self.around(
                        arena,
                        input,
                        Point {
                            x: f64::from(x),
                            y: f64::from(-y),
                        },
                        cell,
                        work,
                    )?;
                }
                self.around(
                    arena,
                    input,
                    Point {
                        x: f64::from(x),
                        y: f64::from(y),
                    },
                    cell,
                    work,
                )?;
            }
        }
        self.tail(arena, input, cell, work)
    }

    fn around(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        offset: Point,
        cell: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let body = &arena.ordered_graph.nodes[input.node];
        let owner = arena.node_state[input.node]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let step = arena.view(owner).cell_size;
        let offset = Point {
            x: offset.x * step,
            y: offset.y * step,
        };
        self.add(input, offset, cell, work)?;
        if !input.minimize_self {
            return Ok(());
        }
        let mut x = offset.x - body.width;
        while x <= offset.x {
            let mut y = offset.y - body.height;
            while y <= offset.y {
                if x != offset.x || y != offset.y {
                    self.add(input, Point { x, y }, cell, work)?;
                }
                y += step;
            }
            x += step;
        }
        Ok(())
    }

    /// The stepped walk of [`Self::generate_points`] with its charges added up. The offsets of
    /// one column share their X places and those of one row their Y places, so each is rounded
    /// once, and the points keep the order of the walk.
    fn count_points(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        cell: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let body = &arena.ordered_graph.nodes[input.node];
        let owner = arena.node_state[input.node]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let step = arena.view(owner).cell_size;
        let distance = input.nearest + 1;
        let floor = input.fixed_origin;
        let [origin_x, origin_y] = self.window.origin;
        let mut columns = std::mem::take(&mut self.columns);
        columns.fill(
            input,
            [input.median.x, body.width],
            floor.map(|floor| floor.x),
            origin_x,
            [cell, step],
        );
        let mut rows = std::mem::take(&mut self.rows);
        rows.fill(
            input,
            [input.median.y, body.height],
            floor.map(|floor| floor.y),
            origin_y,
            [cell, step],
        );
        let units = self.walk_places(&columns, &rows, distance);
        self.columns = columns;
        self.rows = rows;
        work.add(units?)?;
        Ok(())
    }

    fn walk_places(
        &mut self,
        columns: &AxisPlaces,
        rows: &AxisPlaces,
        distance: i32,
    ) -> Result<u64, GuardedOptimizerError> {
        let mut units = 0;
        for x in (-distance..=distance).rev() {
            units += 1;
            let columns = columns.of(x + distance);
            for y in 0..=distance - x.abs() {
                units += 1;
                for y in [-y, y].into_iter().skip(usize::from(y == 0)) {
                    let rows = rows.of(y + distance);
                    units += 1;
                    self.place(columns[0], rows[0])?;
                    for &column in &columns[1..] {
                        for &row in &rows[1..] {
                            if column.at_offset && row.at_offset {
                                continue;
                            }
                            units += 1;
                            self.place(column, row)?;
                        }
                    }
                }
            }
        }
        Ok(units)
    }

    fn place(&mut self, column: AxisPlace, row: AxisPlace) -> Result<(), GuardedOptimizerError> {
        if column.below_floor || row.below_floor {
            return Ok(());
        }
        let within = self.window.bit(column.within, row.within);
        if within.is_some_and(|(word, mask)| self.window.words[word] & mask != 0) {
            return Ok(());
        }
        self.remember(
            Point {
                x: column.rounded,
                y: row.rounded,
            },
            [column.key, row.key],
        )
    }

    fn tail(
        &mut self,
        arena: &GraphArena,
        input: SizedCandidateRequest,
        cell: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        let state = &arena.node_state[input.node];
        let long = &state.long_distance_neighbors;
        if long.len() > REFERENCE_LIMIT {
            return Err(Error::WorkLimit.into());
        }
        if !long.is_empty() {
            let mut neighbors = Vec::with_capacity(long.len());
            for &node in long.keys() {
                work.step()?;
                neighbors.push(node);
            }
            work.add_sort(neighbors.len() as i64)?;
            neighbors.sort_unstable_by_key(|&node| arena.ordered_graph.nodes[node].id);
            let body = &arena.ordered_graph.nodes[input.node];
            let extent_cell = (cell as i64) as f64;
            for node in neighbors {
                work.step()?;
                let requirements = long[&node];
                let other = &arena.ordered_graph.nodes[node];
                let at = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
                let x = at.x - input.median.x;
                let y = at.y - input.median.y;
                let width = requirements.max_width as f64;
                let height = requirements.max_height as f64;
                if width > extent_cell {
                    self.add(
                        input,
                        Point {
                            x: ((x - body.width - width) / extent_cell).floor() * extent_cell,
                            y,
                        },
                        cell,
                        work,
                    )?;
                    self.add(
                        input,
                        Point {
                            x: ((x + other.width + width) / extent_cell).ceil() * extent_cell,
                            y,
                        },
                        cell,
                        work,
                    )?;
                }
                if height > extent_cell {
                    self.add(
                        input,
                        Point {
                            x,
                            y: ((y - body.height - height) / extent_cell).floor() * extent_cell,
                        },
                        cell,
                        work,
                    )?;
                    self.add(
                        input,
                        Point {
                            x,
                            y: ((y + other.height + height) / extent_cell).ceil() * extent_cell,
                        },
                        cell,
                        work,
                    )?;
                }
            }
        }
        if state.herd.is_some() {
            if self.points.len() >= MAX_PLACEMENT_CANDIDATES {
                return Err(Error::WorkLimit.into());
            }
            self.points.push(state.top_left.ok_or(Error::InvalidGraph)?);
        }
        Ok(())
    }

    fn add(
        &mut self,
        input: SizedCandidateRequest,
        offset: Point,
        cell: f64,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), GuardedOptimizerError> {
        work.step()?;
        let point = Point {
            x: rounded_coordinate(input.median.x + offset.x, cell),
            y: rounded_coordinate(input.median.y + offset.y, cell),
        };
        if input
            .fixed_origin
            .is_some_and(|floor| point.x < floor.x || point.y < floor.y)
        {
            return Ok(());
        }
        let key = [
            (point.x / cell) as i64 as u32,
            (point.y / cell) as i64 as u32,
        ];
        self.remember(point, key)
    }

    fn remember(&mut self, point: Point, key: [u32; 2]) -> Result<(), GuardedOptimizerError> {
        let within = self.window.location(key);
        let visited = within.map_or_else(
            || self.seen.contains(&key),
            |(word, mask)| self.window.words[word] & mask != 0,
        );
        if !visited {
            if self.points.len() >= MAX_PLACEMENT_CANDIDATES {
                return Err(Error::WorkLimit.into());
            }
            if let Some((word, mask)) = within {
                self.window.words[word] |= mask;
            } else {
                self.seen.insert(key);
            }
            self.retained += 1;
            self.points.push(point);
        }
        Ok(())
    }
}

#[derive(Default)]
struct CellWindow {
    origin: [u32; 2],
    size: [u32; 2],
    words: Vec<u64>,
}

impl CellWindow {
    fn reset(&mut self, origin: [i64; 2], [width, height]: [i64; 2]) {
        self.words.clear();
        if width <= 0 || height <= 0 || width.saturating_mul(height) > MAX_WINDOW_BITS {
            self.size = [0; 2];
            return;
        }
        self.origin = origin.map(|value| value as u32);
        self.size = [width as u32, height as u32];
        self.words
            .resize(((width * height) as usize).div_ceil(64), 0);
    }

    fn location(&self, [x, y]: [u32; 2]) -> Option<(usize, u64)> {
        self.bit(
            x.wrapping_sub(self.origin[0]),
            y.wrapping_sub(self.origin[1]),
        )
    }

    /// Where the window keeps a cell, by its distance from the origin.
    fn bit(&self, dx: u32, dy: u32) -> Option<(usize, u64)> {
        if dx >= self.size[0] || dy >= self.size[1] {
            return None;
        }
        let bit = (dy * self.size[0] + dx) as usize;
        Some((bit / 64, 1 << (bit % 64)))
    }
}

fn rounded_coordinate(coordinate: f64, cell: f64) -> f64 {
    (coordinate / cell).round() * cell
}

fn budget_error(error: OptimizationError) -> bool {
    matches!(
        error.kind,
        OptimizationErrorKind::Limit(_) | OptimizationErrorKind::ArithmeticOverflow
    )
}
