// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/hierarchy/brandes_kopf.go.

use std::collections::HashSet;

use super::{DUMMY_GAP, Layers, RANK_PADDING, SIBLING_GAP, charge};
use crate::Error;

const DIRECTIONS: [(bool, bool); 4] = [(true, true), (true, false), (false, true), (false, false)];

struct Alignment {
    previous: Vec<Option<usize>>,
    root: Vec<usize>,
    aligned: Vec<usize>,
    sink: Vec<usize>,
    x: Vec<f64>,
    shift: Vec<f64>,
    width: Vec<f64>,
    pad: Vec<[f64; 2]>,
}

pub(super) fn balanced(layers: &Layers, work: &mut usize) -> Result<Vec<f64>, Error> {
    let conflicts = conflicts(layers, work)?;
    let mut results = vec![[0.0; 4]; layers.nodes.len()];
    let mut extents = Vec::new();
    for (case, (top_down, left_to_right)) in DIRECTIONS.into_iter().enumerate() {
        let mut alignment = Alignment::new(layers, left_to_right);
        let mut levels: Vec<_> = (0..layers.rows.len()).collect();
        if !top_down {
            levels.reverse();
        }
        let mut order: Vec<_> = Vec::with_capacity(layers.nodes.len());
        for level in levels {
            let mut row = layers.rows[level].clone();
            if !left_to_right {
                row.reverse();
            }
            order.extend(row);
        }
        alignment.vertical(layers, &order, &conflicts, top_down, left_to_right, work)?;
        alignment.compact(layers, &order, left_to_right, work)?;
        let mut minimum = f64::INFINITY;
        let mut maximum = f64::NEG_INFINITY;
        for &node in &order {
            charge(work, 1)?;
            let x = alignment.x[node];
            let root = alignment.root[node];
            results[node][case] =
                x + alignment.width[root] / 2.0 - layers.nodes[node].size[0] / 2.0;
            minimum = minimum.min(x);
            maximum = maximum.max(x + alignment.width[node]);
        }
        extents.push([minimum, maximum]);
    }
    let mut narrowest = 0;
    for case in 1..extents.len() {
        let [lo, hi] = extents[case];
        let [before_lo, before_hi] = extents[narrowest];
        if hi - lo < before_hi - before_lo {
            narrowest = case;
        }
    }
    let shifts = DIRECTIONS.map(|(_, left)| usize::from(!left));
    let shifts = shifts
        .iter()
        .enumerate()
        .map(|(case, &edge)| extents[narrowest][edge] - extents[case][edge])
        .collect::<Vec<_>>();
    let mut balanced = Vec::with_capacity(layers.nodes.len());
    for mut values in results {
        for (value, shift) in values.iter_mut().zip(&shifts) {
            *value += shift;
        }
        values.sort_by(f64::total_cmp);
        balanced.push((values[1] / 2.0 + values[2] / 2.0).round());
    }
    Ok(balanced)
}

fn conflicts(layers: &Layers, work: &mut usize) -> Result<HashSet<[usize; 2]>, Error> {
    let mut conflicts = HashSet::new();
    for row in &layers.rows {
        for forward in [true, false] {
            let mut bound = None;
            for index in 0..row.len() {
                let node = row[if forward {
                    index
                } else {
                    row.len() - index - 1
                }];
                for &above in &layers.nodes[node].above {
                    charge(work, 1)?;
                    let rank = layers.nodes[above].rank;
                    if layers.nodes[node].dummy && layers.nodes[above].dummy {
                        bound = Some(bound.map_or(rank, |old: usize| {
                            if forward {
                                old.max(rank)
                            } else {
                                old.min(rank)
                            }
                        }));
                    } else if bound
                        .is_some_and(|edge| if forward { rank < edge } else { rank > edge })
                    {
                        conflicts.insert([node, above]);
                        conflicts.insert([above, node]);
                    }
                }
            }
        }
    }
    Ok(conflicts)
}

impl Alignment {
    fn new(layers: &Layers, left_to_right: bool) -> Self {
        let count = layers.nodes.len();
        let mut previous = vec![None; count];
        let mut pad = vec![[0.0; 2]; count];
        for row in &layers.rows {
            if let (Some(&first), Some(&last)) = (row.first(), row.last()) {
                pad[first][0] = RANK_PADDING;
                pad[last][1] = RANK_PADDING;
            }
            for pair in row.windows(2) {
                if left_to_right {
                    previous[pair[1]] = Some(pair[0]);
                } else {
                    previous[pair[0]] = Some(pair[1]);
                }
            }
        }
        Self {
            previous,
            root: (0..count).collect(),
            aligned: (0..count).collect(),
            sink: (0..count).collect(),
            x: vec![
                if left_to_right {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                };
                count
            ],
            shift: vec![
                if left_to_right {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                };
                count
            ],
            width: layers.nodes.iter().map(|node| node.size[0]).collect(),
            pad,
        }
    }

    fn vertical(
        &mut self,
        layers: &Layers,
        order: &[usize],
        conflicts: &HashSet<[usize; 2]>,
        top_down: bool,
        left_to_right: bool,
        work: &mut usize,
    ) -> Result<(), Error> {
        let mut boundary = None;
        for &node in order {
            charge(work, 1)?;
            if self.previous[node].is_none() {
                boundary = None;
            }
            let neighbors = if top_down {
                &layers.nodes[node].above
            } else {
                &layers.nodes[node].below
            };
            if neighbors.is_empty() {
                continue;
            }
            let mut neighbors = neighbors.clone();
            neighbors.sort_unstable_by_key(|&neighbor| layers.nodes[neighbor].rank);
            let [first, last] = [(neighbors.len() - 1) / 2, neighbors.len() / 2];
            let mut median = [neighbors[first], neighbors[last]];
            if !left_to_right {
                median.swap(0, 1);
            }
            for neighbor in median {
                let rank = layers.nodes[neighbor].rank;
                let aligned = boundary.is_some_and(|edge| {
                    if left_to_right {
                        edge >= rank
                    } else {
                        edge <= rank
                    }
                });
                if conflicts.contains(&[node, neighbor]) || self.aligned[node] != node || aligned {
                    continue;
                }
                let root = self.root[neighbor];
                self.aligned[neighbor] = node;
                self.root[node] = root;
                self.aligned[node] = root;
                self.width[root] = self.width[root].max(self.width[node]);
                for side in 0..2 {
                    self.pad[root][side] = self.pad[root][side].max(self.pad[node][side]);
                }
                boundary = Some(rank);
            }
        }
        Ok(())
    }

    fn compact(
        &mut self,
        layers: &Layers,
        order: &[usize],
        left_to_right: bool,
        work: &mut usize,
    ) -> Result<(), Error> {
        for &node in order {
            charge(work, 1)?;
            if node == self.root[node] && self.x[node].is_infinite() {
                self.place_block(layers, node, left_to_right, work)?;
            }
        }
        let mut boundaries = vec![Vec::new(); self.root.len()];
        for &node in order {
            charge(work, 1)?;
            let root = self.root[node];
            self.x[node] = self.x[root];
            if let Some(previous) = self.previous[node]
                && self.sink[root] != self.sink[self.root[previous]]
            {
                boundaries[self.sink[root]].push(node);
            }
        }
        for &sink in order {
            charge(work, 1)?;
            if self.sink[self.root[sink]] != sink {
                continue;
            }
            if self.shift[sink].is_infinite() {
                self.shift[sink] = 0.0;
            }
            for &node in &boundaries[sink] {
                charge(work, 1)?;
                let previous = self.previous[node].ok_or(Error::InvalidGraph)?;
                let [previous_root, current_root] = [self.root[previous], self.root[node]];
                let gap = self.gap(layers, previous, node, left_to_right);
                let offset = self.shift[sink] + self.x[current_root] - self.x[previous_root];
                let prior = self.sink[previous_root];
                self.shift[prior] = if left_to_right {
                    self.shift[prior].min(offset - self.width[previous_root] - gap)
                } else {
                    self.shift[prior].max(offset + self.width[current_root] + gap)
                };
            }
        }
        for &node in order {
            self.x[node] += self.shift[self.sink[self.root[node]]];
            if !self.x[node].is_finite() {
                return Err(Error::InvalidGraph);
            }
        }
        Ok(())
    }

    fn place_block(
        &mut self,
        layers: &Layers,
        first: usize,
        left_to_right: bool,
        work: &mut usize,
    ) -> Result<(), Error> {
        let mut stack = vec![(first, first)];
        self.x[first] = 0.0;
        while let Some(&(root, current)) = stack.last() {
            charge(work, 1)?;
            if let Some(previous) = self.previous[current] {
                let previous_root = self.root[previous];
                if self.x[previous_root].is_infinite() {
                    self.x[previous_root] = 0.0;
                    stack.push((previous_root, previous_root));
                    continue;
                }
                if self.sink[root] == root {
                    self.sink[root] = self.sink[previous_root];
                }
                if self.sink[root] == self.sink[previous_root] {
                    let gap = self.gap(layers, previous, current, left_to_right);
                    self.x[root] = if left_to_right {
                        self.x[root].max(self.x[previous_root] + self.width[previous_root] + gap)
                    } else {
                        self.x[root].min(self.x[previous_root] - self.width[root] - gap)
                    };
                }
            }
            let next = self.aligned[current];
            if next == root {
                stack.pop();
            } else if let Some(last) = stack.last_mut() {
                last.1 = next;
            }
        }
        Ok(())
    }

    fn gap(&self, layers: &Layers, previous: usize, current: usize, left_to_right: bool) -> f64 {
        let gap = if layers.nodes[previous].dummy || layers.nodes[current].dummy {
            DUMMY_GAP
        } else {
            SIBLING_GAP
        };
        let left = self.pad[self.root[previous]][usize::from(left_to_right)];
        let right = self.pad[self.root[current]][usize::from(!left_to_right)];
        gap + left + right
    }
}
