// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_score_memo.go.

use super::{GraphArena, Point};
use crate::layout_graph::source_views::{SourceEdgeAbduction, scoring::SourceEdgeLengthOptions};
use crate::limits::Cancellation;
use crate::sizeless::precision_compare;

mod table_cache;

use table_cache::SCORE_TABLES;

const MIN_SLOTS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ScoreLevel {
    #[default]
    Empty,
    LowerBound,
    EdgeLength,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CandidateScore {
    pub(super) level: ScoreLevel,
    pub(super) length: f64,
    pub(super) extra: [f64; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Key {
    node: usize,
    id: i64,
    x: u64,
    y: u64,
}

impl Key {
    fn hash(self) -> u64 {
        let mut hash = (self.id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ self.x;
        hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        hash ^= self.y.wrapping_add(hash >> 29);
        hash = hash.wrapping_mul(0x94d0_49bb_1331_11eb);
        hash ^ (hash >> 32)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    key: Key,
    version: u64,
    clock: u64,
    costs: [u64; 2],
    score: CandidateScore,
}

#[derive(Clone, Copy, Default)]
pub(in crate::layout_graph::source_views) struct ScoreMemoObservation {
    pub(in crate::layout_graph::source_views) lookups: u64,
    pub(in crate::layout_graph::source_views) hits: u64,
    pub(in crate::layout_graph::source_views) lower_bounds: u64,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct MemoVerification {
    pub(crate) hits: u64,
    pub(crate) lower_bounds: u64,
    pub(crate) mismatches: u64,
}

pub(in crate::layout_graph::source_views) struct SizedScoreMemo {
    pub(in crate::layout_graph::source_views) enabled: bool,
    pub(in crate::layout_graph::source_views) suspended: bool,
    pub(in crate::layout_graph::source_views) version: u64,
    pub(in crate::layout_graph::source_views) clock: u64,
    pub(in crate::layout_graph::source_views) observation: Option<ScoreMemoObservation>,
    verification: Option<MemoVerification>,
    last_mover: Option<usize>,
    last_move: u64,
    other_move: u64,
    slots: Vec<Slot>,
    spare: Vec<Slot>,
    used: usize,
}

impl SizedScoreMemo {
    pub(in crate::layout_graph::source_views) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            suspended: false,
            version: u64::from(enabled),
            clock: 0,
            observation: None,
            verification: None,
            last_mover: None,
            last_move: 0,
            other_move: 0,
            slots: Vec::new(),
            spare: Vec::new(),
            used: 0,
        }
    }

    pub(in crate::layout_graph::source_views) fn observe_verification(&mut self, verify: bool) {
        self.verification = verify.then(MemoVerification::default);
    }

    pub(in crate::layout_graph::source_views) fn verification(&self) -> MemoVerification {
        self.verification.unwrap_or_default()
    }

    pub(in crate::layout_graph::source_views) fn invalidate(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.used = 0;
        self.last_mover = None;
        self.last_move = 0;
        self.other_move = 0;
    }

    pub(in crate::layout_graph::source_views) fn moved(&mut self, node: usize) {
        self.clock = self.clock.wrapping_add(1);
        if self.last_mover != Some(node) {
            self.other_move = self.last_move;
            self.last_mover = Some(node);
        }
        self.last_move = self.clock;
    }

    pub(super) fn usable(
        &self,
        arena: &GraphArena,
        node: usize,
        cancellation: Cancellation<'_>,
    ) -> Option<[u64; 2]> {
        if !self.enabled || self.suspended || !matches!(cancellation, Cancellation::Signal(_)) {
            return None;
        }
        let owner = arena.node_state[node].graph?;
        let costs = arena.view(owner).routing_costs();
        if costs.turn.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
            || (costs.crossing.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
                && arena.ordered_graph.nodes[node]
                    .incident_edges
                    .iter()
                    .any(|edge| {
                        arena
                            .edge_columns
                            .get(edge)
                            .is_some_and(|cols| cols.iter().all(Option::is_some))
                    }))
        {
            return None;
        }
        Some([costs.turn.to_bits(), costs.crossing.to_bits()])
    }

    fn live(&self, slot: Slot) -> bool {
        let latest_other = if self.last_mover == Some(slot.key.node) {
            self.other_move
        } else {
            self.last_move
        };
        latest_other <= slot.clock
    }

    fn index(&self, key: Key) -> usize {
        let mask = self.slots.len() - 1;
        let mut index = (key.hash() as usize) & mask;
        loop {
            let slot = self.slots[index];
            if slot.version != self.version || slot.key == key {
                return index;
            }
            index = (index + 1) & mask;
        }
    }

    fn lookup(&mut self, key: Key, costs: [u64; 2]) -> CandidateScore {
        if self.slots.is_empty() {
            return CandidateScore::default();
        }
        let slot = self.slots[self.index(key)];
        let hit = slot.version == self.version && self.live(slot) && slot.costs == costs;
        if let Some(observation) = &mut self.observation {
            observation.lookups += 1;
            observation.hits += u64::from(hit);
            observation.lower_bounds +=
                u64::from(hit && slot.score.level == ScoreLevel::LowerBound);
        }
        if hit {
            slot.score
        } else {
            CandidateScore::default()
        }
    }

    fn store(&mut self, key: Key, costs: [u64; 2], score: CandidateScore) {
        if self.slots.is_empty() {
            self.slots = SCORE_TABLES.get(MIN_SLOTS);
        }
        let index = self.index(key);
        let slot = self.slots[index];
        if slot.version == self.version {
            if self.live(slot) && slot.score.level >= score.level && slot.costs == costs {
                return;
            }
        } else {
            self.used += 1;
        }
        self.slots[index] = Slot {
            key,
            version: self.version,
            clock: self.clock,
            costs,
            score,
        };
        if 2 * self.used > self.slots.len() {
            self.grow();
        }
    }

    fn grow(&mut self) {
        let size = self.slots.len();
        let live = self
            .slots
            .iter()
            .filter(|slot| slot.version == self.version && self.live(**slot))
            .count();
        let required = if 4 * live > size { 2 * size } else { size };
        let spare = std::mem::take(&mut self.spare);
        let replacement = if spare.len() == required {
            let mut spare = spare;
            spare.fill(Slot::default());
            spare
        } else {
            SCORE_TABLES.put(spare);
            SCORE_TABLES.get(required)
        };
        let previous = std::mem::replace(&mut self.slots, replacement);
        self.used = live;
        for &slot in &previous {
            if slot.version == self.version && self.live(slot) {
                let index = self.index(slot.key);
                self.slots[index] = slot;
            }
        }
        self.spare = previous;
    }
}

impl Drop for SizedScoreMemo {
    fn drop(&mut self) {
        SCORE_TABLES.put(std::mem::take(&mut self.slots));
        SCORE_TABLES.put(std::mem::take(&mut self.spare));
    }
}

pub(in crate::layout_graph::source_views) struct SizedScoring<'c, 'm> {
    pub(in crate::layout_graph::source_views) cancellation: Cancellation<'c>,
    pub(in crate::layout_graph::source_views) memo: Option<&'m mut SizedScoreMemo>,
}

impl<'a> From<Cancellation<'a>> for SizedScoring<'a, '_> {
    fn from(cancellation: Cancellation<'a>) -> Self {
        Self {
            cancellation,
            memo: None,
        }
    }
}

pub(super) struct CandidateMemo<'a> {
    memo: &'a mut SizedScoreMemo,
    node: usize,
    id: i64,
    costs: [u64; 2],
}

impl<'a> CandidateMemo<'a> {
    pub(super) fn new(
        memo: &'a mut SizedScoreMemo,
        arena: &GraphArena,
        node: usize,
        cancellation: Cancellation<'_>,
    ) -> Option<Self> {
        let costs = memo.usable(arena, node, cancellation)?;
        Some(Self {
            memo,
            node,
            id: arena.ordered_graph.nodes[node].id,
            costs,
        })
    }

    fn key(&self, location: Point) -> Key {
        Key {
            node: self.node,
            id: self.id,
            x: location.x.to_bits(),
            y: location.y.to_bits(),
        }
    }

    pub(super) fn lookup(&mut self, location: Point) -> CandidateScore {
        self.memo.lookup(self.key(location), self.costs)
    }

    pub(super) fn verify(
        &mut self,
        arena: &mut GraphArena,
        abductions: Option<&[SourceEdgeAbduction]>,
        known: CandidateScore,
        [offset, bound]: [f64; 2],
    ) {
        let Some(verification) = &mut self.memo.verification else {
            return;
        };
        if known.level == ScoreLevel::Empty {
            return;
        }
        verification.hits += 1;
        verification.lower_bounds += u64::from(known.level == ScoreLevel::LowerBound);
        let cancellation = Cancellation::None;
        let exact = arena.source_node_edge_length(
            self.node,
            SourceEdgeLengthOptions {
                abductions,
                ..SourceEdgeLengthOptions::POSITIONED
            },
            cancellation,
        );
        let matches = exact.is_ok_and(|exact| {
            if known.level == ScoreLevel::LowerBound {
                let wrongly_discarded = bound != f64::INFINITY
                    && precision_compare(known.length - offset, bound).is_gt()
                    && !precision_compare(exact - offset, bound).is_gt();
                return !(known.length > exact || wrongly_discarded);
            }
            if exact.to_bits() != known.length.to_bits() {
                return false;
            }
            if known.level == ScoreLevel::All {
                let columns =
                    arena.source_column_crossing_cost(self.node, abductions, cancellation);
                let symmetry = arena.source_node_symmetry(self.node, abductions, cancellation);
                return columns.is_ok_and(|score| score.to_bits() == known.extra[0].to_bits())
                    && symmetry.is_ok_and(|score| score.to_bits() == known.extra[1].to_bits());
            }
            true
        });
        verification.mismatches += u64::from(!matches);
    }

    pub(super) fn store(&mut self, location: Point, score: CandidateScore) {
        self.memo.store(self.key(location), self.costs, score);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::go_rand::GoRand;

    #[test]
    fn source_score_memo_table_matches_the_independent_map() {
        let mut rng = GoRand::new(5);
        let mut memo = SizedScoreMemo::new(true);
        let mut reference = HashMap::<(usize, u64, u64), ([u64; 2], CandidateScore, usize)>::new();
        let mut moves = Vec::new();
        let mut rebuilt = 0;
        for operation in 0..300_000 {
            let node = rng.int31n(40);
            let x = rng.int31n(30) as u64;
            let y = rng.int31n(30) as u64;
            let costs = [rng.int31n(2) as u64, rng.int31n(2) as u64];
            let key = Key {
                node,
                id: (node % 7) as i64,
                x,
                y,
            };
            let map_key = (node, x, y);
            let valid = |since| moves[since..].iter().all(|&mover| mover == node);
            match rng.int31n(1000) {
                0..=2 => {
                    memo.invalidate();
                    reference.clear();
                    moves.clear();
                }
                3..=59 => {
                    let mover = rng.int31n(4);
                    memo.moved(mover);
                    moves.push(mover);
                }
                60..=499 => {
                    let level = [
                        ScoreLevel::LowerBound,
                        ScoreLevel::EdgeLength,
                        ScoreLevel::All,
                    ][rng.int31n(3)];
                    let length = f64::from(u32::try_from(rng.int31n(1000)).unwrap());
                    let score = CandidateScore {
                        level,
                        length,
                        extra: [length + 1.0, length + 2.0],
                    };
                    let old_size = memo.slots.len();
                    memo.store(key, costs, score);
                    rebuilt += usize::from(old_size != memo.slots.len());
                    if reference.get(&map_key).is_none_or(|&(other, old, since)| {
                        other != costs || old.level < level || !valid(since)
                    }) {
                        reference.insert(map_key, (costs, score, moves.len()));
                    }
                }
                _ => {
                    let expected = reference
                        .get(&map_key)
                        .filter(|&&(other, _, since)| other == costs && valid(since))
                        .map_or_else(CandidateScore::default, |&(_, score, _)| score);
                    assert_eq!(memo.lookup(key, costs), expected, "operation {operation}");
                }
            }
        }
        assert!(memo.slots.len() > 64);
        assert!(rebuilt > 0);
    }
}
