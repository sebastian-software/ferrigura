// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,edge_length_scorer}.go.

use std::cell::Cell;

use super::frames::Body;
use super::{Bounds, DIRECTION_DELTA_FACTOR, EdgeCost, IncidentEdge, ScoreWork, opposite};
use crate::placement_cost::poll::{SCORING_POLL_INTERVAL, poll_slice};
use crate::{Error, NodeGeometry, Point};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(in crate::sizeless) struct ScoringChecks<'a>(
    pub(in crate::sizeless) Option<&'a dyn Fn() -> Result<(), Error>>,
);

impl<'a> ScoringChecks<'a> {
    fn observed(self) -> bool {
        self.0.is_some()
    }

    pub(super) fn check(self) -> Result<(), Error> {
        self.0.map_or(Ok(()), |check| check())
    }

    pub(super) fn at(self, index: usize) -> Result<(), Error> {
        if index.is_multiple_of(SCORING_POLL_INTERVAL) {
            self.check()?;
        }
        Ok(())
    }

    fn slice(self, length: usize) -> Result<(), Error> {
        poll_slice(length, || self.check())
    }

    pub(super) fn obstacles<T: 'a>(
        self,
        group: usize,
        rows: impl Iterator<Item = T> + 'a,
        bounds: impl Fn(T) -> Option<Bounds> + 'a,
    ) -> impl Iterator<Item = Result<Bounds, Error>> + 'a {
        std::iter::once_with(move || self.at(group).err().map(Err))
            .flatten()
            .chain(
                rows.enumerate()
                    .filter_map(move |(index, row)| match self.at(index) {
                        Ok(()) => bounds(row).map(Ok),
                        Err(error) => Some(Err(error)),
                    }),
            )
    }
}

#[derive(Clone, Copy)]
pub(in crate::sizeless) struct NodeScoreOptions {
    pub(in crate::sizeless) include_sizes: bool,
    pub(in crate::sizeless) enforce_gap: bool,
    pub(in crate::sizeless) penalize_direction: bool,
}

impl NodeScoreOptions {
    pub(in crate::sizeless) fn sized(penalize_direction: bool) -> Self {
        Self {
            include_sizes: true,
            enforce_gap: false,
            penalize_direction,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct DirectionSetup {
    pub(super) direction: Option<i32>,
    pub(super) desired: i32,
    pub(super) factor: f64,
}

pub(super) struct ScoringState<'a, 'cache> {
    pub(super) options: NodeScoreOptions,
    pub(super) setup: DirectionSetup,
    pub(super) checks: ScoringChecks<'a>,
    pub(super) sweep: Option<&'cache mut ObstacleSweep>,
    pub(super) bound: Option<ScoreBound>,
}

#[derive(Clone, Copy)]
pub(in crate::sizeless) struct ScoreBound {
    offset: f64,
    maximum: f64,
}

impl ScoreBound {
    pub(in crate::sizeless) fn new(offset: f64, maximum: f64) -> Self {
        Self { offset, maximum }
    }

    pub(in crate::sizeless) fn discards(self, score: f64) -> bool {
        self.maximum != f64::INFINITY
            && crate::geometry::placement_precision_compare(score - self.offset, self.maximum)
                .is_gt()
    }
}

#[derive(Clone, Copy)]
pub(super) enum SweepObstacle {
    Fixed(Bounds),
    Moving(Body),
}

impl SweepObstacle {
    pub(super) fn bounds(self, positions: &[NodeGeometry]) -> Bounds {
        match self {
            Self::Fixed(bounds) => bounds,
            Self::Moving(body) => body.bounds(positions),
        }
    }
}

#[derive(Default)]
pub(super) struct ObstacleSweep {
    edges: Vec<Option<Vec<SweepObstacle>>>,
}

impl ObstacleSweep {
    pub(super) fn obstacles(
        &mut self,
        slot: usize,
        degree: usize,
        collect: impl FnOnce() -> Vec<SweepObstacle>,
    ) -> &[SweepObstacle] {
        if self.edges.len() < degree {
            self.edges.resize_with(degree, || None);
        }
        self.edges[slot].get_or_insert_with(collect)
    }
}

pub(super) fn compass_penalty(desired: i32, compass: i32, directed: bool) -> f64 {
    let delta = f64::from(((compass - desired + 12).rem_euclid(8) - 4).abs());
    if directed {
        return delta;
    }
    let axis = (compass + 4).rem_euclid(4) - (desired + 4).rem_euclid(4);
    0.1 * delta + 0.9 * f64::from(if axis == 3 { 1 } else { axis.abs() })
}

#[derive(Clone, Copy)]
struct Source<'a> {
    graph: &'a EdgeCost,
    node: usize,
    options: NodeScoreOptions,
}

/// Lazily prepares the topology of one node. Each evaluation receives the
/// placement's current geometry, including all changing obstacle and neighbor boxes.
pub(in crate::sizeless) struct NodeEdgeLengthScorer<'a> {
    source: Option<Source<'a>>,
    prepared: Option<DirectionSetup>,
    prep_checks: Option<usize>,
    sweep: Option<ObstacleSweep>,
}

impl<'a> NodeEdgeLengthScorer<'a> {
    pub(super) fn new(graph: &'a EdgeCost, node: usize, options: NodeScoreOptions) -> Self {
        Self {
            source: Some(Source {
                graph,
                node,
                options,
            }),
            prepared: None,
            prep_checks: None,
            sweep: None,
        }
    }

    pub(super) fn sweep(graph: &'a EdgeCost, node: usize, options: NodeScoreOptions) -> Self {
        let mut scorer = Self::new(graph, node, options);
        scorer.sweep = Some(ObstacleSweep::default());
        scorer
    }

    pub(in crate::sizeless) fn score(
        &mut self,
        positions: &[NodeGeometry],
        work: &mut impl ScoreWork,
        check: Option<&dyn Fn() -> Result<(), Error>>,
    ) -> Result<f64, Error> {
        self.evaluate(positions, work, ScoringChecks(check), None)
    }

    pub(in crate::sizeless) fn score_unless_above(
        &mut self,
        positions: &[NodeGeometry],
        work: &mut impl ScoreWork,
        check: Option<&dyn Fn() -> Result<(), Error>>,
        bound: ScoreBound,
    ) -> Result<f64, Error> {
        let checks = ScoringChecks(check);
        let bound = Some(bound).filter(|bound| {
            !checks.observed()
                && bound.maximum != f64::INFINITY
                && self.source.is_some_and(Source::non_negative_rest)
        });
        self.evaluate(positions, work, checks, bound)
    }

    fn evaluate(
        &mut self,
        positions: &[NodeGeometry],
        work: &mut impl ScoreWork,
        checks: ScoringChecks<'_>,
        bound: Option<ScoreBound>,
    ) -> Result<f64, Error> {
        checks.check()?;
        let source = self.source.ok_or(Error::InvalidGraph)?;
        if checks.observed() {
            if let Some(count) = self.prep_checks {
                for _ in 0..count {
                    checks.check()?;
                }
            } else {
                let count = Cell::new(0);
                let track = || {
                    checks.check()?;
                    count.set(count.get() + 1);
                    Ok(())
                };
                source.check_preparation(ScoringChecks(Some(&track)))?;
                self.prep_checks = Some(count.get());
            }
        }
        let setup = if let Some(setup) = self.prepared {
            setup
        } else {
            let setup = source.graph.prepare_direction(source.node, source.options);
            self.prepared = Some(setup);
            setup
        };
        if source.options.include_sizes {
            // Explicit counting checks observe the original topology and raw
            // sibling steps. The optimized sweep is used only when they aren't observed.
            let sweep = self.sweep.as_mut().filter(|_| !checks.observed());
            source.graph.evaluate_sized(
                source.node,
                positions,
                work,
                ScoringState {
                    options: source.options,
                    setup,
                    checks,
                    sweep,
                    bound,
                },
            )
        } else {
            source.evaluate_unsized(positions, work, setup, checks)
        }
    }

    fn close(&mut self) {
        self.prepared = None;
        self.source = None;
        self.prep_checks = None;
        self.sweep = None;
    }
}

impl Drop for NodeEdgeLengthScorer<'_> {
    fn drop(&mut self) {
        self.close();
    }
}

impl Source<'_> {
    fn non_negative_rest(self) -> bool {
        // The native Mermaid placement graph has no table-column connections.
        // It only needs the turn coefficient, which a full evaluation publishes.
        self.options.include_sizes
            && self.graph.cell_size >= 0.0
            && self.graph.cached_turn_cost() > 0.0
            && !self.graph.has_common_uncles(self.node)
    }

    fn check_preparation(self, checks: ScoringChecks<'_>) -> Result<(), Error> {
        let degree = self.graph.adjacency[self.node].len();
        // Resolutions already live in the graph-owned incidence index. Replay
        // the scratch ranges and ordered resolution scan if their polls are observable.
        checks.slice(self.graph.frame_abductions)?;
        checks.slice(degree)?;
        checks.slice(degree)?;
        for slot in 0..degree {
            checks.at(slot)?;
            if self.options.include_sizes
                && let Some(frames) = &self.graph.frames
            {
                checks.slice(frames.connection(self.node, slot).abductions_scanned())?;
            }
        }
        if self.options.include_sizes
            && self.options.penalize_direction
            && self.graph.authored_direction(self.node).is_none()
        {
            checks.slice(degree)?;
        }
        checks.slice(degree)
    }

    fn evaluate_unsized(
        self,
        positions: &[NodeGeometry],
        work: &mut impl ScoreWork,
        setup: DirectionSetup,
        checks: ScoringChecks<'_>,
    ) -> Result<f64, Error> {
        let incident = &self.graph.adjacency[self.node];
        let nears = self.graph.nears(self.node);
        work.charge(incident.len() + nears.len())?;
        let origin = |node| {
            let body: &NodeGeometry = &positions[node];
            Point {
                x: body.x,
                y: body.y,
            }
        };
        let own = origin(self.node);
        let mut total = 0.0;
        for (slot, &edge) in incident.iter().enumerate() {
            checks.at(slot)?;
            let peer = origin(edge.neighbor);
            let point = Bounds::point(own);
            let adjacent = Bounds::point(peer);
            let center_cost = (own.x - peer.x).abs().min((own.y - peer.y).abs()) / 20.0;
            let mut cost = point.distance_to(adjacent) + center_cost;
            if self.options.penalize_direction && (edge.directed || setup.direction.is_some()) {
                let angle = direction_for_edge(point.direction_relative_to(adjacent), edge);
                cost += setup.factor
                    * compass_penalty(setup.desired, angle, edge.directed)
                    * DIRECTION_DELTA_FACTOR;
            }
            total += cost;
        }
        let mut distance = f64::INFINITY;
        for (slot, &node) in nears.iter().enumerate() {
            checks.at(slot)?;
            distance = distance.min(Bounds::point(own).distance_to(Bounds::point(origin(node))));
        }
        if !nears.is_empty() {
            total += distance;
        }
        if self.graph.has_common_uncles(self.node) {
            total += self.graph.uncle_cost(self.node, positions, 1.0, work)?;
        }
        checks.check()?;
        Ok(total)
    }
}

fn direction_for_edge(relative: Option<i32>, edge: IncidentEdge) -> i32 {
    relative.map_or(0, |angle| {
        if edge.outgoing {
            opposite(angle)
        } else {
            angle
        }
    })
}
