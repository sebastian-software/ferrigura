// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/hierarchy/{placement,crossing,sifting}.go.
// The rigid proxy treats authored containers as opaque rectangular rank members.

use std::cmp::{Ordering, Reverse};

use super::{Interface, RigidRank};
use crate::go_rand::GoRand;
use crate::layout_graph::Direction;
use crate::{Error, NodeGeometry, Point};

mod align;

const MAX_WORK: usize = 250_000_000;
const SIBLING_GAP: f64 = 60.0;
const DUMMY_GAP: f64 = 50.0;
const RANK_PADDING: f64 = 60.0;
const MIN_PORT_CLEARANCE: f64 = 20.0;
const CROSSING_GAP: f64 = 50.0;
const MAX_CROSSING_GAP: f64 = 300.0;
const PRECISION: f64 = 0.0001;

#[derive(Debug)]
struct Node {
    level: usize,
    rank: usize,
    above: Vec<usize>,
    below: Vec<usize>,
    degree: usize,
    size: [f64; 2],
    dummy: bool,
}

impl Node {
    fn new(level: usize, size: [f64; 2], dummy: bool) -> Self {
        Self {
            level,
            rank: 0,
            above: Vec::new(),
            below: Vec::new(),
            degree: 0,
            size,
            dummy,
        }
    }
}

struct Layers {
    nodes: Vec<Node>,
    rows: Vec<Vec<usize>>,
}

pub(super) fn position(
    blocks: &[NodeGeometry],
    levels: &[usize],
    links: &[Interface],
    direction: Option<Direction>,
) -> Result<Vec<RigidRank>, Error> {
    let mut work = MAX_WORK;
    let horizontal = matches!(direction, Some(Direction::Left | Direction::Right));
    let reversed = matches!(direction, Some(Direction::Left | Direction::Top));
    let mut layers = Layers::new(blocks, levels, links, horizontal, &mut work)?;
    layers.minimize_crossings(&mut work)?;
    layers.sift(&mut work)?;
    let mut positions = layers.position_by_rank(links, horizontal, &mut work)?;
    let cross = align::balanced(&layers, &mut work)?;
    for (slot, point) in positions.iter_mut().enumerate() {
        point.x = cross[slot];
    }
    positions.truncate(blocks.len());
    Ok(positions
        .into_iter()
        .zip(levels)
        .enumerate()
        .map(|(slot, (mut origin, &level))| {
            if reversed {
                origin.y = -origin.y - layers.nodes[slot].size[1];
            }
            if horizontal {
                std::mem::swap(&mut origin.x, &mut origin.y);
            }
            RigidRank { level, origin }
        })
        .collect())
}

impl Layers {
    fn new(
        blocks: &[NodeGeometry],
        levels: &[usize],
        links: &[Interface],
        horizontal: bool,
        work: &mut usize,
    ) -> Result<Self, Error> {
        let mut nodes = Vec::with_capacity(blocks.len());
        for (block, &level) in blocks.iter().zip(levels) {
            let size = if horizontal {
                [block.height, block.width]
            } else {
                [block.width, block.height]
            };
            nodes.push(Node::new(level, size, false));
        }
        let mut incident = vec![Vec::new(); blocks.len()];
        for link in links {
            let [a, b] = link.owners;
            incident[a].push(b);
            incident[b].push(a);
            nodes[a].degree += 1;
            nodes[b].degree += 1;
            if nodes[a].level != nodes[b].level {
                let [above, below] = if nodes[a].level < nodes[b].level {
                    [a, b]
                } else {
                    [b, a]
                };
                connect(&mut nodes, above, below);
            }
        }
        // The isolated outer graph is connected. Go's split visits this
        // breadth-first order before shuffling proxy placement nodes at seed 0.
        let mut order = vec![0];
        let mut seen = vec![false; nodes.len()];
        seen[0] = true;
        let mut cursor = 0;
        while let Some(&node) = order.get(cursor) {
            cursor += 1;
            for &peer in &incident[node] {
                if !std::mem::replace(&mut seen[peer], true) {
                    order.push(peer);
                }
            }
        }
        if order.len() != nodes.len() {
            return Err(Error::InvalidGraph);
        }
        GoRand::new(0).shuffle(&mut order, || charge(work, 1))?;
        let count = 1 + levels.iter().copied().max().ok_or(Error::InvalidGraph)?;
        let mut result = Self {
            nodes,
            rows: vec![Vec::new(); count],
        };
        for &node in &order {
            let row = &mut result.rows[result.nodes[node].level];
            result.nodes[node].rank = row.len();
            row.push(node);
        }
        result.break_long_connections(&order, work)?;
        Ok(result)
    }

    fn break_long_connections(&mut self, order: &[usize], work: &mut usize) -> Result<(), Error> {
        for &node in order {
            let level = self.nodes[node].level;
            let mut long = self.nodes[node]
                .below
                .iter()
                .copied()
                .filter(|&other| self.nodes[other].level > level + 1)
                .collect::<Vec<_>>();
            long.sort_unstable_by_key(|&other| (self.nodes[other].rank, self.nodes[other].level));
            for other in long {
                self.nodes[node].below.retain(|&peer| peer != other);
                self.nodes[other].above.retain(|&peer| peer != node);
                let mut above = node;
                for l in level + 1..self.nodes[other].level {
                    charge(work, 1)?;
                    let dummy = self.nodes.len();
                    let mut item = Node::new(l, [1.0; 2], true);
                    item.rank = self.rows[l].len();
                    item.degree = 2;
                    self.nodes.push(item);
                    self.rows[l].push(dummy);
                    connect(&mut self.nodes, above, dummy);
                    above = dummy;
                }
                connect(&mut self.nodes, above, other);
            }
        }
        Ok(())
    }

    fn update_ranks(&mut self, level: usize) {
        for (rank, &node) in self.rows[level].iter().enumerate() {
            self.nodes[node].rank = rank;
        }
    }

    fn swap(&mut self, level: usize, a: usize, b: usize) {
        self.rows[level].swap(a, b);
        self.nodes[self.rows[level][a]].rank = a;
        self.nodes[self.rows[level][b]].rank = b;
    }

    fn minimize_crossings(&mut self, work: &mut usize) -> Result<(), Error> {
        let iterations = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        for _ in 0..iterations {
            for level in 0..self.rows.len() {
                let nodes = &self.nodes;
                let average = |index: usize| {
                    let neighbors = if level == 0 {
                        &nodes[index].below
                    } else {
                        &nodes[index].above
                    };
                    if neighbors.is_empty() {
                        0.0
                    } else {
                        let sum = neighbors
                            .iter()
                            .map(|&peer| nodes[peer].rank)
                            .sum::<usize>();
                        as_float(sum) / as_float(neighbors.len())
                    }
                };
                self.rows[level].sort_by(|&a, &b| average(a).total_cmp(&average(b)));
                self.update_ranks(level);
                let mut baseline = self.score(level, true, work)?;
                let len = self.rows[level].len();
                for at in 0..len {
                    let mut best: Option<(Score, usize)> = None;
                    for trial in at + 1..at + 4 {
                        let to = trial % len;
                        self.swap(level, at, to);
                        let score = self.score(level, true, work)?;
                        self.swap(level, at, to);
                        if best.is_none_or(|(prior, _)| score.improves(prior, false)) {
                            best = Some((score, to));
                        }
                    }
                    if let Some((score, to)) = best
                        && score.improves(baseline, false)
                    {
                        self.swap(level, at, to);
                        baseline = score;
                    }
                }
            }
        }
        Ok(())
    }

    fn sift(&mut self, work: &mut usize) -> Result<(), Error> {
        let mut queue: Vec<_> = self.rows.iter().flatten().copied().collect();
        queue.sort_unstable_by_key(|&node| {
            let n = &self.nodes[node];
            (Reverse(n.degree), n.level, n.rank)
        });
        let mut allow_equal = false;
        for _ in 0..10 {
            let mut changed = false;
            for &node in &queue {
                let level = self.nodes[node].level;
                let initial = self.nodes[node].rank;
                let count = self.rows[level].len();
                let mut best = self.score(level, true, work)?;
                if best.crossings == 0 || count == 1 {
                    continue;
                }
                let mut best_slot = initial;
                for at in initial..count - 1 {
                    self.swap(level, at, at + 1);
                    let score = self.score(level, true, work)?;
                    if score.improves(best, allow_equal) {
                        best = score;
                        best_slot = at + 1;
                    }
                }
                for at in (1..count).rev() {
                    self.swap(level, at, at - 1);
                    let score = self.score(level, true, work)?;
                    if score.improves(best, allow_equal) {
                        best = score;
                        best_slot = at - 1;
                    }
                }
                for at in 0..best_slot {
                    self.swap(level, at, at + 1);
                }
                changed |= best_slot != initial;
            }
            if !changed && allow_equal {
                break;
            }
            allow_equal = !changed;
        }
        Ok(())
    }

    fn score(&self, level: usize, both: bool, work: &mut usize) -> Result<Score, Error> {
        let mut segments = Vec::new();
        for &slot in &self.rows[level] {
            let node = &self.nodes[slot];
            for (peers, direction) in [(&node.above, false), (&node.below, true)] {
                if both || direction {
                    segments.extend(
                        peers
                            .iter()
                            .map(|&peer| (node.rank, self.nodes[peer].rank, direction)),
                    );
                }
            }
        }
        segments.sort_unstable_by_key(|&(start, end, side)| (start, end, side));
        charge(work, 1 + segments.len() * segments.len())?;
        let mut score = Score {
            crossings: 0,
            length: 0.0,
        };
        for (slot, &(start, end, side)) in segments.iter().enumerate() {
            let dx = as_float(start.abs_diff(end));
            score.length += (dx * dx + 1.0).sqrt();
            for &(other_start, other_end, other_side) in &segments[slot + 1..] {
                if side == other_side && start < other_start && end > other_end {
                    score.crossings += 1;
                }
            }
        }
        Ok(score)
    }

    fn position_by_rank(
        &self,
        links: &[Interface],
        horizontal: bool,
        work: &mut usize,
    ) -> Result<Vec<Point>, Error> {
        let mut points = vec![Point { x: 0.0, y: 0.0 }; self.nodes.len()];
        let mut y_offset = 0.0;
        for (level, row) in self.rows.iter().enumerate() {
            let mut x_offset = 0.0;
            let mut height = 0.0_f64;
            let mut greatest_body = 0.0_f64;
            for &node in row {
                points[node] = Point {
                    x: x_offset,
                    y: y_offset,
                };
                let [w, h] = self.nodes[node].size;
                greatest_body = greatest_body.max(h);
                if self.nodes[node].dummy {
                    x_offset += SIBLING_GAP;
                } else {
                    height = height.max(h);
                    x_offset += w.ceil() + SIBLING_GAP;
                }
            }
            let center = (y_offset + greatest_body / 2.0).ceil();
            for &node in row {
                let delta = (center - (y_offset + self.nodes[node].size[1] / 2.0)).ceil();
                points[node].y += delta;
            }
            let crossings = as_float(self.score(level, false, work)?.crossings);
            let mut label = 0.0_f64;
            for link in links {
                let [a, b] = link.owners.map(|node| self.nodes[node].level);
                if a.min(b) == level
                    && a.max(b) == level + 1
                    && let Some(size) = link.label
                {
                    label = label.max(size[usize::from(!horizontal)]);
                }
            }
            let gap = (crossings * CROSSING_GAP)
                .min(MAX_CROSSING_GAP)
                .max(label + CROSSING_GAP)
                .round();
            y_offset += (height + gap + 2.0 * MIN_PORT_CLEARANCE).ceil();
        }
        Ok(points)
    }
}

fn connect(nodes: &mut [Node], above: usize, below: usize) {
    if !nodes[above].below.contains(&below) {
        nodes[above].below.push(below);
        nodes[below].above.push(above);
    }
}

#[derive(Clone, Copy)]
struct Score {
    crossings: usize,
    length: f64,
}

impl Score {
    fn improves(self, before: Self, allow_equal: bool) -> bool {
        match self.crossings.cmp(&before.crossings) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal if allow_equal => self.length <= before.length,
            Ordering::Equal => {
                let delta = before.length - self.length;
                delta >= PRECISION
            }
        }
    }
}

fn as_float(value: usize) -> f64 {
    f64::from(u32::try_from(value).expect("bounded compound proxy"))
}

fn charge(work: &mut usize, cost: usize) -> Result<(), Error> {
    *work = work.checked_sub(cost).ok_or(Error::WorkLimit)?;
    Ok(())
}
