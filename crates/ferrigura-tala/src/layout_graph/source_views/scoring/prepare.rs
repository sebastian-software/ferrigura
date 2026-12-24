// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length.go.

use crate::fast_hash::{FastBuildHasher, FastHashMap};
use crate::layout_graph::scratch::{MAX_RETAINED_ENTRIES, Pool, Scratch, ScratchLease};
use std::cell::Cell;
use std::collections::HashMap;
use std::thread::LocalKey;

use super::{
    super::ClusterId, GraphArena, SourceEdgeAbduction, SourceEdgeLengthOptions,
    routes::ObstructionScratch,
};
use crate::context::{Cancellation, Cancelled};
use crate::layout_graph::{Arrangement, Direction, LayoutEdge};
use crate::placement_cost::poll::{ScoringPoll, poll_slice};

const MAX_LINEAR_LABELED_EDGES: usize = 64;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PreparedNodeScore {
    pub(super) direction: Option<i8>,
    pub(super) factor: f64,
    pub(super) edges: Vec<PreparedIncident>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PreparedIncident {
    pub(super) slot: usize,
    pub(super) adjacent: usize,
    pub(super) replacements: [usize; 2],
    pub(super) labels: usize,
}

#[derive(Default)]
pub(super) struct EdgeScratch {
    pub(super) prepared: PreparedNodeScore,
    pub(super) obstructions: ObstructionScratch,
    used: Vec<bool>,
    inherited: Vec<SourceEdgeAbduction>,
    vessel_order: Vec<(usize, ClusterId)>,
    label_counts: FastHashMap<[i64; 2], usize>,
}

thread_local! {
    static EDGE_SCRATCH: Pool<EdgeScratch> = const { Cell::new(None) };
}

impl Scratch for EdgeScratch {
    fn pool() -> &'static LocalKey<Pool<Self>> {
        &EDGE_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        if [
            self.prepared.edges.capacity(),
            self.used.capacity(),
            self.inherited.capacity(),
            self.vessel_order.capacity(),
            self.label_counts.capacity(),
        ]
        .into_iter()
        .any(|capacity| capacity > MAX_RETAINED_ENTRIES)
            || !self.obstructions.reset_for_pool()
        {
            return false;
        }
        self.prepared.edges.clear();
        self.used.clear();
        self.inherited.clear();
        self.vessel_order.clear();
        self.label_counts.clear();
        true
    }
}

/// The static incidence of one node, prepared for the first of its scores and kept for the
/// others while only positions change.
pub(super) struct NodeSetup<'a> {
    pub(super) node: usize,
    pub(super) options: SourceEdgeLengthOptions<'a>,
    scratch: Option<ScratchLease<EdgeScratch>>,
    prepared: bool,
    checks: usize,
}

impl<'a> NodeSetup<'a> {
    pub(super) fn new(node: usize, options: SourceEdgeLengthOptions<'a>) -> Self {
        Self {
            node,
            options,
            scratch: None,
            prepared: false,
            checks: 0,
        }
    }

    /// Scores another node next, with the same buffers.
    pub(super) fn turn_to(&mut self, node: usize) {
        self.node = node;
        self.prepared = false;
        self.scratch = self
            .scratch
            .take()
            .and_then(|mut scratch| scratch.reset_for_pool().then_some(scratch));
    }

    /// A caller that polls on its own sees the checkpoints of the preparation at every score.
    pub(super) fn ready(
        &mut self,
        arena: &GraphArena,
        cancellation: Cancellation<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<&mut EdgeScratch, Cancelled> {
        if !self.prepared {
            let before = poll.checkpoints();
            let mut scratch = self.scratch.take().unwrap_or_else(ScratchLease::new);
            arena.source_prepare_node_score_in(&mut scratch, self.node, self.options, poll)?;
            self.scratch = Some(scratch);
            self.prepared = true;
            self.checks = poll.checkpoints().wrapping_sub(before);
        } else if !matches!(cancellation, Cancellation::Signal(_)) {
            for _ in 0..self.checks {
                poll.check()?;
            }
        }
        Ok(self.scratch.as_mut().expect("prepared source score"))
    }
}

impl GraphArena {
    pub(super) fn source_prepare_node_score(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<ScratchLease<EdgeScratch>, Cancelled> {
        let mut scratch = ScratchLease::new();
        self.source_prepare_node_score_in(&mut scratch, node, options, poll)?;
        Ok(scratch)
    }

    fn source_prepare_node_score_in(
        &self,
        scratch: &mut EdgeScratch,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<(), Cancelled> {
        let EdgeScratch {
            prepared,
            used,
            inherited,
            vessel_order,
            label_counts,
            ..
        } = scratch;
        let view = self.node_state[node]
            .graph
            .expect("source scorer node owns a graph view");
        let abductions = if let Some(explicit) = options.abductions {
            explicit
        } else {
            let clusters = self.clusters(view);
            if !clusters.is_empty() {
                vessel_order.extend(clusters.iter().map(|(&vessel, &cluster)| (vessel, cluster)));
                vessel_order
                    .sort_unstable_by_key(|&(vessel, _)| self.ordered_graph.nodes[vessel].id);
                for (index, &(_, cluster)) in vessel_order.iter().enumerate() {
                    poll.at(index)?;
                    inherited.extend_from_slice(&self.cluster_records[cluster.0].abductions);
                }
            }
            inherited.as_slice()
        };
        used.resize(abductions.len(), false);
        poll_slice(used.len(), || poll.check())?;
        let incident = &self.ordered_graph.nodes[node].incident_edges;
        poll_slice(incident.len(), || poll.check())?;
        poll_slice(incident.len(), || poll.check())?;
        let edges = &mut prepared.edges;
        edges.reserve(incident.len());
        for (index, &slot) in incident.iter().enumerate() {
            poll.at(index)?;
            let edge = &self.ordered_graph.edges[slot];
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            let original = [node, adjacent];
            let replacements = if options.include_node_sizes && !abductions.is_empty() {
                resolve_abduction(abductions, used, original, poll)?
            } else {
                original
            };
            edges.push(PreparedIncident {
                slot,
                adjacent,
                replacements,
                labels: 0,
            });
        }

        let direction = self
            .direction(view, self.owning_container(node))
            .map(compass);
        let (direction, factor) = if !options.penalize_direction {
            (direction, 0.0)
        } else if direction.is_some() {
            (
                direction,
                if options.include_node_sizes { 6.0 } else { 1.5 },
            )
        } else {
            let preferred = if self.source_is_table(node) {
                (2, 0.5)
            } else if options.include_node_sizes {
                preferred_labeled_direction(self, node, edges, poll)?.unwrap_or((3, 0.3))
            } else {
                (3, 0.3)
            };
            let preferred = if self.node_state[node].is_cluster_vessel {
                let arrangement = self.cluster_records[self.clusters(view)[&node].0].arrangement;
                (
                    match arrangement {
                        Some(Arrangement::Row) => 4,
                        Some(Arrangement::Column) => 2,
                        None => preferred.0,
                    },
                    0.2,
                )
            } else {
                preferred
            };
            (Some(preferred.0), preferred.1)
        };

        let mut labeled = 0;
        for (index, edge) in edges.iter().enumerate() {
            poll.at(index)?;
            if options.include_node_sizes && self.ordered_graph.edges[edge.slot].label.is_some() {
                labeled += 1;
            }
        }
        self.source_count_labeled_pairs(edges, labeled, label_counts);
        prepared.direction = direction;
        prepared.factor = factor;
        Ok(())
    }

    fn source_count_labeled_pairs(
        &self,
        edges: &mut [PreparedIncident],
        labeled: usize,
        counts: &mut FastHashMap<[i64; 2], usize>,
    ) {
        if labeled == 0 {
            return;
        }
        let is_labeled =
            |edge: &PreparedIncident| self.ordered_graph.edges[edge.slot].label.is_some();
        let pair = |edge: &PreparedIncident| {
            edge.replacements
                .map(|slot| self.ordered_graph.nodes[slot].id)
        };
        if labeled > MAX_LINEAR_LABELED_EDGES {
            for edge in edges.iter().filter(|edge| is_labeled(edge)) {
                *counts.entry(pair(edge)).or_default() += 1;
            }
            for edge in edges.iter_mut().filter(|edge| is_labeled(edge)) {
                edge.labels = counts[&pair(edge)];
            }
        } else {
            for index in 0..edges.len() {
                if is_labeled(&edges[index]) {
                    let expected = pair(&edges[index]);
                    edges[index].labels = edges
                        .iter()
                        .filter(|edge| is_labeled(edge) && pair(edge) == expected)
                        .count();
                }
            }
        }
    }
}

fn resolve_abduction(
    abductions: &[SourceEdgeAbduction],
    used: &mut [bool],
    [node, adjacent]: [usize; 2],
    poll: &ScoringPoll<'_>,
) -> Result<[usize; 2], Cancelled> {
    for (index, record) in abductions.iter().enumerate() {
        poll.at(index)?;
        if used[index] {
            continue;
        }
        let current = [record.current_from, record.current_to];
        let original = [record.original_from, record.original_to];
        let replacement = if current == [Some(node), Some(adjacent)] {
            original
        } else if current == [Some(adjacent), Some(node)] {
            [original[1], original[0]]
        } else {
            continue;
        };
        used[index] = true;
        return Ok([
            replacement[0].unwrap_or(node),
            replacement[1].unwrap_or(adjacent),
        ]);
    }
    Ok([node, adjacent])
}

fn preferred_labeled_direction(
    arena: &GraphArena,
    node: usize,
    edges: &[PreparedIncident],
    poll: &ScoringPoll<'_>,
) -> Result<Option<(i8, f64)>, Cancelled> {
    if edges.len() <= 2 {
        for index in 0..edges.len() {
            poll.at(index)?;
        }
        return Ok(None);
    }
    let mut counts: FastHashMap<usize, (usize, usize)> = HashMap::with_hasher(FastBuildHasher);
    let mut last = None;
    for (index, incident) in edges.iter().enumerate() {
        poll.at(index)?;
        let edge = &arena.ordered_graph.edges[incident.slot];
        if incident.replacements != [node, incident.adjacent]
            || incident.adjacent == node
            || edge.label.is_none()
        {
            continue;
        }
        let (total, outward) = counts.entry(incident.adjacent).or_default();
        *total += 1;
        *outward += usize::from(semantic_from(edge) == node);
        if *total > 2 {
            last = Some(incident.adjacent);
        }
    }
    Ok(last.map(|adjacent| {
        let (total, outward) = counts[&adjacent];
        (if outward > total / 2 { -2 } else { 2 }, 10.0)
    }))
}

fn semantic_from(edge: &LayoutEdge) -> usize {
    if edge.source_arrow && !edge.target_arrow {
        edge.to
    } else {
        edge.from
    }
}

fn compass(direction: Direction) -> i8 {
    match direction {
        Direction::Top => 0,
        Direction::Right => 2,
        Direction::Bottom => 4,
        Direction::Left => -2,
    }
}

#[cfg(test)]
pub(super) mod tests;

#[cfg(test)]
mod scratch_tests;
