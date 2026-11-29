// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/graph.go and internal/layoutgraph/graph.go.

use crate::geometry::source_mul_add;

use super::{GraphArena, SourceEdgeAbduction, ViewId};
use crate::Point;
use crate::layout_graph::geometry::{
    crossings::graph::graph_edge_crossings, go_max, go_min, interval_gap,
};
use crate::layout_graph::scoring_hash::StateHash;
use crate::limits::{Cancellation, WorkError, scoring::ScoringPoll};

mod ancestry;
mod columns;
mod flow;
pub use flow::proof::{SourceFlowScenario, source_flow_checkpoints};
mod positioned;
pub(super) use positioned::PositionedScoreSweep;
pub(crate) use positioned::source_table_port_distance;
pub use positioned::sweep_proof::{SourceScoreSweepInput, source_score_sweep_checkpoint};
mod prepare;
mod routes;
mod sizeless;
pub(super) use sizeless::box_orientation;
mod symmetry;
pub(crate) use symmetry::SourceSymmetryWorkspace;
pub use symmetry::proof::{SourceSymmetryScenario, source_symmetry_checkpoints};

const TURN_PENALTY_MULTIPLIER: f64 = 0.125;
const CENTER_PORT_MULTIPLIER: f64 = 0.042_874_999_999_999_99;
const CROSSING_COST_WEIGHT: f64 = 0.110_592;

#[derive(Clone, Copy, Default)]
pub(crate) struct SourceEdgeLengthOptions<'a> {
    pub(crate) abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) include_node_sizes: bool,
    pub(crate) enforce_minimum_gap: bool,
    pub(crate) penalize_direction: bool,
}

impl SourceEdgeLengthOptions<'_> {
    pub(crate) const SIZELESS: Self = Self {
        abductions: None,
        include_node_sizes: false,
        enforce_minimum_gap: false,
        penalize_direction: true,
    };

    pub(crate) const POSITIONED: Self = Self {
        abductions: None,
        include_node_sizes: true,
        enforce_minimum_gap: false,
        penalize_direction: true,
    };

    fn flags(self) -> u8 {
        u8::from(self.include_node_sizes)
            | (u8::from(self.enforce_minimum_gap) << 1)
            | (u8::from(self.penalize_direction) << 2)
    }
}

impl GraphArena {
    pub(crate) fn source_node_edge_length(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let poll = ScoringPoll::new(cancellation)?;
        self.source_node_edge_length_polled(node, options, &poll)
    }

    pub(crate) fn source_nodes_edge_length(
        &self,
        nodes: &[usize],
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        if !options.include_node_sizes {
            return self.source_sizeless_nodes_edge_length(nodes, options, cancellation);
        }
        self.source_positioned_nodes_edge_length(nodes, options, cancellation)
    }

    fn source_node_edge_length_polled(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<f64, WorkError> {
        if options.include_node_sizes {
            self.source_positioned_node_edge_length(node, options, poll)
        } else {
            self.source_sizeless_node_edge_length(node, options, poll)
        }
    }

    pub(crate) fn source_edge_length(
        &self,
        view: ViewId,
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        if !options.include_node_sizes {
            return self.source_sizeless_edge_length(view, options, cancellation);
        }
        let cell_size = self.view(view).cell_size;
        let mut symmetry =
            SourceSymmetryWorkspace::new(matches!(cancellation, Cancellation::Signal(_)));
        self.source_edge_length_with_terms(view, options, cancellation, |arena, node, poll| {
            let length = arena.source_node_edge_length(node, options, cancellation)?;
            let columns =
                arena.source_column_crossing_cost(node, options.abductions, cancellation)?;
            let symmetry = arena.source_node_symmetry_polled(
                node,
                options.abductions,
                true,
                poll,
                &mut symmetry,
            )?;
            Ok(arena.source_placement_term(node, length + columns, symmetry, cell_size))
        })
    }

    pub(crate) fn source_swap_node_cost(
        &self,
        node: usize,
        cell_size: f64,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let options = SourceEdgeLengthOptions::POSITIONED;
        let value = self.source_node_edge_length(node, options, cancellation)?;
        let columns = self.source_column_crossing_cost(node, None, cancellation)?;
        let symmetry = self.source_node_symmetry(node, None, cancellation)?;
        Ok(self.source_placement_term(node, value + columns, symmetry, cell_size))
    }

    pub(in crate::layout_graph::source_views) fn source_placement_term(
        &self,
        node: usize,
        length_and_columns: f64,
        symmetry: f64,
        cell_size: f64,
    ) -> f64 {
        let incidence = self.ordered_graph.nodes[node].incident_edges.len();
        let count = u32::try_from(incidence).expect("bounded source incidence");
        source_mul_add(
            -(symmetry * cell_size),
            f64::from(count),
            length_and_columns,
        )
    }

    pub(crate) fn source_sizeless_edge_length(
        &self,
        view: ViewId,
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        debug_assert!(!options.include_node_sizes);
        self.source_edge_length_with_terms(view, options, cancellation, |arena, node, _| {
            let poll = ScoringPoll::new(cancellation)?;
            arena.source_sizeless_node_edge_length(node, options, &poll)
        })
    }

    fn source_edge_length_with_terms(
        &self,
        view: ViewId,
        options: SourceEdgeLengthOptions<'_>,
        cancellation: Cancellation<'_>,
        mut term: impl FnMut(&Self, usize, &ScoringPoll<'_>) -> Result<f64, WorkError>,
    ) -> Result<f64, WorkError> {
        let poll = ScoringPoll::new(cancellation)?;
        let key = self.source_edge_length_state(view, options);
        if key != 0
            && let Some(value) = self.view(view).edge_length_cache.get(&key)
        {
            return Ok(value);
        }

        let mut total = 0.0;
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            let value = term(self, node, &poll)?;
            poll.check()?;
            total += value;
        }
        let crossings = self.source_graph_edge_crossings(view, cancellation)?;
        #[allow(clippy::cast_precision_loss)]
        let total = source_mul_add(self.source_crossing_cost(view), crossings as f64, total);
        poll.check()?;
        if key != 0 {
            self.view(view).edge_length_cache.insert(key, total);
        }
        Ok(total)
    }

    pub(crate) fn source_graph_edge_crossings(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<i64, WorkError> {
        graph_edge_crossings(
            self.view(view).edges.iter().map(|&slot| {
                let edge = &self.ordered_graph.edges[slot];
                Some([edge.from, edge.to])
            }),
            |node| {
                let top_left = self.node_state[node].top_left?;
                let body = &self.ordered_graph.nodes[node];
                let center = Point {
                    x: source_mul_add(body.width, 0.5, top_left.x),
                    y: source_mul_add(body.height, 0.5, top_left.y),
                };
                let mut level = 1;
                let mut owner = self.owning_container(node);
                while let Some(container) = owner {
                    level += 1;
                    owner = self.owning_container(container);
                }
                Some((level, center))
            },
            cancellation,
        )
    }

    pub(crate) fn source_edge_length_state(
        &self,
        view: ViewId,
        options: SourceEdgeLengthOptions<'_>,
    ) -> u64 {
        let graph = self.view(view);
        let costs = graph.routing_costs();
        let mut state = StateHash::header(
            options.flags(),
            [
                graph.cell_size,
                costs.turn,
                costs.non_center_port,
                costs.crossing,
            ],
        );
        let node_id = |node: usize| self.ordered_graph.nodes[node].id;
        let edge_id = |edge: usize| self.ordered_graph.edges[edge].id;
        for &slot in &graph.nodes {
            let body = &self.ordered_graph.nodes[slot];
            let geometry = self.node_state[slot].top_left.map(|top_left| {
                [top_left.x, top_left.y, body.width, body.height].map(f64::to_bits)
            });
            let Some(updated) = state.node(
                body.id,
                geometry,
                body.incident_edges.iter().copied().map(edge_id),
            ) else {
                return 0;
            };
            state = updated;
        }
        state.finish(options.abductions.unwrap_or_default().iter().map(|record| {
            (
                edge_id(record.edge),
                [
                    record.original_from,
                    record.original_to,
                    record.current_to,
                    record.current_from,
                ]
                .map(|node| node.map(node_id)),
            )
        }))
    }

    pub(crate) fn source_turn_cost(&self, view: ViewId) -> f64 {
        self.view(view).initialize_routing_cost(
            |costs| &mut costs.turn,
            || self.compute_source_turn_cost(view),
        )
    }

    pub(super) fn source_turn_cost_value(&self, view: ViewId) -> f64 {
        let cached = self.view(view).routing_costs().turn;
        if cached == 0.0 {
            self.compute_source_turn_cost(view)
        } else {
            cached
        }
    }

    fn compute_source_turn_cost(&self, view: ViewId) -> f64 {
        TURN_PENALTY_MULTIPLIER
            * self.view(view).edges.len() as f64
            * self.source_max_edge_length(view)
    }

    pub(crate) fn source_crossing_cost(&self, view: ViewId) -> f64 {
        self.view(view).initialize_routing_cost(
            |costs| &mut costs.crossing,
            || {
                CROSSING_COST_WEIGHT
                    * self.view(view).edges.len() as f64
                    * self.source_max_edge_length(view)
            },
        )
    }

    pub(crate) fn source_container_alignment_cost(
        &self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, WorkError> {
        let poll = ScoringPoll::new(cancellation)?;
        let count = self.view(view).nodes.len();
        let mut total = 0.0;
        for i in 0..count.saturating_sub(1) {
            poll.at(i)?;
            let first = self.view(view).nodes[i];
            if !self.node_state[first].is_container {
                continue;
            }
            for j in i + 1..count {
                poll.at(j - i - 1)?;
                let second = self.view(view).nodes[j];
                if self.node_state[second].is_container
                    && self.owning_container(first) == self.owning_container(second)
                {
                    let a = &self.ordered_graph.nodes[first];
                    let b = &self.ordered_graph.nodes[second];
                    if a.width == b.width && a.height == b.height {
                        let a = self.node_state[first]
                            .top_left
                            .expect("positioned source container");
                        let b = self.node_state[second]
                            .top_left
                            .expect("positioned source container");
                        if a.x != b.x && a.y != b.y {
                            total += self.source_non_center_port_cost(view);
                        }
                    }
                }
            }
        }
        poll.check()?;
        Ok(total)
    }

    pub(crate) fn source_non_center_port_cost(&self, view: ViewId) -> f64 {
        let graph = self.view(view);
        if graph.edges.is_empty() {
            let cached = graph.routing_costs().non_center_port;
            return if cached == 0.0 { 0.0 } else { cached };
        }
        graph.initialize_routing_cost(
            |costs| &mut costs.non_center_port,
            || self.compute_source_non_center_port_cost(view),
        )
    }

    pub(super) fn source_non_center_port_cost_value(&self, view: ViewId) -> f64 {
        let graph = self.view(view);
        let cached = graph.routing_costs().non_center_port;
        if cached == 0.0 && !graph.edges.is_empty() {
            self.compute_source_non_center_port_cost(view)
        } else if cached == 0.0 {
            0.0
        } else {
            cached
        }
    }

    fn compute_source_non_center_port_cost(&self, view: ViewId) -> f64 {
        let graph = self.view(view);
        let mut cost =
            CENTER_PORT_MULTIPLIER * graph.edges.len() as f64 * self.source_max_edge_length(view);
        let mut minimum = f64::INFINITY;
        for &node in &graph.nodes {
            if !self.node_state[node].is_container {
                let body = &self.ordered_graph.nodes[node];
                minimum = go_min(go_min(minimum, body.height), body.width);
            }
        }
        if minimum != f64::INFINITY {
            cost = go_max(cost, minimum / 3.0);
        }
        cost
    }

    fn source_max_edge_length(&self, view: ViewId) -> f64 {
        let mut maximum = None;
        for &slot in &self.view(view).nodes {
            let Some(start) = self.node_state[slot].top_left else {
                continue;
            };
            let body = &self.ordered_graph.nodes[slot];
            for &edge_slot in &body.incident_edges {
                let edge = &self.ordered_graph.edges[edge_slot];
                let adjacent = if edge.from == slot {
                    edge.to
                } else {
                    edge.from
                };
                let Some(end) = self.node_state[adjacent].top_left else {
                    continue;
                };
                let neighbor = &self.ordered_graph.nodes[adjacent];
                let dx = interval_gap(
                    [start.x, start.x + body.width],
                    [end.x, end.x + neighbor.width],
                );
                let dy = interval_gap(
                    [start.y, start.y + body.height],
                    [end.y, end.y + neighbor.height],
                );
                let distance = if dx == 0.0 {
                    dy.abs()
                } else if dy == 0.0 {
                    dx.abs()
                } else {
                    source_mul_add(dy, dy, dx * dx).sqrt()
                };
                maximum = Some(go_max(maximum.unwrap_or(60.0), distance));
            }
        }
        maximum.unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod remaining_tests;
