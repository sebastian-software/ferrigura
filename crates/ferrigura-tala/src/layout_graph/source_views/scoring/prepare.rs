// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length.go.

use std::collections::HashMap;

use super::{GraphArena, SourceEdgeAbduction, SourceEdgeLengthOptions};
use crate::layout_graph::{Direction, LayoutEdge, leaf_clusters::Arrangement};
use crate::limits::{
    WorkError,
    scoring::{ScoringPoll, poll_slice},
};
use crate::ovg_seed::D2ShapeKind;

const MAX_LINEAR_LABELED_EDGES: usize = 64;

#[derive(Debug, PartialEq)]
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

impl GraphArena {
    pub(super) fn source_prepare_node_score(
        &self,
        node: usize,
        options: SourceEdgeLengthOptions<'_>,
        poll: &ScoringPoll<'_>,
    ) -> Result<PreparedNodeScore, WorkError> {
        let view = self.node_state[node]
            .graph
            .expect("source scorer node owns a graph view");
        let mut inherited = Vec::new();
        let abductions = if let Some(explicit) = options.abductions {
            explicit
        } else {
            let clusters = self.clusters(view);
            let mut vessels: Vec<_> = clusters.keys().copied().collect();
            vessels.sort_unstable_by_key(|&vessel| self.ordered_graph.nodes[vessel].id);
            for (index, vessel) in vessels.into_iter().enumerate() {
                poll.at(index)?;
                inherited.extend_from_slice(&self.cluster_records[clusters[&vessel].0].abductions);
            }
            &inherited
        };
        let mut used = vec![false; abductions.len()];
        poll_slice(used.len(), || poll.check())?;
        let incident = &self.ordered_graph.nodes[node].incident_edges;
        poll_slice(incident.len(), || poll.check())?;
        poll_slice(incident.len(), || poll.check())?;
        let mut edges = Vec::with_capacity(incident.len());
        for (index, &slot) in incident.iter().enumerate() {
            poll.at(index)?;
            let edge = &self.ordered_graph.edges[slot];
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            let original = [node, adjacent];
            let replacements = if options.include_node_sizes {
                resolve_abduction(abductions, &mut used, original, poll)?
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
            let preferred = if self.source_shape_kind(node) == D2ShapeKind::Table {
                (2, 0.5)
            } else if options.include_node_sizes {
                preferred_labeled_direction(self, node, &edges, poll)?.unwrap_or((3, 0.3))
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
        self.source_count_labeled_pairs(&mut edges, labeled);
        Ok(PreparedNodeScore {
            direction,
            factor,
            edges,
        })
    }

    fn source_count_labeled_pairs(&self, edges: &mut [PreparedIncident], labeled: usize) {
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
            let mut counts = HashMap::<_, usize>::new();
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
) -> Result<[usize; 2], WorkError> {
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
) -> Result<Option<(i8, f64)>, WorkError> {
    let mut counts = HashMap::<_, (usize, usize)>::new();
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
