// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/nudge_channels.go.

use crate::Error;

use super::RouteScan;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub lower: f64,
    pub upper: f64,
}

impl Bounds {
    pub const UNBOUNDED: Self = Self {
        lower: f64::NEG_INFINITY,
        upper: f64::INFINITY,
    };

    pub(super) fn intersect(&mut self, other: Self) {
        self.lower = self.lower.max(other.lower);
        self.upper = self.upper.min(other.upper);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub corridor: Bounds,
    pub clearance: Bounds,
}

#[derive(Clone, Copy)]
pub(super) struct Arc {
    pub from: usize,
    pub to: usize,
    pub separate: bool,
}

pub(super) fn find_limits(
    groups: &[Limits],
    arcs: &[Arc],
    gap: f64,
    work: &mut impl RouteScan,
) -> Result<Option<Vec<Bounds>>, Error> {
    work.add(groups.len() * 2)?;
    let mut positions: Vec<_> = groups
        .iter()
        .map(|group| {
            let mut range = Bounds {
                lower: group.corridor.lower + gap,
                upper: group.corridor.upper - gap,
            };
            range.intersect(group.clearance);
            range
        })
        .collect();
    for arc in arcs {
        work.step()?;
        let separation = if arc.separate { gap } else { 0.0 };
        positions[arc.to].lower = positions[arc.to]
            .lower
            .max(positions[arc.from].lower + separation);
    }
    for arc in arcs.iter().rev() {
        work.step()?;
        let separation = if arc.separate { gap } else { 0.0 };
        positions[arc.from].upper = positions[arc.from]
            .upper
            .min(positions[arc.to].upper - separation);
    }
    Ok(positions
        .iter()
        .all(|range| range.lower <= range.upper)
        .then_some(positions))
}

pub(super) fn spacing(groups: &[Limits], arcs: &[Arc], positions: &[f64]) -> f64 {
    let mut gap = f64::INFINITY;
    for (group, &position) in groups.iter().zip(positions) {
        gap = gap
            .min(position - group.corridor.lower)
            .min(group.corridor.upper - position);
    }
    for arc in arcs {
        if arc.separate {
            gap = gap.min(positions[arc.to] - positions[arc.from]);
        }
    }
    gap
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounded(lower: f64, upper: f64) -> Limits {
        Limits {
            corridor: Bounds { lower, upper },
            clearance: Bounds::UNBOUNDED,
        }
    }

    #[test]
    fn channel_gap_solves_coupled_different_intervals() {
        let groups = [bounded(0.0, 120.0), bounded(20.0, 180.0)];
        let arcs = [Arc {
            from: 0,
            to: 1,
            separate: true,
        }];
        let mut work = 10_000;
        let found = find_limits(&groups, &arcs, 60.0, &mut work)
            .unwrap()
            .unwrap();
        for (range, value) in found.iter().zip([60.0, 120.0]) {
            assert_eq!(range.lower, value);
            assert_eq!(range.upper, value);
        }
        assert!(
            find_limits(&groups, &arcs, 61.0, &mut work)
                .unwrap()
                .is_none()
        );
        let found = find_limits(&groups, &arcs, 20.0, &mut work)
            .unwrap()
            .unwrap();
        let midpoint: Vec<_> = found
            .iter()
            .map(|range| (range.lower + range.upper) / 2.0)
            .collect();
        assert!(spacing(&groups, &arcs, &midpoint) >= 20.0);
    }

    #[test]
    fn channel_gap_allows_same_path_legs_to_meet() {
        let groups = [bounded(0.0, 100.0), bounded(0.0, 100.0)];
        let arcs = [Arc {
            from: 0,
            to: 1,
            separate: false,
        }];
        let ranges = find_limits(&groups, &arcs, 50.0, &mut 10_000)
            .unwrap()
            .unwrap();
        for range in ranges {
            assert_eq!(range.lower, 50.0);
            assert_eq!(range.upper, 50.0);
        }
    }

    #[test]
    fn channel_gap_applies_node_clearance_as_an_absolute_bound() {
        let mut group = bounded(0.0, 100.0);
        group.clearance = Bounds {
            lower: 10.0,
            upper: 30.0,
        };
        let range = find_limits(&[group], &[], 30.0, &mut 100).unwrap().unwrap()[0];
        assert_eq!(range.lower, 30.0);
        assert_eq!(range.upper, 30.0);
        assert!(
            find_limits(&[group], &[], 31.0, &mut 100)
                .unwrap()
                .is_none()
        );
    }
}
