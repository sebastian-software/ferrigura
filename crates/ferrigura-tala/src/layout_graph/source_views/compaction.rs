// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/compaction.go.

use std::cmp::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use serde::Deserialize;

use super::{
    GraphArena, ViewId, optimizer_geometry::GuardedOptimizerError, overlap::CONNECTED_NODE_GAP,
};
use crate::{
    Error, Point,
    geometry::{Box, source_mul_add},
    layout_graph::geometry::{go_max, go_min},
    limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard},
};

mod candidates;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
mod regular;
mod score;
mod shifts;

#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{TransitionCompactionScenario, transition_compaction_checkpoint};
pub(crate) use regular::{CompactionPolicy, CompactionSchedule, RegularCompaction};
pub(crate) use shifts::{CompactionCost, CompactionScoreRequest, ScoreCompaction};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CompactionAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy)]
struct AxisGeometry {
    axis: CompactionAxis,
    include_sizes: bool,
}

#[derive(Clone, Copy)]
struct AxisPass {
    geometry: AxisGeometry,
    factor: f64,
    transition: bool,
}

impl GraphArena {
    /// Applies the early-return transition of Go Compaction to a live view.
    /// Its visibility graph is captured before any node moves, while each
    /// predecessor's position is read again as earlier nodes are inflated.
    pub(crate) fn compact_source_transition(
        &mut self,
        view: ViewId,
        axis: CompactionAxis,
        include_sizes: bool,
        factor: f64,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let pass = AxisPass {
            geometry: AxisGeometry {
                axis,
                include_sizes,
            },
            factor,
            transition: true,
        };
        self.compaction_with(view, pass, cancellation, |_, _| Ok(()))
    }

    fn compaction_with(
        &mut self,
        view: ViewId,
        pass: AxisPass,
        cancellation: Cancellation<'_>,
        after_inflation: impl FnOnce(&mut Self, &[Vec<usize>]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !pass.factor.is_finite() || pass.factor <= 0.0 {
            return Err(Error::InvalidGraph);
        }
        self.validate_source_view(view, cancellation, "Compaction")
            .map_err(super::preflight::PreflightError::into_layout_error)?;
        let costs = self.view(view).routing_costs();
        let mut work = guard(cancellation, "Compaction")?;
        let before = self.snapshot_source_positions(&self.view(view).nodes, &mut work)?;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let visibility = self.compaction_visibility(view, pass.geometry, cancellation)?;
            self.inflate_compaction_axis(
                view,
                pass.geometry,
                pass.factor,
                &visibility,
                pass.transition,
            )?;
            if cancellation.reason().is_some() {
                return Err(Error::Cancelled);
            }
            after_inflation(self, &visibility)
        }));
        let outcome = match outcome {
            Ok(Ok(())) => return Ok(()),
            other => other,
        };
        self.restore_compaction_positions(&before);
        *self.view_mut(view).routing_costs_mut() = costs;
        match outcome {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn compaction_visibility(
        &self,
        view: ViewId,
        geometry: AxisGeometry,
        cancellation: Cancellation<'_>,
    ) -> Result<Vec<Vec<usize>>, Error> {
        let mut work = guard(cancellation, "CompactionVisibility")?;
        let nodes = &self.view(view).nodes;
        let mut behind = vec![Vec::new(); self.node_state.len()];
        for &from in nodes {
            work.step().map_err(WorkError::into_layout_error)?;
            for &to in nodes {
                work.step().map_err(WorkError::into_layout_error)?;
                let [from_id, to_id] = [from, to].map(|node| self.ordered_graph.nodes[node].id);
                if from_id == to_id {
                    continue;
                }
                let a = self.compaction_box(from)?;
                let b = self.compaction_box(to)?;
                // Go computes DeltaTo before testing either axis or size mode
                // and charges only the outer and blocker scan steps here.
                let gap = self.node_gap_counted(from, to, Point { x: a.x, y: a.y }, &mut 0)?;
                if !geometry.candidate(a, b, gap as f64) {
                    continue;
                }
                let mut blocked = false;
                for &obstacle in nodes {
                    work.step().map_err(WorkError::into_layout_error)?;
                    let id = self.ordered_graph.nodes[obstacle].id;
                    if id != from_id
                        && id != to_id
                        && geometry.blocks(self.compaction_box(obstacle)?, a, b)
                    {
                        blocked = true;
                        break;
                    }
                }
                if !blocked {
                    behind[to].push(from);
                }
            }
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(behind)
    }

    fn inflate_compaction_axis(
        &mut self,
        view: ViewId,
        geometry: AxisGeometry,
        factor: f64,
        behind: &[Vec<usize>],
        transition: bool,
    ) -> Result<(), Error> {
        let ordered = self.ordered_compaction_nodes(view, geometry)?;
        let cell = self.view(view).cell_size;
        let has_fixed = self.compaction_has_fixed(view);

        for node in ordered {
            let position = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
            let along = geometry.axis.coordinate(position);
            let fixed = self.ordered_graph.nodes[node].fixed_top_left.is_some();
            if let Some(anchor) = self.nearest_compaction_predecessor(geometry, &behind[node])? {
                if fixed && !transition {
                    continue;
                }
                let gap = if transition {
                    CONNECTED_NODE_GAP
                } else {
                    self.node_gap_counted(node, anchor, position, &mut 0)?
                };
                let anchor = geometry.along(self.compaction_box(anchor)?);
                let floor = compaction_floor(anchor, geometry.include_sizes, cell, factor, gap)?;
                let target = if geometry.include_sizes {
                    floor * cell
                } else {
                    floor
                };
                if !target.is_finite() {
                    return Err(Error::InvalidGraph);
                }
                if target > along {
                    self.move_node_to(node, geometry.axis.with_coordinate(position, target))?;
                }
            } else if transition && has_fixed && !fixed {
                let rounded = (along / cell).floor() * cell;
                if !rounded.is_finite() {
                    return Err(Error::InvalidGraph);
                }
                self.move_node_to(node, geometry.axis.with_coordinate(position, rounded))?;
            }
        }
        Ok(())
    }

    fn ordered_compaction_nodes(
        &self,
        view: ViewId,
        geometry: AxisGeometry,
    ) -> Result<Vec<usize>, Error> {
        let mut ordered = self
            .view(view)
            .nodes
            .iter()
            .map(|&slot| {
                let position = self.compaction_box(slot)?;
                let id = self.ordered_graph.nodes[slot].id;
                Ok((slot, id, geometry.along(position).start))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        ordered.sort_unstable_by(|a, b| {
            a.2.partial_cmp(&b.2)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        Ok(ordered.into_iter().map(|(slot, _, _)| slot).collect())
    }

    fn compaction_has_fixed(&self, view: ViewId) -> bool {
        self.view(view)
            .nodes
            .iter()
            .any(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_some())
    }

    fn nearest_compaction_predecessor(
        &self,
        geometry: AxisGeometry,
        incoming: &[usize],
    ) -> Result<Option<usize>, Error> {
        let mut nearest_end = f64::NEG_INFINITY;
        let mut nearest = None;
        for &predecessor in incoming {
            let end = geometry.along(self.compaction_box(predecessor)?).end();
            if end > nearest_end {
                nearest_end = end;
                nearest = Some(predecessor);
            }
        }
        Ok(nearest)
    }

    /// Whether a score only yields its value: it neither fixes a routing cost of the view at
    /// the live positions nor runs a poll that can see it.
    fn compaction_scores_are_pure(&self, view: ViewId, cancellation: Cancellation<'_>) -> bool {
        matches!(cancellation, Cancellation::Signal(_)) && self.edge_columns.is_empty() && {
            let graph = self.view(view);
            graph.edges.is_empty() || graph.routing_costs().turn != 0.0
        }
    }

    fn restore_compaction_positions(&mut self, before: &[super::SourcePositionSnapshot]) {
        for snapshot in before {
            snapshot.restore(self);
        }
    }

    fn compaction_box(&self, node: usize) -> Result<Box, Error> {
        self.node_box(node)?.ok_or(Error::InvalidGraph)
    }
}

#[derive(Clone, Copy)]
struct Range {
    start: f64,
    length: f64,
}

impl Range {
    fn end(self) -> f64 {
        self.start + self.length
    }
}

impl AxisGeometry {
    fn along(self, body: Box) -> Range {
        self.range(self.axis, body)
    }

    fn across(self, body: Box) -> Range {
        self.range(self.axis.opposite(), body)
    }

    fn range(self, axis: CompactionAxis, body: Box) -> Range {
        let (start, length) = match axis {
            CompactionAxis::Horizontal => (body.x, body.width),
            CompactionAxis::Vertical => (body.y, body.height),
        };
        Range {
            start,
            length: if self.include_sizes { length } else { 0.0 },
        }
    }

    fn candidate(self, a: Box, b: Box, gap: f64) -> bool {
        if self.along(a).start >= self.along(b).start {
            return false;
        }
        let a = self.across(a);
        let b = self.across(b);
        if self.include_sizes {
            a.start <= b.end() + gap && a.end() + gap >= b.start
        } else {
            a.start == b.start
        }
    }

    fn blocks(self, obstacle: Box, a: Box, b: Box) -> bool {
        let along = self.along(obstacle);
        let across = self.across(obstacle);
        let a_across = self.across(a);
        let b_across = self.across(b);
        along.start >= self.along(a).end()
            && along.end() <= self.along(b).start
            && across.start <= go_max(a_across.start, b_across.start)
            && across.end() >= go_min(a_across.end(), b_across.end())
    }
}

impl CompactionAxis {
    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    const fn coordinate(self, point: Point) -> f64 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    const fn with_coordinate(self, mut point: Point, along: f64) -> Point {
        match self {
            Self::Horizontal => point.x = along,
            Self::Vertical => point.y = along,
        }
        point
    }
}

fn compaction_floor(
    anchor: Range,
    include_sizes: bool,
    cell: f64,
    factor: f64,
    gap: i64,
) -> Result<f64, Error> {
    if !include_sizes {
        return Ok(anchor.start + factor.floor());
    }
    if !cell.is_finite() || cell <= 0.0 {
        return Err(Error::InvalidGraph);
    }
    let mut floor = (source_mul_add(factor, anchor.length, anchor.start) / cell).ceil();
    let end = anchor.end();
    while source_mul_add(floor, cell, -end) <= gap as f64 {
        let next = floor + 1.0;
        if next == floor {
            return Err(Error::WorkLimit);
        }
        floor = next;
    }
    Ok(floor)
}

fn guard<'a>(
    cancellation: Cancellation<'a>,
    location: &'static str,
) -> Result<WorkGuard<'a>, Error> {
    WorkGuard::new(cancellation, location, MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)
}
