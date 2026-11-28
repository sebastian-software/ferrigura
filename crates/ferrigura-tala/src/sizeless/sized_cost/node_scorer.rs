// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,edge_length_scorer}.go.

use super::{Bounds, DIRECTION_DELTA_FACTOR, EdgeCost, IncidentEdge, Work, opposite};
use crate::{Error, NodeGeometry, Point};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(super) struct NodeScoreOptions {
    pub(super) include_sizes: bool,
    pub(super) enforce_gap: bool,
    pub(super) penalize_direction: bool,
}

impl NodeScoreOptions {
    pub(super) fn sized(penalize_direction: bool) -> Self {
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
pub(super) struct NodeEdgeLengthScorer<'a> {
    source: Option<Source<'a>>,
    prepared: Option<DirectionSetup>,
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
        }
    }

    pub(super) fn score(
        &mut self,
        positions: &[NodeGeometry],
        work: &mut Work,
        check: Option<&dyn Fn() -> Result<(), Error>>,
    ) -> Result<f64, Error> {
        if let Some(check) = check {
            check()?;
        }
        let source = self.source.ok_or(Error::InvalidGraph)?;
        let setup = if let Some(setup) = self.prepared {
            setup
        } else {
            let setup = source.prepare(check)?;
            self.prepared = Some(setup);
            setup
        };
        if source.options.include_sizes {
            source
                .graph
                .evaluate_sized(source.node, positions, work, source.options, setup)
        } else {
            source.evaluate_unsized(positions, work, setup)
        }
    }

    fn close(&mut self) {
        self.prepared = None;
        self.source = None;
    }
}

impl Drop for NodeEdgeLengthScorer<'_> {
    fn drop(&mut self) {
        self.close();
    }
}

impl Source<'_> {
    fn prepare(
        self,
        check: Option<&dyn Fn() -> Result<(), Error>>,
    ) -> Result<DirectionSetup, Error> {
        if let Some(check) = check {
            // Resolutions already live in the graph-owned index. Keep the source's
            // cancellation boundaries for the consumed/replacement scratch ranges.
            let degree = self.graph.adjacency[self.node].len();
            for count in [self.graph.frame_abductions, degree, degree] {
                for _ in (0..count).step_by(64) {
                    check()?;
                }
            }
        }
        Ok(self.graph.prepare_direction(self.node, self.options))
    }

    fn evaluate_unsized(
        self,
        positions: &[NodeGeometry],
        work: &mut Work,
        setup: DirectionSetup,
    ) -> Result<f64, Error> {
        let incident = &self.graph.adjacency[self.node];
        let nears = self.graph.nears(self.node);
        work.add(incident.len() + nears.len())?;
        let origin = |node| {
            let body: &NodeGeometry = &positions[node];
            Point {
                x: body.x,
                y: body.y,
            }
        };
        let own = origin(self.node);
        let mut total = 0.0;
        for &edge in incident {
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
        if let Some(distance) = nears
            .iter()
            .map(|&node| Bounds::point(own).distance_to(Bounds::point(origin(node))))
            .reduce(f64::min)
        {
            total += distance;
        }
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
