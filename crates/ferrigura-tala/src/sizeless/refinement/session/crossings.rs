// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_session.go.

use std::collections::HashMap;

use super::{Geometry, Refinement, ScoredState, Work};
use crate::layout_graph::geometry::crossings::graph::positioned_edges_cross;
use crate::{Error, Point};

pub(super) struct IncrementalCrossings {
    edge_groups: Vec<Option<usize>>,
    groups: Vec<Vec<usize>>,
}

pub(super) struct CrossingSnapshot {
    centers: Vec<[Point; 2]>,
    pub(super) count: u32,
}

impl IncrementalCrossings {
    pub(super) fn new(refinement: &Refinement<'_>) -> Self {
        let mut slots = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let edge_groups = refinement
            .edges
            .iter()
            .enumerate()
            .map(|(edge, &[from, to])| {
                let depth = refinement.crossing_level(from);
                if depth != refinement.crossing_level(to) {
                    return None;
                }
                let slot = *slots.entry(depth).or_insert_with(|| {
                    let slot = groups.len();
                    groups.push(Vec::new());
                    slot
                });
                groups[slot].push(edge);
                Some(slot)
            })
            .collect();
        Self {
            edge_groups,
            groups,
        }
    }

    pub(super) fn evaluate(
        &self,
        refinement: &Refinement<'_>,
        base: Option<&ScoredState>,
        geometry: &[Geometry],
        work: &mut Work,
    ) -> Result<CrossingSnapshot, Error> {
        refinement.charge_crossings(work)?;
        let edges = &refinement.edges;
        let centers_for = |edge: usize| edges[edge].map(|node| refinement.center(node));
        let Some(base) = base else {
            let centers: Vec<_> = (0..edges.len()).map(centers_for).collect();
            let mut count = 0;
            for group in &self.groups {
                for (position, &first) in group.iter().enumerate() {
                    for &second in &group[position + 1..] {
                        count += u32::from(cross(edges, &centers, first, second));
                    }
                }
            }
            return Ok(CrossingSnapshot { centers, count });
        };
        let old = &base.crossings;
        let mut centers = old.centers.clone();
        let moved: Vec<_> = edges
            .iter()
            .zip(&self.edge_groups)
            .enumerate()
            .map(|(edge, (&endpoints, group))| {
                let moved = group.is_some()
                    && endpoints
                        .iter()
                        .any(|&node| base.geometry[node] != geometry[node]);
                if moved {
                    centers[edge] = centers_for(edge);
                }
                moved
            })
            .collect();
        let mut count = i64::from(old.count);
        for (edge, &group) in self.edge_groups.iter().enumerate() {
            let Some(group) = group.filter(|_| moved[edge]) else {
                continue;
            };
            for &other in &self.groups[group] {
                if other == edge || (moved[other] && other < edge) {
                    continue;
                }
                // Match the full graph loop's predicate orientation. Pairs
                // whose two edges moved are visited once, at their first edge.
                let first = edge.min(other);
                let second = edge.max(other);
                count += i64::from(cross(edges, &centers, first, second))
                    - i64::from(cross(edges, &old.centers, first, second));
            }
        }
        let count = u32::try_from(count).map_err(|_| Error::WorkLimit)?;
        Ok(CrossingSnapshot { centers, count })
    }
}

fn cross(edges: &[[usize; 2]], centers: &[[Point; 2]], first: usize, second: usize) -> bool {
    positioned_edges_cross(edges[first], centers[first], edges[second], centers[second])
}
