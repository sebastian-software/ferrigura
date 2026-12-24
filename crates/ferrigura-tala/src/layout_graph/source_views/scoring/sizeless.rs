// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,geometry,axis}.go.

use super::super::overlap::{Facing, box_orientation, facing_compass};
use super::{
    GraphArena, SourceEdgeLengthOptions,
    prepare::{NodeSetup, PreparedNodeScore},
    routes::box_distance,
    source_mul_add,
};
use crate::Point;
use crate::context::{Cancellation, Cancelled};
use crate::geometry::Box;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::placement_cost::poll::ScoringPoll;

/// Scores the node it was last turned to at the points of a sizeless optimization.
pub(in crate::layout_graph::source_views) struct SizelessScoreSweep(NodeSetup<'static>);

impl Default for SizelessScoreSweep {
    fn default() -> Self {
        Self(NodeSetup::new(0, SourceEdgeLengthOptions::SIZELESS))
    }
}

impl SizelessScoreSweep {
    pub(in crate::layout_graph::source_views) fn turn_to(&mut self, node: usize) {
        self.0.turn_to(node);
    }

    pub(in crate::layout_graph::source_views) fn node(&self) -> usize {
        self.0.node
    }

    pub(in crate::layout_graph::source_views) fn score(
        &mut self,
        arena: &GraphArena,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        let poll = ScoringPoll::new(cancellation)?;
        let NodeSetup { node, options, .. } = self.0;
        let scratch = self.0.ready(arena, cancellation, &poll)?;
        arena.evaluate_source_sizeless_edge_length(node, options, &poll, &scratch.prepared)
    }
}

impl GraphArena {
    pub(crate) fn source_sizeless_nodes_edge_length(
        &self,
        nodes: &[usize],
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        debug_assert!(!options.include_node_sizes);
        let poll = ScoringPoll::new(cancellation)?;
        let mut total = 0.0;
        for &node in nodes {
            poll.check()?;
            total += self.source_sizeless_node_edge_length(node, options, &poll)?;
        }
        poll.check()?;
        Ok(total)
    }

    pub(super) fn source_sizeless_node_edge_length(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<f64, Cancelled> {
        let scratch = self.source_prepare_node_score(node, options, poll)?;
        self.evaluate_source_sizeless_edge_length(node, options, poll, &scratch.prepared)
    }

    fn evaluate_source_sizeless_edge_length(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
        setup: &PreparedNodeScore,
    ) -> Result<f64, Cancelled> {
        let mut total = 0.0;
        let body = &self.ordered_graph.nodes[node];
        let get_origin = |slot: usize| {
            self.node_state[slot]
                .top_left
                .expect("source scorer endpoint is positioned")
        };
        for (index, incident) in setup.edges.iter().enumerate() {
            poll.at(index)?;
            let Some(target) = self.node_state[incident.adjacent].top_left else {
                continue;
            };
            let origin = get_origin(node);
            let edge = &self.ordered_graph.edges[incident.slot];
            let mut distance = if let Some(cluster) = self.node_state[node].cluster {
                let vessel = self.cluster_records[cluster.0]
                    .vessel
                    .expect("source group has a vessel");
                placement_point_distance(get_origin(vessel), target)
            } else if let Some(cluster) = self.node_state[incident.adjacent].cluster {
                let vessel = self.cluster_records[cluster.0]
                    .vessel
                    .expect("source group has a vessel");
                placement_point_distance(get_origin(vessel), origin)
            } else {
                placement_point_distance(origin, target)
            };
            distance = go_max(distance, 0.0);

            let peer = &self.ordered_graph.nodes[incident.adjacent];
            let outer = if body.parent != peer.parent
                && self.raw_scoring_depth(node) > self.raw_scoring_depth(incident.adjacent)
            {
                incident.adjacent
            } else {
                node
            };
            let directed = edge.source_arrow != edge.target_arrow;
            if options.penalize_direction
                && (directed
                    || self
                        .direction(
                            self.node_state[outer]
                                .graph
                                .expect("source direction requires owner"),
                            self.owning_container(outer),
                        )
                        .is_some())
            {
                let from = if edge.source_arrow && directed {
                    edge.to
                } else {
                    edge.from
                };
                let relative = point_orientation(origin, target);
                let arranged = relative.map(|compass| {
                    if from == node {
                        opposite(compass)
                    } else {
                        compass
                    }
                });
                let arranged = if self.node_state[node].cluster.is_some()
                    || self.node_state[incident.adjacent].cluster.is_some()
                {
                    coalesce_direction(arranged, setup.direction)
                } else {
                    arranged
                };
                let delta = direction_delta(
                    setup.direction.unwrap_or(0),
                    arranged.unwrap_or(0),
                    directed,
                );
                distance = source_mul_add(setup.factor * delta, 0.25, distance);
            }
            total += distance;
        }

        let state = &self.node_state[node];
        if !state.nears.is_empty() {
            let point_box = |point: Point| Box {
                x: point.x,
                y: point.y,
                width: 0.0,
                height: 0.0,
            };
            let origin = point_box(get_origin(node));
            let mut nearest = f64::INFINITY;
            for (index, &near) in state.nears.iter().enumerate() {
                poll.at(index)?;
                let distance = self.node_state[near]
                    .top_left
                    .map_or(0.0, |point| box_distance(origin, point_box(point)));
                nearest = go_min(nearest, distance);
            }
            total += nearest;
        }
        if let Some(siblings) =
            self.common_uncle_siblings(state.graph.expect("source scorer node has owner"), node)
        {
            let count = u32::try_from(siblings.len()).expect("bounded source graph");
            total = source_mul_add(
                1.0 - self.source_axis_score(siblings),
                f64::from(count) - 1.0,
                total,
            );
        }
        poll.check()?;
        Ok(total)
    }

    pub(super) fn raw_scoring_depth(&self, node: usize) -> usize {
        let mut depth = 1;
        let mut next = self.ordered_graph.nodes[node].parent;
        while let Some(slot) = next {
            depth += 1;
            next = self.ordered_graph.nodes[slot].parent;
        }
        depth
    }

    pub(in crate::layout_graph::source_views) fn source_axis_score(&self, nodes: &[usize]) -> f64 {
        let area = |node| self.node_box(node).expect("source axis node exists");
        match nodes {
            [] | [_] => return 1.0,
            [first, second] => {
                return f64::from(!matches!(
                    box_orientation(area(*first), area(*second)),
                    Some(-3 | -1 | 1 | 3)
                ));
            }
            _ => {}
        }
        for vertical in [true, false] {
            let limit = |area: Box| if vertical { area.height } else { area.width };
            let anchor = nodes
                .iter()
                .copied()
                .reduce(|old, node| {
                    if area(node).map_or(f64::NEG_INFINITY, limit)
                        > area(old).map_or(f64::NEG_INFINITY, limit)
                    {
                        node
                    } else {
                        old
                    }
                })
                .expect("source scoring node set has at least three nodes");
            let others = || {
                nodes
                    .iter()
                    .copied()
                    .filter(|&node| node != anchor)
                    .map(area)
            };
            if !others().all(|candidate| {
                let direction = box_orientation(candidate, area(anchor));
                if vertical {
                    matches!(direction, Some(-2 | 2))
                } else {
                    matches!(direction, Some(0 | 4))
                }
            }) {
                continue;
            }
            let anchor = area(anchor).expect("aligned source anchor is positioned");
            let start = if vertical { anchor.y } else { anchor.x };
            let size = limit(anchor);
            let mut score = 0.0;
            for neighbor in others().flatten() {
                let [start_neighbor, end_neighbor] = if vertical {
                    [neighbor.y, neighbor.bottom()]
                } else {
                    [neighbor.x, neighbor.right()]
                };
                let mut contribution = 0.0;
                for fraction in [0.25, 0.5, 0.75] {
                    let coordinate = source_mul_add(fraction, size, start);
                    if start_neighbor <= coordinate && coordinate <= end_neighbor {
                        contribution += 0.33;
                    }
                }
                contribution *= if limit(neighbor) < 0.25 * size {
                    3.0
                } else if limit(neighbor) < 0.75 * size {
                    2.0
                } else {
                    1.0
                };
                score += if contribution == 0.99 {
                    1.0
                } else {
                    contribution
                };
            }
            let count = u32::try_from(nodes.len() - 1).expect("bounded source graph");
            return go_max(0.33, score / f64::from(count));
        }
        0.0
    }
}

fn point_orientation(first: Point, second: Point) -> Option<i8> {
    facing_compass(Facing::at(
        first,
        [0.0, 0.0],
        Box {
            x: second.x,
            y: second.y,
            width: 0.0,
            height: 0.0,
        },
    ))
}

pub(super) fn coalesce_direction(compass: Option<i8>, preferred: Option<i8>) -> Option<i8> {
    match (preferred, compass) {
        (Some(-2), Some(-3 | -1))
        | (Some(2), Some(1 | 3))
        | (Some(0), Some(-1 | 1))
        | (Some(4), Some(-3 | 3)) => preferred,
        _ => compass,
    }
}

pub(super) fn opposite(orientation: i8) -> i8 {
    (orientation + 7).rem_euclid(8) - 3
}

pub(super) fn direction_delta(preferred: i8, compass: i8, directed: bool) -> f64 {
    let mut delta = compass - preferred;
    if delta > 4 {
        delta -= 8;
    } else if delta < -4 {
        delta += 8;
    }
    let delta = f64::from(delta.abs());
    if directed {
        return delta;
    }
    let axis = (compass + 4) % 4 - (preferred + 4) % 4;
    source_mul_add(
        0.9,
        f64::from(if axis == 3 { 1 } else { axis.abs() }),
        0.1 * delta,
    )
}

fn point_distance(first: Point, second: Point) -> f64 {
    let dx = first.x - second.x;
    let dy = first.y - second.y;
    if first.x == second.x {
        dy.abs()
    } else if first.y == second.y {
        dx.abs()
    } else {
        source_mul_add(dy, dy, dx * dx).sqrt()
    }
}

fn placement_point_distance(first: Point, second: Point) -> f64 {
    point_distance(first, second)
        + go_min((first.x - second.x).abs(), (first.y - second.y).abs()) / 20.0
}

#[cfg(test)]
pub(super) mod tests;
