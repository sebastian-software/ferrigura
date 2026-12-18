// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{edge_length,geometry}.go.

use super::super::overlap::box_orientation;
use super::{
    GraphArena, SourceEdgeLengthOptions, ViewId,
    prepare::EdgeScratch,
    routes::{EdgeRoute, ObstructionScan, box_center, box_distance, placement_box_distance},
    sizeless::{coalesce_direction, direction_delta, opposite},
    source_mul_add,
};
use crate::Point;
use crate::context::{Cancellation, Cancelled};
use crate::geometry::Box;
use crate::geometry::placement_precision_compare as precision_compare;
use crate::layout_graph::Arrangement;
use crate::layout_graph::HerdSide;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::layout_graph::scratch::ScratchLease;
use crate::placement_cost::poll::ScoringPoll;
use std::cmp::Ordering;

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod sweep_proof;

/// Reuses static incidence during one move-with-descendants candidate sweep.
pub(in crate::layout_graph::source_views) struct PositionedScoreSweep<'a> {
    node: usize,
    options: SourceEdgeLengthOptions<'a>,
    setup: Option<ScratchLease<EdgeScratch>>,
    preparation_checks: usize,
}

impl<'a> PositionedScoreSweep<'a> {
    pub(in crate::layout_graph::source_views) fn new(
        node: usize,
        options: SourceEdgeLengthOptions<'a>,
    ) -> Self {
        Self {
            node,
            options,
            setup: None,
            preparation_checks: 0,
        }
    }

    pub(in crate::layout_graph::source_views) fn score(
        &mut self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        bound: Option<[f64; 2]>,
    ) -> Result<f64, Cancelled> {
        let signaled = matches!(cancellation, Cancellation::Signal(_));
        let bound = bound.filter(|&[_, ceiling]| {
            signaled
                && ceiling != f64::INFINITY
                && arena.source_score_has_nonnegative_remainder(self.node)
        });
        let poll = ScoringPoll::new(cancellation)?;
        if self.setup.is_none() {
            let before = poll.checkpoints();
            self.setup = Some(arena.source_prepare_node_score(self.node, self.options, &poll)?);
            self.preparation_checks = poll.checkpoints().wrapping_sub(before);
        } else if !signaled {
            for _ in 0..self.preparation_checks {
                poll.check()?;
            }
        }
        arena.evaluate_source_positioned_edge_length(
            self.node,
            self.options,
            &poll,
            self.setup.as_mut().expect("prepared source score"),
            bound,
            signaled,
        )
    }
}

impl GraphArena {
    pub(super) fn source_positioned_nodes_edge_length(
        &self,
        nodes: &[usize],
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        debug_assert!(options.include_node_sizes);
        let poll = ScoringPoll::new(cancellation)?;
        let mut total = 0.0;
        for &node in nodes {
            poll.check()?;
            total += self.source_positioned_node_edge_length(node, options, &poll)?;
        }
        poll.check()?;
        Ok(total)
    }

    pub(super) fn source_positioned_node_edge_length(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<f64, Cancelled> {
        let mut setup = self.source_prepare_node_score(node, options, poll)?;
        self.evaluate_source_positioned_edge_length(node, options, poll, &mut setup, None, false)
    }

    fn source_score_has_nonnegative_remainder(&self, node: usize) -> bool {
        let Some(view) = self.node_state[node].graph else {
            return false;
        };
        let graph = self.view(view);
        let costs = graph.routing_costs();
        if !matches!(
            graph.cell_size.partial_cmp(&0.0),
            Some(Ordering::Greater | Ordering::Equal)
        ) || costs.turn.partial_cmp(&0.0) != Some(Ordering::Greater)
            || !matches!(
                costs.crossing.partial_cmp(&0.0),
                Some(Ordering::Greater | Ordering::Equal)
            )
            || self.common_uncle_siblings(view, node).is_some()
        {
            return false;
        }
        costs.crossing != 0.0
            || self.ordered_graph.nodes[node]
                .incident_edges
                .iter()
                .all(|edge| {
                    self.edge_columns
                        .get(edge)
                        .is_none_or(|cols| cols.iter().any(Option::is_none))
                })
    }

    fn evaluate_source_positioned_edge_length(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
        scratch: &mut EdgeScratch,
        bound: Option<[f64; 2]>,
        sweep: bool,
    ) -> Result<f64, Cancelled> {
        let EdgeScratch {
            prepared: setup,
            obstructions,
            ..
        } = scratch;
        let above = |score| {
            bound.is_some_and(|[offset, bound]| {
                precision_compare(score - offset, bound) == Ordering::Greater
            })
        };
        let view = self.node_state[node]
            .graph
            .expect("source node owns a graph");
        let cell_size = self.view(view).cell_size;
        let has_edge_columns = !self.edge_columns.is_empty();
        let has_endpoint_labels = !self.edge_endpoint_labels.is_empty();
        let mut cached_turn_cost: Option<f64> = None;
        let mut turn_cost = || *cached_turn_cost.get_or_insert_with(|| self.source_turn_cost(view));
        let mut total = 0.0;
        for (index, incidence) in setup.edges.iter().enumerate() {
            poll.at(index)?;
            if self.node_state[incidence.adjacent].top_left.is_none() {
                continue;
            }
            let replacements = incidence.replacements;
            let [first, second] =
                replacements.map(|node| self.node_box(node).expect("known endpoint"));
            let Some(relative) = box_orientation(first, second) else {
                continue;
            };
            let endpoints = [first.unwrap(), second.unwrap()];
            let grouped = replacements.map(|node| self.node_state[node].cluster.is_some());
            let columns = if has_edge_columns {
                self.edge_columns
                    .get(&incidence.slot)
                    .copied()
                    .unwrap_or_default()
            } else {
                [None; 2]
            };
            let between_columns = columns.iter().all(Option::is_some);
            let mut route =
                EdgeRoute::new(endpoints, relative, grouped.into_iter().any(|group| group));
            let mut distance = if columns.iter().any(Option::is_some) {
                let edge = &self.ordered_graph.edges[incidence.slot];
                let original = if node == edge.from {
                    replacements
                } else {
                    [replacements[1], replacements[0]]
                };
                table_edge_distance(self, incidence.slot, original, cell_size)
            } else if grouped[0] || grouped[1] {
                let end = usize::from(!grouped[0]);
                let cluster = self.node_state[replacements[end]].cluster.unwrap();
                let vessel = self.cluster_records[cluster.0]
                    .vessel
                    .expect("grouped endpoint has vessel");
                placement_box_distance(live_box(self, vessel), endpoints[1 - end])
            } else if let Some(corner) = route.corner() {
                let corner = Box {
                    x: corner.x,
                    y: corner.y,
                    width: 0.0,
                    height: 0.0,
                };
                box_distance(endpoints[0], corner)
                    + box_distance(endpoints[1], corner)
                    + turn_cost()
            } else {
                placement_box_distance(endpoints[0], endpoints[1])
            };

            if above(total + distance) {
                return Ok(total + distance);
            }
            if misaligned_containers(self, node, incidence.adjacent) {
                distance += turn_cost();
            }
            if !between_columns {
                let turns = route.obstruction_turns(
                    self,
                    view,
                    replacements,
                    endpoints,
                    poll,
                    if sweep {
                        ObstructionScan::Sweep(obstructions, [node, index])
                    } else {
                        ObstructionScan::Direct(obstructions)
                    },
                )?;
                if turns != 0 {
                    distance += turn_cost() * f64::from(turns);
                }
                // `source_turn_cost` lazily populates `view.routing_costs.turn`, so keep it
                // evaluated even when neither endpoint belongs to a cluster.
                let turn = turn_cost();
                if grouped[0] || grouped[1] {
                    self.add_source_cluster_arrangement_penalty(
                        replacements,
                        endpoints,
                        relative,
                        turn,
                        &mut distance,
                    );
                }
            } else {
                self.add_source_incident_column_penalties(
                    view,
                    incidence.slot,
                    replacements,
                    relative,
                    poll,
                    &mut distance,
                )?;
            }
            distance = go_max(
                distance,
                if options.enforce_minimum_gap {
                    cell_size
                } else {
                    0.0
                },
            );

            let edge = &self.ordered_graph.edges[incidence.slot];
            let directed = edge.source_arrow != edge.target_arrow;
            if options.penalize_direction
                && (directed || {
                    let [from, to] = replacements;
                    let outer = if self.ordered_graph.nodes[from].parent
                        != self.ordered_graph.nodes[to].parent
                        && self.raw_scoring_depth(from) > self.raw_scoring_depth(to)
                    {
                        to
                    } else {
                        from
                    };
                    self.source_scoring_container_direction(outer)
                })
            {
                let from = if edge.source_arrow && directed {
                    edge.to
                } else {
                    edge.from
                };
                let mut compass = Some(if from == node {
                    opposite(relative)
                } else {
                    relative
                });
                if grouped[0] || grouped[1] {
                    compass = coalesce_direction(compass, setup.direction);
                }
                let delta = direction_delta(
                    setup.direction.unwrap_or_default(),
                    compass.unwrap_or_default(),
                    directed,
                );
                distance = source_mul_add(setup.factor * delta * cell_size, 0.25, distance);
            }

            let horizontal = relative.abs() == 2;
            let has_large_terminal = has_endpoint_labels
                && self
                    .edge_endpoint_labels
                    .get(&incidence.slot)
                    .is_some_and(|labels| labels.has_large_caption());
            if has_large_terminal {
                if !horizontal {
                    distance = source_mul_add(10.0, turn_cost(), distance);
                }
            } else if edge.label.is_some()
                && (!options.penalize_direction || !matches!(setup.direction, Some(0 | 4)))
                && incidence.labels > 2
                && !horizontal
            {
                let count = u32::try_from(incidence.labels).expect("bounded source edge count");
                distance = source_mul_add(f64::from(count), turn_cost(), distance);
            }
            total += distance;
            if above(total) {
                return Ok(total);
            }
        }

        let state = &self.node_state[node];
        if !state.nears.is_empty() {
            let area = live_box(self, node);
            let mut least = f64::INFINITY;
            for (index, &near) in state.nears.iter().enumerate() {
                poll.at(index)?;
                let distance = self
                    .node_box(near)
                    .expect("known near endpoint")
                    .map_or(0.0, |peer| box_distance(area, peer));
                least = go_min(least, distance);
            }
            total += least;
        }
        if let Some(herd) = state.herd {
            let assignment = &self.herd_records[herd.0];
            let area = live_box(self, node);
            let value = assignment.value;
            let outside = match assignment.orientation.side() {
                Some(HerdSide::Bottom) => value - area.bottom(),
                Some(HerdSide::Top) => area.y - value,
                Some(HerdSide::Left) => area.x - value,
                Some(HerdSide::Right) => value - area.right(),
                None => 0.0,
            };
            if outside >= 0.0 {
                total += outside;
            } else {
                total -= outside - cell_size;
            }
        }
        if let Some(siblings) = self.common_uncle_siblings(view, node) {
            let count = u32::try_from(siblings.len()).expect("bounded source graph");
            total = source_mul_add(
                cell_size * (1.0 - self.source_axis_score(siblings)),
                f64::from(count) - 1.0,
                total,
            );
        }
        poll.check()?;
        total += self.source_flow_continuity(node, setup);
        Ok(total)
    }

    fn add_source_cluster_arrangement_penalty(
        &self,
        endpoints: [usize; 2],
        positions: [Box; 2],
        direction: i8,
        turn: f64,
        distance: &mut f64,
    ) {
        for index in 0..2 {
            let Some(cluster) = self.node_state[endpoints[index]].cluster else {
                continue;
            };
            let cluster = &self.cluster_records[cluster.0];
            let arrangement = cluster.arrangement;
            if matches!(
                (arrangement, direction),
                (Some(Arrangement::Row), -2 | 2) | (Some(Arrangement::Column), 0 | 4)
            ) {
                *distance += turn * 2.0;
            }
            let vessel = live_box(self, cluster.vessel.expect("cluster has vessel"));
            let other = endpoints[1 - index];
            let peer = positions[1 - index];
            let direction = box_orientation(Some(vessel), Some(peer));
            let mut external = [None; 2];
            let mut count = 0;
            if let Some(first_member) = cluster.nodes.first() {
                let owner = self.node_state[*first_member].graph;
                for change in &cluster.abductions {
                    let candidate = match (change.original_from, change.original_to) {
                        (None, Some(_)) => change.current_from,
                        (Some(_), None) => change.current_to,
                        _ => None,
                    };
                    if let Some(candidate) = candidate
                        && !external.contains(&Some(candidate))
                        && self.node_state[candidate].graph == owner
                        && self.node_state[candidate].top_left.is_some()
                    {
                        if count == 2 {
                            count += 1;
                            break;
                        }
                        external[count] = Some(candidate);
                        count += 1;
                    }
                }
            }
            let side = |direction| match (arrangement, direction) {
                (Some(Arrangement::Row), Some(-1..=1))
                | (Some(Arrangement::Column), Some(-3..=-1)) => -1,
                (Some(Arrangement::Row), Some(-3 | 3 | 4))
                | (Some(Arrangement::Column), Some(1..=3)) => 1,
                _ => 0,
            };
            if count == 2 {
                let other_external = if external[0] == Some(other) {
                    external[1]
                } else {
                    external[0]
                };
                let other_direction = box_orientation(
                    Some(vessel),
                    other_external.map(|other| live_box(self, other)),
                );
                if side(direction) != 0 && side(direction) == side(other_direction) {
                    *distance += turn;
                }
            }
            let [vessel, peer] = [vessel, peer].map(box_center);
            *distance += match (arrangement, direction) {
                (Some(Arrangement::Row), Some(0 | 4)) => (vessel.x - peer.x).abs(),
                (Some(Arrangement::Column), Some(-2 | 2)) => (vessel.y - peer.y).abs(),
                _ => turn,
            };
        }
    }

    fn add_source_incident_column_penalties(
        &self,
        view: ViewId,
        edge_slot: usize,
        [node, adjacent]: [usize; 2],
        direction: i8,
        poll: &ScoringPoll<'_>,
        distance: &mut f64,
    ) -> Result<(), Cancelled> {
        let edge = &self.ordered_graph.edges[edge_slot];
        let columns = self.edge_columns[&edge_slot];
        let column = columns[usize::from(edge.from == node)].expect("both endpoints have columns");
        let area = |arena: &Self, node| arena.node_box(node).expect("live source endpoint");
        let side = |direction| match direction {
            Some(-3..=-1) => -1,
            Some(1..=3) => 1,
            _ => 0,
        };
        for i in 0..self.ordered_graph.nodes[adjacent].incident_edges.len() {
            poll.at(i)?;
            let other_edge = self.ordered_graph.nodes[adjacent].incident_edges[i];
            let Some([Some(from_column), Some(to_column)]) =
                self.edge_columns.get(&other_edge).copied()
            else {
                continue;
            };
            let other_edge = &self.ordered_graph.edges[other_edge];
            let (other, other_column) = if other_edge.from == adjacent {
                (other_edge.to, from_column)
            } else {
                (other_edge.from, to_column)
            };
            let other_area = area(self, other);
            let other_side = side(box_orientation(other_area, area(self, adjacent)));
            if other_side != 0 && other_side == side(Some(direction)) {
                let relative = box_orientation(area(self, node), other_area);
                if match relative {
                    Some(-1..=1) => other_column < column,
                    Some(-3 | 3 | 4) => other_column > column,
                    _ => false,
                } {
                    *distance += self.source_crossing_cost(view);
                }
            }
        }
        Ok(())
    }

    fn source_scoring_container_direction(&self, node: usize) -> bool {
        let view = self.node_state[node]
            .graph
            .expect("source direction requires an owner");
        self.direction(view, self.owning_container(node)).is_some()
    }
}

pub(super) fn live_box(arena: &GraphArena, node: usize) -> Box {
    arena
        .node_box(node)
        .expect("known source node")
        .expect("positioned source node")
}

fn misaligned_containers(arena: &GraphArena, node: usize, adjacent: usize) -> bool {
    if !arena.node_state[node].is_container
        || !arena.node_state[adjacent].is_container
        || arena.owning_container(node) != arena.owning_container(adjacent)
    {
        return false;
    }
    let a = live_box(arena, node);
    let b = live_box(arena, adjacent);
    let misaligned = |start: [f64; 2], size: [f64; 2]| {
        let end = [start[0] + size[0], start[1] + size[1]];
        go_min(size[0], size[1]) > go_max(size[0], size[1]) * 0.75
            && start[0] != start[1]
            && end[0] != end[1]
            && end[0] / 2.0 != end[1] / 2.0
    };
    misaligned([a.x, b.x], [a.width, b.width]) || misaligned([a.y, b.y], [a.height, b.height])
}

fn table_edge_distance(
    arena: &GraphArena,
    edge: usize,
    endpoints: [usize; 2],
    cell_size: f64,
) -> f64 {
    let facing = arena.source_facing_column_ports(edge, endpoints.map(Some));
    let areas = endpoints.map(|node| live_box(arena, node));
    source_table_port_distance(facing.orientation, facing.ports, areas, cell_size, || {
        crate::layout_graph::bounds::bounding_box_values(&endpoints, |node| arena.bounds_node(node))
            .expect("positioned column endpoints have a bounding box")
    })
}

pub(crate) fn source_table_port_distance(
    orientation: Option<i8>,
    ports: [Option<Point>; 2],
    areas: [Box; 2],
    cell_size: f64,
    decorated_bounds: impl FnOnce() -> (Point, Point),
) -> f64 {
    let Some(direction) = orientation else {
        let (tl, br) = decorated_bounds();
        return 2.0 * point_distance(tl, br);
    };
    let [first, second] =
        [0, 1].map(|index| ports[index].unwrap_or_else(|| box_center(areas[index])));
    let gap = if (first.x - second.x).abs() < 150.0 {
        2.0 * cell_size
    } else {
        0.0
    };
    let multiplier = if direction.abs() == 2 { 1.0 } else { 2.0 };
    multiplier * (gap + point_distance(first, second))
}

fn point_distance(first: Point, second: Point) -> f64 {
    let point_box = |point: Point| Box {
        x: point.x,
        y: point.y,
        width: 0.0,
        height: 0.0,
    };
    box_distance(point_box(first), point_box(second))
}

#[cfg(test)]
pub(super) mod tests;
