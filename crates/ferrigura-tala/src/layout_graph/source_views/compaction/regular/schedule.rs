// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/compaction_schedule.go.

use super::{CompactionAxis, GraphArena, RegularCompaction, ScoreCompaction, ViewId};
use crate::{
    Error, layout_graph::source_views::optimizer_image::OptimizerGraphImage, limits::Cancellation,
};

const SCHEDULE_ENTRIES: usize = 4;

pub(crate) struct CompactionSchedule {
    view: ViewId,
    entries: [Entry; SCHEDULE_ENTRIES],
    before: OptimizerGraphImage,
    next: usize,
    policy: CompactionPolicy,
    pub(crate) mismatches: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum CompactionPolicy {
    Always,
    #[default]
    SkipKnownNoOp,
    VerifyKnownNoOp,
}

#[derive(Default)]
struct Entry {
    key: Option<Key>,
    image: OptimizerGraphImage,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    axis: CompactionAxis,
    sized: bool,
    factor: u64,
    has_abductions: bool,
    move_work_limit: u64,
}

impl CompactionSchedule {
    pub(crate) fn new(view: ViewId) -> Self {
        Self {
            view,
            entries: std::array::from_fn(|_| Entry::default()),
            before: OptimizerGraphImage::default(),
            next: 0,
            policy: CompactionPolicy::default(),
            mismatches: 0,
        }
    }

    pub(crate) fn with_policy(mut self, policy: CompactionPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Runs a periodic source compaction for the same stable level and
    /// abduction slice. An unchanged no-op skips with one cancellation poll.
    /// Returns whether the schedule recognized a known no-op.
    pub(crate) fn run(
        &mut self,
        arena: &mut GraphArena,
        options: RegularCompaction<'_>,
        cancellation: Cancellation<'_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<bool, Error> {
        if self.policy == CompactionPolicy::Always {
            arena.compact_source_layout_axis(self.view, options, cancellation, score)?;
            return Ok(false);
        }
        let key = Key::from(options);
        let known = self.entries.iter().position(|entry| entry.key == Some(key));
        if let Some(slot) = known
            && self.entries[slot].image.unchanged(arena, self.view)
        {
            if self.policy == CompactionPolicy::VerifyKnownNoOp {
                arena.compact_source_layout_axis(self.view, options, cancellation, score)?;
                self.mismatches += u64::from(!self.entries[slot].image.unchanged(arena, self.view));
                return Ok(true);
            }
            if cancellation.reason().is_some() {
                return Err(Error::Cancelled);
            }
            return Ok(true);
        }
        self.before.capture(arena, self.view);
        arena.compact_source_layout_axis(self.view, options, cancellation, score)?;
        if self.before.unchanged(arena, self.view) {
            let slot = known.unwrap_or_else(|| {
                let slot = self.next;
                self.next = (slot + 1) % SCHEDULE_ENTRIES;
                slot
            });
            let entry = &mut self.entries[slot];
            entry.key = Some(key);
            std::mem::swap(&mut entry.image, &mut self.before);
        }
        Ok(false)
    }
}

impl From<RegularCompaction<'_>> for Key {
    fn from(options: RegularCompaction<'_>) -> Self {
        Self {
            axis: options.axis,
            sized: options.include_sizes,
            factor: options.factor.to_bits(),
            has_abductions: options.edge_abductions.is_some(),
            move_work_limit: options.move_work_limit,
        }
    }
}
