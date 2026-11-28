// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{crossing,sifting}.go.

use std::cmp::Reverse;

use super::{Body, PlacementGraph, RankSlot};
use crate::layout_graph::count_segment_crossings;
use crate::layout_graph::source_views::GraphArena;
use crate::limits::{Cancellation, WorkError};
use crate::{Error, Point};

const CROSSING_COMPARISON_PRECISION: f64 = 0.0001;

#[derive(Clone, Copy)]
enum Siblings {
    Level(usize),
    Children(RankSlot),
}

#[derive(Clone, Copy)]
pub(super) struct Score {
    pub(super) crossings: i64,
    pub(super) length: f64,
}

impl Score {
    fn improves(self, baseline: Self, allow_equal_length: bool) -> bool {
        if self.crossings != baseline.crossings {
            return self.crossings < baseline.crossings;
        }
        if allow_equal_length {
            return self.length <= baseline.length;
        }
        baseline.length - self.length >= CROSSING_COMPARISON_PRECISION
    }
}

#[derive(Default)]
pub(super) struct CrossingScratch {
    segments: Vec<[[usize; 2]; 2]>,
    rank_counts: Vec<[i64; 2]>,
}

impl PlacementGraph {
    pub(super) fn minimize_crossings(&mut self) -> Result<(), Error> {
        let iterations = self.levels.values().map(Vec::len).max().unwrap_or(0);
        let mut scratch = CrossingScratch::default();
        for _ in 0..iterations {
            for level in 0..self.levels.len() {
                self.minimize_siblings(Siblings::Level(level), level, &mut scratch)?;
            }
        }
        Ok(())
    }

    fn minimize_siblings(
        &mut self,
        scope: Siblings,
        level: usize,
        scratch: &mut CrossingScratch,
    ) -> Result<(), Error> {
        let count = self.siblings(scope).len();
        if count == 0 {
            return Err(Error::InvalidGraph);
        }
        self.sort_siblings_by_adjacency(scope, level > 0);
        self.rank_level(level);
        let mut baseline = scratch.score(self, self.siblings(scope))?;
        for index in 0..count {
            let (score, swap) = self.best_neighbor_swap(scope, level, index, scratch)?;
            if score.improves(baseline, false) {
                baseline = score;
                self.siblings_mut(scope).swap(index, swap);
            }
            self.rank_level(level);
        }
        for index in 0..count {
            let slot = self.siblings(scope)[index];
            let child = &self.items[slot];
            if child.optimize_children && !child.children.is_empty() {
                self.minimize_siblings(Siblings::Children(slot), level, scratch)?;
            }
        }
        Ok(())
    }

    fn sort_siblings_by_adjacency(&mut self, scope: Siblings, above: bool) {
        let mut siblings = self.siblings(scope).to_vec();
        siblings.sort_by(|&left, &right| {
            self.average_neighbor_rank(left, above)
                .total_cmp(&self.average_neighbor_rank(right, above))
        });
        *self.siblings_mut(scope) = siblings;
    }

    fn best_neighbor_swap(
        &mut self,
        scope: Siblings,
        level: usize,
        index: usize,
        scratch: &mut CrossingScratch,
    ) -> Result<(Score, usize), Error> {
        let count = self.siblings(scope).len();
        let mut best: Option<(Score, usize)> = None;
        for offset in 1..=3 {
            let swap = (index + offset) % count;
            self.siblings_mut(scope).swap(index, swap);
            self.rank_level(level);
            let score = scratch.score(self, self.siblings(scope))?;
            if best.is_none_or(|(old, _)| score.improves(old, false)) {
                best = Some((score, swap));
            }
            self.siblings_mut(scope).swap(index, swap);
        }
        best.ok_or(Error::InvalidGraph)
    }

    fn average_neighbor_rank(&self, index: RankSlot, above: bool) -> f64 {
        let node = &self.items[index];
        let peers = if above { &node.above } else { &node.below };
        if peers.is_empty() {
            return 0.0;
        }
        let sum: usize = peers.iter().map(|&peer| self.items[peer].rank).sum();
        sum as f64 / peers.len() as f64
    }

    pub(super) fn sift(&mut self, arena: &GraphArena) -> Result<(), Error> {
        let mut queue = Vec::new();
        for roots in self.levels.values() {
            self.visit_descendants(roots, true, &mut |slot| queue.push(slot));
        }
        queue.sort_by_key(|&slot| {
            let item = &self.items[slot];
            let degree = match item.body {
                Body::Node(node) => arena.ordered_graph.nodes[node]
                    .incident_edges
                    .iter()
                    .filter(|&&edge| {
                        super::super::is_structural_edge(&arena.ordered_graph.edges[edge])
                    })
                    .count(),
                Body::TableColumn | Body::Chain(_) => 2,
            };
            (Reverse(degree), item.level, item.rank)
        });
        let mut scratch = CrossingScratch::default();
        let mut allow_equal_length = false;
        for _ in 0..10 {
            let mut changed = false;
            for &slot in &queue {
                let old_rank = self.items[slot].rank;
                self.sift_one(slot, allow_equal_length, &mut scratch)?;
                changed |= self.items[slot].rank != old_rank;
            }
            if !changed && allow_equal_length {
                break;
            }
            allow_equal_length = !changed;
        }
        Ok(())
    }

    fn sift_one(
        &mut self,
        slot: RankSlot,
        allow_equal_length: bool,
        scratch: &mut CrossingScratch,
    ) -> Result<(), Error> {
        let level = self.items[slot].level;
        let scope = self.items[slot]
            .parent
            .map_or(Siblings::Level(level), Siblings::Children);
        let siblings = self.siblings(scope);
        let mut best = scratch.score(self, siblings)?;
        let count = siblings.len();
        if best.crossings == 0 || count == 1 {
            return Ok(());
        }
        let initial = siblings
            .iter()
            .position(|&node| node == slot)
            .ok_or(Error::InvalidGraph)?;
        let mut best_index = initial;
        for index in initial..count - 1 {
            self.siblings_mut(scope).swap(index, index + 1);
            self.rank_level(level);
            let score = scratch.score(self, self.siblings(scope))?;
            if score.improves(best, allow_equal_length) {
                best = score;
                best_index = index + 1;
            }
        }
        for index in (1..count).rev() {
            self.siblings_mut(scope).swap(index, index - 1);
            self.rank_level(level);
            let score = scratch.score(self, self.siblings(scope))?;
            if score.improves(best, allow_equal_length) {
                best = score;
                best_index = index - 1;
            }
        }
        for index in 0..best_index {
            self.siblings_mut(scope).swap(index, index + 1);
        }
        self.rank_level(level);
        Ok(())
    }

    fn siblings(&self, scope: Siblings) -> &[RankSlot] {
        match scope {
            Siblings::Level(level) => self.levels.get(&level).map_or(&[], Vec::as_slice),
            Siblings::Children(node) => &self.items[node].children,
        }
    }

    fn siblings_mut(&mut self, scope: Siblings) -> &mut Vec<RankSlot> {
        match scope {
            Siblings::Level(level) => self.levels.entry(level).or_default(),
            Siblings::Children(node) => &mut self.items[node].children,
        }
    }

    pub(super) fn visit_descendants(
        &self,
        nodes: &[RankSlot],
        for_optimization: bool,
        visit: &mut impl FnMut(RankSlot),
    ) {
        for &node in nodes {
            visit(node);
        }
        for &node in nodes {
            let item = &self.items[node];
            if !for_optimization || item.optimize_children {
                self.visit_descendants(&item.children, for_optimization, visit);
            }
        }
    }
}

impl CrossingScratch {
    fn score(&mut self, graph: &PlacementGraph, nodes: &[RankSlot]) -> Result<Score, Error> {
        self.collect(graph, nodes, true, true);
        let crossings = self.crossings()?;
        Ok(Score {
            crossings,
            length: self.length(),
        })
    }

    pub(super) fn length(&self) -> f64 {
        let mut length = 0.0;
        for &[[start, from_level], [end, to_level]] in &self.segments {
            let dx = start.abs_diff(end) as f64;
            let dy = from_level.abs_diff(to_level) as f64;
            length += if dx == 0.0 || dy == 0.0 {
                dx + dy
            } else {
                (dx * dx + dy * dy).sqrt()
            };
        }
        length
    }

    pub(super) fn collect(
        &mut self,
        graph: &PlacementGraph,
        nodes: &[RankSlot],
        include_above: bool,
        include_below: bool,
    ) {
        self.segments.clear();
        graph.visit_descendants(nodes, false, &mut |slot| {
            let node = &graph.items[slot];
            for &connected in node
                .above
                .iter()
                .filter(|_| include_above)
                .chain(node.below.iter().filter(|_| include_below))
            {
                let peer = &graph.items[connected];
                self.segments
                    .push([[node.rank, node.level], [peer.rank, peer.level]]);
            }
        });
        self.segments
            .sort_by_key(|segment| (segment[0][0], segment[1][0]));
    }

    pub(super) const fn segment_count(&self) -> usize {
        self.segments.len()
    }

    pub(super) fn crossings(&mut self) -> Result<i64, Error> {
        if self.segments.len() >= 32 {
            let level = self.segments[0][0][1];
            let count = self.segments.len();
            if self.segments.iter().all(|&[[_, start], [rank, end]]| {
                start == level && end.abs_diff(level) == 1 && rank / count <= 4
            }) {
                return Ok(self.adjacent_crossings(level));
            }
        }

        let segments: Vec<_> = self
            .segments
            .iter()
            .map(|segment| {
                segment.map(|[x, y]| Point {
                    x: x as f64,
                    y: y as f64,
                })
            })
            .collect();
        count_segment_crossings(&segments, Cancellation::None).map_err(WorkError::into_layout_error)
    }

    fn adjacent_crossings(&mut self, level: usize) -> i64 {
        let max_rank = self
            .segments
            .iter()
            .map(|segment| segment[1][0])
            .max()
            .unwrap_or(0);
        self.rank_counts.clear();
        self.rank_counts.resize(max_rank + 2, [0, 0]);
        let mut seen = [0_i64; 2];
        let mut crossings = 0;
        for &[_, [rank, end]] in &self.segments {
            let side = usize::from(end > level);
            let index = rank + 1;
            let mut greater = seen[side];
            let mut next = index;
            while next > 0 {
                greater -= self.rank_counts[next][side];
                next &= next - 1;
            }
            crossings += greater;
            let mut next = index;
            while next < self.rank_counts.len() {
                self.rank_counts[next][side] += 1;
                next += next & next.wrapping_neg();
            }
            seen[side] += 1;
        }
        crossings
    }
}

#[cfg(test)]
mod tests;
