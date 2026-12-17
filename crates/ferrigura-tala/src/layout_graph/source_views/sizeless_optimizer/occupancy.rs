// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sizeless_optimizer.go.

use crate::Point;
use crate::fast_hash::FastHashMap;
use crate::limits::{OptimizationError, OptimizationErrorKind, OptimizationWorkGuard};

fn key(point: Point) -> Option<[u64; 2]> {
    let coordinates = [point.x, point.y];
    coordinates
        .iter()
        .all(|coordinate| !coordinate.is_nan())
        .then(|| {
            coordinates.map(|coordinate| {
                if coordinate == 0.0 {
                    0
                } else {
                    coordinate.to_bits()
                }
            })
        })
}

#[derive(Clone, Default)]
struct Entries {
    matching: FastHashMap<[u64; 2], usize>,
    // NaN keys participate in map length and copy, but no lookup can match them.
    unmatched: Vec<(Point, usize)>,
}

pub(super) struct Occupancy {
    entries: Entries,
    changes: Vec<([u64; 2], Option<usize>)>,
    rollback: Rollback,
}

enum Rollback {
    None,
    Journal,
    Copy(Entries),
}

impl Default for Occupancy {
    fn default() -> Self {
        Self {
            entries: Entries::default(),
            changes: Vec::new(),
            rollback: Rollback::None,
        }
    }
}

impl Occupancy {
    pub(super) fn reset(&mut self, positions: impl Iterator<Item = (usize, Point)>) {
        self.entries = Entries::default();
        for (node, point) in positions {
            self.insert(point, node);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.entries.matching.len() + self.entries.unmatched.len()
    }

    pub(super) fn get(&self, point: Point) -> Option<usize> {
        key(point).and_then(|key| self.entries.matching.get(&key).copied())
    }

    pub(super) fn delete(&mut self, point: Point) {
        if let Some(key) = key(point) {
            self.log(key);
            self.entries.matching.remove(&key);
        }
    }

    pub(super) fn insert(&mut self, point: Point, node: usize) {
        if let Some(key) = key(point) {
            self.log(key);
            self.entries.matching.insert(key, node);
        } else {
            self.entries.unmatched.push((point, node));
        }
    }

    fn log(&mut self, key: [u64; 2]) {
        if matches!(self.rollback, Rollback::Journal) {
            self.changes
                .push((key, self.entries.matching.get(&key).copied()));
        }
    }

    #[cfg(test)]
    pub(super) fn sorted_cells(&self) -> Vec<(i32, i32, usize)> {
        let mut cells = self
            .entries
            .matching
            .iter()
            .map(|(&[x, y], &slot)| (f64::from_bits(x) as i32, f64::from_bits(y) as i32, slot))
            .collect::<Vec<_>>();
        assert!(self.entries.unmatched.is_empty());
        cells.sort_unstable();
        cells
    }

    pub(super) fn begin(
        &mut self,
        finite: bool,
        work: &mut OptimizationWorkGuard<'_>,
    ) -> Result<(), OptimizationError> {
        let count = self.len() as u64;
        if finite {
            if count > 0
                && let Err(error) = work.add(count)
            {
                if !matches!(
                    error.kind,
                    OptimizationErrorKind::Limit(_) | OptimizationErrorKind::ArithmeticOverflow
                ) {
                    return Err(error);
                }
                for _ in 0..count {
                    work.step()?;
                }
            }
            self.rollback = Rollback::Journal;
        } else {
            let mut copy = Entries::default();
            for (&key, &node) in &self.entries.matching {
                work.step()?;
                copy.matching.insert(key, node);
            }
            for &entry in &self.entries.unmatched {
                work.step()?;
                copy.unmatched.push(entry);
            }
            self.rollback = Rollback::Copy(copy);
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, accepted: bool) {
        let rollback = std::mem::replace(&mut self.rollback, Rollback::None);
        if !accepted {
            match rollback {
                Rollback::None => {}
                Rollback::Journal => {
                    for (key, previous) in self.changes.drain(..).rev() {
                        if let Some(node) = previous {
                            self.entries.matching.insert(key, node);
                        } else {
                            self.entries.matching.remove(&key);
                        }
                    }
                }
                Rollback::Copy(entries) => {
                    self.entries.matching.clear();
                    self.entries.matching.extend(entries.matching);
                    self.entries.unmatched.clear();
                    self.entries.unmatched.extend(entries.unmatched);
                }
            }
        }
        self.changes.clear();
    }
}
