// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/labeled_lanes.go.

use crate::Error;

use super::{Axis, Lane, MARKER_PITCH, step};

const PADDING: f64 = 2.0;

pub(super) struct LanePacking<'a> {
    lanes: &'a [Lane<'a>],
    axis: Axis,
    span: [f64; 2],
    label_span: [f64; 2],
    gaps: Vec<Vec<f64>>,
}

impl<'a> LanePacking<'a> {
    pub(super) fn new(
        lanes: &'a [Lane<'a>],
        axis: Axis,
        span: [f64; 2],
        work: &mut usize,
    ) -> Result<Self, Error> {
        let mut label_span = span;
        let mut gaps = vec![vec![0.0; lanes.len()]; lanes.len()];
        for (i, a) in lanes.iter().enumerate() {
            step(work)?;
            for &label in &a.labels {
                let [low, high] = axis.span(label);
                label_span[0] = label_span[0].min(low);
                label_span[1] = label_span[1].max(high);
            }
            for (j, b) in lanes.iter().enumerate().skip(i + 1) {
                step(work)?;
                let mut gap = MARKER_PITCH;
                for &label in &a.labels {
                    gap = gap.max(axis.span(label)[1] - a.slot + PADDING);
                }
                for &label in &b.labels {
                    gap = gap.max(b.slot - axis.span(label)[0] + PADDING);
                }
                for &first in &a.labels {
                    let first_end = axis.span(first)[1];
                    let [p0, p1] = axis.other().span(first);
                    for &second in &b.labels {
                        let second_start = axis.span(second)[0];
                        let [q0, q1] = axis.other().span(second);
                        if p1.min(q1) + PADDING > p0.max(q0) {
                            gap = gap.max(first_end - a.slot - second_start + b.slot + PADDING);
                        }
                    }
                }
                gaps[i][j] = gap.ceil();
            }
        }
        Ok(Self {
            lanes,
            axis,
            span,
            label_span,
            gaps,
        })
    }

    pub(super) fn fit_smallest_growth(
        &self,
        slots: &mut [f64],
        work: &mut usize,
    ) -> Result<bool, Error> {
        let width = (self.span[1] - self.span[0]).ceil();
        if !width.is_finite() || width >= usize::MAX as f64 {
            return Err(Error::InvalidGraph);
        }
        let max_growth = width as usize;
        let mut lower = vec![0.0; slots.len()];
        let (mut first, mut end) = (0, max_growth + 1);
        while first < end {
            step(work)?;
            let mid = first + (end - first) / 2;
            if self.pack(mid, slots, &mut lower, work)? {
                end = mid;
            } else {
                first = mid + 1;
            }
        }
        if first > max_growth {
            return Ok(false);
        }
        self.pack(first, slots, &mut lower, work)
    }

    fn pack(
        &self,
        growth: usize,
        slots: &mut [f64],
        lower: &mut [f64],
        work: &mut usize,
    ) -> Result<bool, Error> {
        for (index, a) in self.lanes.iter().enumerate().rev() {
            step(work)?;
            let mut minimum = self.span[0] + MARKER_PITCH / 2.0 + PADDING;
            let mut upper = self.span[1] - MARKER_PITCH / 2.0 - PADDING;
            for &label in &a.labels {
                let [start, end] = self.axis.span(label);
                minimum = minimum.max(self.label_span[0] - growth as f64 - start + a.slot);
                upper = upper.min(self.label_span[1] + growth as f64 - end + a.slot);
            }
            for (next, &slot) in slots.iter().enumerate().skip(index + 1) {
                step(work)?;
                upper = upper.min(slot - self.gaps[index][next]);
            }
            lower[index] = minimum.ceil();
            slots[index] = upper.floor();
            if slots[index] < lower[index] {
                return Ok(false);
            }
        }
        for (index, a) in self.lanes.iter().enumerate() {
            step(work)?;
            let mut minimum = lower[index];
            for (previous, &slot) in slots[..index].iter().enumerate() {
                step(work)?;
                minimum = minimum.max(slot + self.gaps[previous][index]);
            }
            slots[index] = slots[index].min(minimum.max(a.slot.round()));
        }
        Ok(true)
    }
}
