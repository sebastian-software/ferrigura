// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{graph,poll}.go.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{SCORING_POLL_INTERVAL, segments_cross};
use crate::Point;
use crate::limits::{Cancellation, WorkError, WorkGuard};

const MAX_RETAINED_ENTRIES: usize = 4096;

#[derive(Clone, Copy)]
struct PositionedEdge {
    endpoints: [usize; 2],
    centers: [Point; 2],
}

thread_local! {
    static CROSSING_SCRATCH: RefCell<GraphCrossingScratch> =
        RefCell::new(GraphCrossingScratch::default());
}

/// Counts positioned edge crossings within a container level using scratch
/// owned by this thread. A nested evaluation uses independent temporary storage.
pub(crate) fn graph_edge_crossings(
    edges: impl IntoIterator<Item = Option<[usize; 2]>>,
    positioned: impl Fn(usize) -> Option<(usize, Point)>,
    cancellation: Cancellation<'_>,
) -> Result<i64, WorkError> {
    CROSSING_SCRATCH.with(|scratch| match scratch.try_borrow_mut() {
        Ok(mut scratch) => scratch.count(edges, positioned, cancellation),
        Err(_) => GraphCrossingScratch::default().count(edges, positioned, cancellation),
    })
}

#[derive(Default)]
struct GraphCrossingScratch {
    level_slots: HashMap<usize, usize>,
    groups: Vec<Vec<PositionedEdge>>,
}

impl GraphCrossingScratch {
    /// Counts crossings among positioned graph edges at the same container level.
    /// Edges with incomplete endpoints are omitted. Scratch is reusable after
    /// success, cancellation, or unwinding.
    fn count(
        &mut self,
        edges: impl IntoIterator<Item = Option<[usize; 2]>>,
        positioned: impl Fn(usize) -> Option<(usize, Point)>,
        cancellation: Cancellation<'_>,
    ) -> Result<i64, WorkError> {
        let mut poll = ScoringPoll::new(cancellation)?;
        let lease = ScratchLease(self);
        for (index, endpoints) in edges.into_iter().enumerate() {
            poll.at(index)?;
            let Some([from, to]) = endpoints else {
                continue;
            };
            let (Some((level, start)), Some((target_level, end))) =
                (positioned(from), positioned(to))
            else {
                continue;
            };
            if level == target_level {
                lease.0.add(
                    level,
                    PositionedEdge {
                        endpoints: [from, to],
                        centers: [start, end],
                    },
                );
            }
        }

        let mut total = 0;
        let active = lease.0.level_slots.len();
        for group in &lease.0.groups[..active] {
            total += count_group(group, &mut poll)?;
        }
        poll.check()?;
        Ok(total)
    }

    fn add(&mut self, level: usize, edge: PositionedEdge) {
        let next_slot = self.level_slots.len();
        let slot = *self.level_slots.entry(level).or_insert(next_slot);
        if slot == self.groups.len() {
            self.groups.push(Vec::new());
        }
        self.groups[slot].push(edge);
    }

    fn release(&mut self) {
        let retained = self
            .groups
            .iter()
            .fold(self.groups.capacity(), |count, group| {
                count.saturating_add(group.capacity())
            });
        if retained > MAX_RETAINED_ENTRIES {
            *self = Self::default();
            return;
        }
        self.level_slots.clear();
        for group in &mut self.groups {
            group.clear();
        }
    }
}

struct ScratchLease<'a>(&'a mut GraphCrossingScratch);

impl Drop for ScratchLease<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn count_group(group: &[PositionedEdge], poll: &mut ScoringPoll<'_>) -> Result<i64, WorkError> {
    let mut count = 0;
    for (index, first) in group.iter().take(group.len().saturating_sub(1)).enumerate() {
        poll.at(index)?;
        for (offset, second) in group[index + 1..].iter().enumerate() {
            poll.at(offset)?;
            count += i64::from(positioned_edges_cross(
                first.endpoints,
                first.centers,
                second.endpoints,
                second.centers,
            ));
        }
    }
    poll.check()?;
    Ok(count)
}

pub(crate) fn positioned_edges_cross(
    [a, b]: [usize; 2],
    [start, end]: [Point; 2],
    [c, d]: [usize; 2],
    [next_start, next_end]: [Point; 2],
) -> bool {
    a != c && a != d && b != c && b != d && segments_cross(start, end, next_start, next_end)
}

struct ScoringPoll<'a> {
    guard: WorkGuard<'a>,
    signal_pending: Option<usize>,
}

impl<'a> ScoringPoll<'a> {
    fn new(cancellation: Cancellation<'a>) -> Result<Self, WorkError> {
        Ok(Self {
            guard: WorkGuard::new(cancellation, "EdgeLength", i64::MAX)?,
            signal_pending: matches!(cancellation, Cancellation::Signal(_)).then_some(0),
        })
    }

    fn at(&mut self, iteration: usize) -> Result<(), WorkError> {
        if iteration.is_multiple_of(SCORING_POLL_INTERVAL) {
            return self.check();
        }
        Ok(())
    }

    fn check(&mut self) -> Result<(), WorkError> {
        if let Some(pending) = &mut self.signal_pending {
            *pending += 1;
            if *pending < SCORING_POLL_INTERVAL {
                return Ok(());
            }
            *pending = 0;
        }
        self.guard.check()
    }
}

#[cfg(test)]
mod tests;
