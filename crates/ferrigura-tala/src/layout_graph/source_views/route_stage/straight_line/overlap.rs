// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{coordinator,standalone_route_guard}.go.

use super::{Error, GraphArena, LineSelector, RouteEndpoint, SourceRouteWork};
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::{Point, layout_graph::geometry::source_segments_intersect};

impl LineSelector<'_> {
    pub(super) fn line_may_overlap(
        &self,
        [start, end]: [Point; 2],
        other_edges: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<bool, Error> {
        let mut overlapping = Vec::new();
        for &edge in other_edges {
            work.step()?;
            for segment in self.peers.path(self.arena, edge).windows(2) {
                work.step()?;
                let [other_start, other_end] = [segment[0], segment[1]];
                let both_vertical = start.x == end.x && other_start.x == other_end.x;
                let both_horizontal = start.y == end.y && other_start.y == other_end.y;
                if (both_vertical || both_horizontal)
                    && source_segments_intersect(other_start, other_end, start, end)
                {
                    overlapping.push(edge);
                    break;
                }
            }
        }
        if overlapping.is_empty() {
            return Ok(true);
        }
        self.arena
            .source_edges_can_overlap(self.edge, &overlapping, &self.cluster_members, work)
    }
}

impl GraphArena {
    pub(crate) fn source_edges_can_overlap(
        &self,
        edge: usize,
        other_edges: &[usize],
        clusters: &[FastHashSet<usize>; 2],
        work: &mut impl SourceRouteWork,
    ) -> Result<bool, Error> {
        let arrows = self.source_line_arrowheads(edge);
        if !other_edges.is_empty() && directed(arrows) {
            work.add(other_edges.len() as u64)?;
            let out = self.source_directed_overlap(edge, arrows, other_edges);
            work.check()?;
            return Ok(out);
        }
        for _ in 0..10 {
            work.add(other_edges.len() as u64)?;
        }
        work.check()?;
        if other_edges.is_empty() {
            return Ok(true);
        }
        Ok(self.source_bidirectional_overlap(edge, arrows, other_edges, clusters))
    }

    fn source_directed_overlap(
        &self,
        edge: usize,
        arrows: [&str; 2],
        other_edges: &[usize],
    ) -> bool {
        let record = &self.ordered_graph.edges[edge];
        !self.source_has_route_captions(edge)
            && other_edges.iter().all(|&other| {
                let other_record = &self.ordered_graph.edges[other];
                let other_arrows = self.source_line_arrowheads(other);
                directed(other_arrows)
                    && (record.from == other_record.from || record.to == other_record.to)
                    && arrows == other_arrows
                    && !self.source_has_route_captions(other)
                    && self.source_edge_styles_equivalent(edge, other)
            })
    }

    fn source_bidirectional_overlap(
        &self,
        edge: usize,
        arrows: [&str; 2],
        other_edges: &[usize],
        clusters: &[FastHashSet<usize>; 2],
    ) -> bool {
        if self.source_has_route_captions(edge)
            || other_edges.iter().any(|&other| {
                self.source_has_route_captions(other)
                    || !self.source_edge_styles_equivalent(edge, other)
            })
        {
            return false;
        }
        let is_cluster_edge = clusters.iter().any(|group| {
            !group.is_empty()
                && other_edges.iter().all(|&other| {
                    let record = &self.ordered_graph.edges[other];
                    group.contains(&record.from) || group.contains(&record.to)
                })
        });
        let arrows_match = if arrows.into_iter().all(arrow_present) && arrows[0] == arrows[1] {
            other_edges.iter().all(|&other| {
                let peers = self.source_line_arrowheads(other);
                peers.into_iter().all(arrow_present)
                    && (peers == arrows || [peers[1], peers[0]] == arrows)
            })
        } else {
            arrows.into_iter().all(|head| !arrow_present(head))
                && other_edges.iter().all(|&other| {
                    self.source_line_arrowheads(other)
                        .into_iter()
                        .all(|head| !arrow_present(head))
                })
        };
        if !arrows_match {
            return false;
        }
        if is_cluster_edge {
            return true;
        }

        let mut counts = FastHashMap::<usize, usize>::default();
        for index in std::iter::once(edge).chain(other_edges.iter().copied()) {
            let record = &self.ordered_graph.edges[index];
            *counts.entry(record.from).or_default() += 1;
            *counts.entry(record.to).or_default() += 1;
        }
        counts.values().any(|&count| count == other_edges.len() + 1)
    }

    pub(crate) fn source_line_arrowheads(&self, edge: usize) -> [&str; 2] {
        [false, true].map(|reverse| self.port_arrowhead(RouteEndpoint { edge, reverse }))
    }

    pub(in crate::layout_graph::source_views) fn source_edge_styles_equivalent(
        &self,
        first: usize,
        second: usize,
    ) -> bool {
        use crate::layout_graph::Appearance;
        let fallback = Appearance::default();
        let appearance = |edge| {
            self.edge_route_metadata
                .get(&edge)
                .map_or(&fallback, |metadata| &metadata.appearance)
        };
        appearance(first) == appearance(second)
    }
}

fn directed(heads: [&str; 2]) -> bool {
    arrow_present(heads[0]) != arrow_present(heads[1])
}

fn arrow_present(head: &str) -> bool {
    !head.is_empty() && head != "none"
}
