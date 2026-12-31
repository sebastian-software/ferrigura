//! The lines from the aliases of a YAML diagram to the boxes that they refer to
//! (`docs/diagrams/yaml.md`).
//!
//! All aliases of one value share a line, which enters the value's box on one side. A line only runs
//! where no box is: along in the gaps between the boxes of one depth, and across in the channels
//! between two depths. Every channel has three parts: tracks for these lines next to the boxes on
//! both sides of it, and the tracks of the tree's own lines between them. A line passes the middle
//! part straight, at a place where no line of the tree runs along.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::layout::Node;

/// The least room between two parallel lines, and between a line and what it passes.
const CLEARANCE: f64 = 8.0;

/// The room between a box and the first track next to it.
const FIRST_TRACK: f64 = 20.0;

/// The distance between two tracks.
const TRACK_PITCH: f64 = 10.0;

/// The length that the tracks take before they move closer together.
const TRACKS_LENGTH: f64 = 200.0;

/// The least distance between two tracks. Every line needs a box to refer to, so a drawing with many
/// tracks is large across too.
const LEAST_PITCH: f64 = 5.0;

/// How many tracks are searched for a free place. The lines beyond them take further ones in order.
const SEARCHED_TRACKS: usize = 40;

/// Places that are closer than this are the same.
const SAME: f64 = 0.05;

/// How close to the place where it enters a box a line may arrive to run straight on.
const STRAIGHT: f64 = 5.0;

/// The radius of a turn.
const RADIUS: f64 = crate::style::EDGE_RADIUS;

/// How many times its radius two turns next to each other need between them.
const TURN: f64 = 2.0 * std::f64::consts::SQRT_2;

/// The two sides of a box along: the lines of the tree arrive at its start and leave at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Start,
    Finish,
}

/// The aliases of one value whose lines enter its boxes on the same side.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reference {
    /// Each alias.
    pub from: Vec<Alias>,
    /// The boxes of the value, in order. All of them have the same depth.
    pub to: Vec<Entry>,
    /// The side where the line enters. It is `Start` for the aliases that are less deep than the
    /// value: they leave their box at its end. So do those of the same depth, and the deeper ones
    /// leave at the start.
    pub side: End,
}

/// Where the line of an alias starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Alias {
    pub node: usize,
    /// Which one of the lines of the box it is.
    pub exit: usize,
    /// Where it leaves across, from the origin of the box.
    pub at: f64,
}

/// Where a line enters a box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Entry {
    pub node: usize,
    /// The place across, from the origin of the box.
    pub at: f64,
    /// How far the outline is inside the box there, where the corner is round.
    pub inset: f64,
}

/// A point of a line: along, across, and the radius of the turn there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Bend {
    pub along: f64,
    pub across: f64,
    pub radius: f64,
}

/// A part of the line of a reference.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Part {
    /// The alias in [`Reference::from`] where the part starts, before its first bend. Without one
    /// the part starts on another one.
    pub from: Option<usize>,
    pub bends: Vec<Bend>,
}

/// The part of a line on a track: every place across where it is entered or left, in order.
#[derive(Debug, Default)]
struct Run {
    places: Vec<f64>,
    track: usize,
}

impl Run {
    fn new(mut places: Vec<f64>) -> Self {
        places.sort_by(f64::total_cmp);
        places.dedup_by(|next, place| *next - *place < SAME);
        Self { places, track: 0 }
    }

    /// Where the run starts and ends. A line that runs straight on needs no track and has no ends.
    fn ends(&self) -> Option<(f64, f64)> {
        match self.places.as_slice() {
            [first, .., last] => Some((*first, *last)),
            _ => None,
        }
    }

    /// The radius of the turn at `place`: two turns next to each other do not touch.
    fn radius(&self, place: f64) -> f64 {
        let before = self.places.partition_point(|other| *other < place - SAME);
        let after = self.places.partition_point(|other| *other < place + SAME);
        let above = before
            .checked_sub(1)
            .map(|index| place - self.places[index]);
        let below = self.places.get(after).map(|other| other - place);
        [above, below]
            .into_iter()
            .flatten()
            .fold(RADIUS, |radius, room| radius.min(room / TURN))
    }
}

/// How a line passes one channel, seen from the boxes that it enters.
#[derive(Debug)]
struct Step {
    channel: usize,
    /// The part on the tracks at the side of those boxes.
    near: Run,
    /// Where the line passes the channel.
    cross: f64,
    /// The part on the tracks at the other side.
    far: Run,
    /// Where the line passes the boxes after the channel, if it goes on.
    passage: f64,
}

impl Step {
    /// The near or the far part, and where its track is along. The boxes that the line enters are
    /// at the side `side` of the channel.
    fn track(&self, is_near: bool, side: usize, channels: &Channels<'_>) -> (&Run, f64) {
        let (run, side) = if is_near {
            (&self.near, side)
        } else {
            (&self.far, 1 - side)
        };
        (run, channels.track(self.channel, side, run.track))
    }
}

/// The way of the line of a reference.
#[derive(Debug)]
pub(super) struct Route {
    /// Where the line enters each box, across.
    entries: Vec<f64>,
    /// Where the line leaves each alias, across.
    leaves: Vec<f64>,
    /// The step that each alias joins, or `None` for one of the same depth, which joins the near
    /// part of the first step.
    joins: Vec<Option<usize>>,
    /// The channels on the way. Between boxes of the same depth it is one, which is not passed.
    steps: Vec<Step>,
}

/// The lines along that a channel has, in order: the place across, and the index of the reference.
/// The lines of the tree have none.
type Taken = Vec<(f64, Option<usize>)>;

/// The ways of all lines, and how many tracks each channel has next to the boxes before it and next
/// to those after it.
pub(super) struct Routes {
    pub routes: Vec<Route>,
    pub tracks: Vec<[usize; 2]>,
}

/// How long the part of a channel is that has `count` tracks.
pub(super) fn tracks_length(count: usize) -> f64 {
    match count {
        0 => 0.0,
        _ => FIRST_TRACK + (count - 1) as f64 * pitch(count),
    }
}

fn pitch(count: usize) -> f64 {
    (TRACKS_LENGTH / count.saturating_sub(1).max(1) as f64).clamp(LEAST_PITCH, TRACK_PITCH)
}

/// Finds the ways of the lines of `references` between the boxes with the origins `across`.
/// `by_depth` has the boxes of each depth in order.
pub(super) fn route(
    nodes: &[Node],
    across: &[f64],
    by_depth: &[Vec<usize>],
    references: &[Reference],
) -> Routes {
    let boxes = Boxes {
        nodes,
        across,
        by_depth,
    };
    let mut taken = boxes.taken(references);
    let mut routes: Vec<Route> = references
        .iter()
        .enumerate()
        .map(|(index, reference)| boxes.way(reference, index, &mut taken))
        .collect();
    let mut runs: Vec<[Vec<&mut Run>; 2]> = by_depth.iter().map(|_| Default::default()).collect();
    for (route, reference) in routes.iter_mut().zip(references) {
        for step in &mut route.steps {
            let side = reference.near();
            runs[step.channel][side].push(&mut step.near);
            runs[step.channel][1 - side].push(&mut step.far);
        }
    }
    let tracks = runs.into_iter().map(|sides| sides.map(assign)).collect();
    Routes { routes, tracks }
}

impl Reference {
    /// The side of a channel where the boxes of the value are: before it (0) or after it (1).
    fn near(&self) -> usize {
        usize::from(self.side == End::Start)
    }
}

/// The boxes as the lines see them.
struct Boxes<'a> {
    nodes: &'a [Node],
    across: &'a [f64],
    by_depth: &'a [Vec<usize>],
}

impl Boxes<'_> {
    fn depth(&self, reference: &Reference) -> usize {
        let first = reference.to.first();
        first.map_or(0, |entry| self.nodes[entry.node].depth)
    }

    /// The lines along that the tree has, and the ends of the references, by channel. The channel
    /// `depth` is the one after the boxes of that depth.
    fn taken(&self, references: &[Reference]) -> Vec<Taken> {
        let Self { nodes, across, .. } = self;
        let mut taken: Vec<Taken> = vec![Vec::new(); self.by_depth.len()];
        for (index, node) in nodes.iter().enumerate() {
            for link in &node.links {
                let from = across[index] + link.at;
                let targets = link
                    .children
                    .iter()
                    .map(|&child| nodes[child].target(across[child], from));
                taken[node.depth].extend([from].into_iter().chain(targets).map(|at| (at, None)));
            }
        }
        for (index, reference) in references.iter().enumerate() {
            let depth = self.depth(reference);
            for entry in &reference.to {
                let place = across[entry.node] + entry.at;
                taken[depth - reference.near()].push((place, Some(index)));
            }
            for alias in &reference.from {
                let own = nodes[alias.node].depth;
                let channel = own - usize::from(own > depth);
                taken[channel].push((across[alias.node] + alias.at, Some(index)));
            }
        }
        for lines in &mut taken {
            lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        taken
    }

    /// The way of one line, from the boxes that it enters to the alias with the most boxes between.
    fn way(&self, reference: &Reference, index: usize, taken: &mut [Taken]) -> Route {
        let Self { nodes, across, .. } = self;
        let depth = self.depth(reference);
        let mut entries: Vec<f64> = reference
            .to
            .iter()
            .map(|entry| across[entry.node] + entry.at)
            .collect();
        let (leaves, joins): (Vec<f64>, Vec<Option<usize>>) = reference
            .from
            .iter()
            .map(|alias| {
                let step = nodes[alias.node].depth.abs_diff(depth).checked_sub(1);
                (across[alias.node] + alias.at, step)
            })
            .unzip();
        let leaving = |step: Option<usize>| {
            let aliases = leaves.iter().zip(&joins);
            aliases
                .filter(move |(_, join)| **join == step)
                .map(|(place, _)| *place)
        };
        // A line that almost meets the box runs straight on.
        let middle = entries.len() / 2;
        if let Some(entry) = entries.get_mut(middle)
            && let Some(place) = leaving(Some(0)).find(|place| (place - *entry).abs() < STRAIGHT)
        {
            *entry = place;
        }

        let count = joins.iter().flatten().max().map_or(0, |last| last + 1);
        let mut place = entries.get(middle).copied().unwrap_or_default();
        let mut near: Vec<f64> = entries.iter().copied().chain(leaving(None)).collect();
        let mut steps = Vec::with_capacity(count.max(1));
        for step in 0..count {
            // The boxes after the channel, seen from the box that the line enters.
            let (channel, passed) = match reference.side {
                End::Finish => (depth + step, depth + step + 1),
                End::Start => (depth - 1 - step, depth - 1 - step),
            };
            let anywhere = (f64::NEG_INFINITY, f64::INFINITY);
            let cross = free(&[&taken[channel]], index, place, anywhere).unwrap_or(place);
            take(&mut taken[channel], cross, index);
            near.push(cross);
            let mut far: Vec<f64> = leaving(Some(step)).chain([cross]).collect();
            place = cross;
            if step + 1 < count {
                place = self.gap(passed, taken, index, cross);
                take(&mut taken[passed - 1], place, index);
                take(&mut taken[passed], place, index);
                far.push(place);
            }
            steps.push(Step {
                channel,
                near: Run::new(std::mem::replace(&mut near, vec![place])),
                cross,
                far: Run::new(far),
                passage: place,
            });
        }
        if steps.is_empty() {
            steps.push(Step {
                channel: depth,
                near: Run::new(near),
                cross: place,
                far: Run::default(),
                passage: place,
            });
        }
        Route {
            entries,
            leaves,
            joins,
            steps,
        }
    }

    /// The room that a box takes across.
    fn room(&self, node: usize) -> (f64, f64) {
        let (start, end) = self.nodes[node].room;
        (self.across[node] + start, self.across[node] + end)
    }

    /// The place nearest to `wish` where a line can pass the boxes of the depth `depth`.
    fn gap(&self, depth: usize, taken: &[Taken], owner: usize, wish: f64) -> f64 {
        let boxes = &self.by_depth[depth];
        // The gap `index` is the one before the box `index`.
        let place = |index: usize| {
            let start = index.checked_sub(1).map_or(f64::NEG_INFINITY, |before| {
                self.room(boxes[before]).1 + CLEARANCE
            });
            let end = boxes
                .get(index)
                .map_or(f64::INFINITY, |after| self.room(*after).0 - CLEARANCE);
            free(
                &[&taken[depth - 1], &taken[depth]],
                owner,
                wish,
                (start, end),
            )
        };
        let distance = |place: Option<f64>| place.map_or(f64::INFINITY, |at| (at - wish).abs());
        let first = boxes.partition_point(|node| self.room(*node).1 < wish);
        let mut best = place(first);
        for index in (0..first).rev() {
            if wish - self.room(boxes[index]).0 >= distance(best) {
                break;
            }
            let found = place(index);
            if distance(found) < distance(best) {
                best = found;
            }
        }
        for index in first + 1..=boxes.len() {
            if self.room(boxes[index - 1]).1 - wish >= distance(best) {
                break;
            }
            let found = place(index);
            if distance(found) < distance(best) {
                best = found;
            }
        }
        best.unwrap_or(wish)
    }
}

fn take(lines: &mut Taken, place: f64, owner: usize) {
    let at = lines.partition_point(|(other, _)| *other < place);
    lines.insert(at, (place, Some(owner)));
}

/// The place nearest to `wish` between the two ends of `room` that keeps its distance from the lines
/// `taken`, except for those of `owner`.
fn free(taken: &[&Taken], owner: usize, wish: f64, room: (f64, f64)) -> Option<f64> {
    let wish = wish.max(room.0).min(room.1);
    let before = Some(pass(taken, owner, wish, -1.0)).filter(|place| *place >= room.0);
    let after = Some(pass(taken, owner, wish, 1.0)).filter(|place| *place <= room.1);
    match (before, after) {
        (Some(before), Some(after)) if after - wish < wish - before => Some(after),
        (before, after) => before.or(after),
    }
}

/// The first place that is free from `wish` on: towards the end across if `sign` is 1, and towards
/// the start if it is -1.
fn pass(taken: &[&Taken], owner: usize, wish: f64, sign: f64) -> f64 {
    // Two lines can be this close.
    const LEAST: f64 = CLEARANCE - SAME;
    let mut lists: Vec<_> = taken
        .iter()
        .map(|lines| {
            let from = wish - sign * LEAST;
            let split = lines.partition_point(|(place, _)| *place < from);
            let (before, after) = lines.split_at(split);
            let lines: Box<dyn Iterator<Item = &(f64, Option<usize>)>> = if sign > 0.0 {
                Box::new(after.iter())
            } else {
                Box::new(before.iter().rev())
            };
            lines.peekable()
        })
        .collect();
    let mut place = wish;
    loop {
        let start = place;
        for lines in &mut lists {
            while let Some((line, of)) = lines.next_if(|(line, _)| (line - place) * sign < LEAST) {
                if *of != Some(owner) && (line - place) * sign > -LEAST {
                    place = line + sign * CLEARANCE;
                }
            }
        }
        if place == start {
            return place;
        }
    }
}

/// Gives each run a track, counted from the boxes, on which it touches no other one. The short runs
/// come first and take the first free track, so a line around another one is outside of it. Returns
/// the number of tracks.
fn assign(mut runs: Vec<&mut Run>) -> usize {
    let length = |run: &Run| run.ends().map_or(0.0, |(first, last)| last - first);
    runs.sort_by(|a, b| length(a).total_cmp(&length(b)));
    // The runs of each track: the end of each one by its start.
    let mut tracks: Vec<BTreeMap<i64, f64>> = Vec::new();
    let mut others = Vec::new();
    for run in runs {
        let Some((first, last)) = run.ends() else {
            continue;
        };
        let (start, end) = (first - CLEARANCE, last + CLEARANCE);
        let is_free = |track: &BTreeMap<i64, f64>| {
            track
                .range(..=key(end))
                .next_back()
                .is_none_or(|(_, last)| *last < start)
        };
        run.track = match tracks.iter().position(is_free) {
            Some(track) => track,
            None if tracks.len() < SEARCHED_TRACKS => {
                tracks.push(BTreeMap::new());
                tracks.len() - 1
            }
            None => {
                others.push((key(start), key(last), run));
                continue;
            }
        };
        tracks[run.track].insert(key(first), last);
    }
    // From one end across to the other one, a run takes the track that has been free for longest.
    others.sort_by_key(|(start, ..)| *start);
    let mut count = tracks.len();
    let mut used: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::new();
    for (start, last, run) in others {
        let is_free = used.peek().is_some_and(|Reverse((end, _))| *end < start);
        let free = if is_free { used.pop() } else { None };
        run.track = free.map_or(count, |Reverse((_, track))| track);
        count = count.max(run.track + 1);
        used.push(Reverse((last, run.track)));
    }
    count
}

fn key(place: f64) -> i64 {
    (place * 64.0).round() as i64
}

/// Where the channels are along: where the boxes of each depth start, and how long those are.
pub(super) struct Channels<'a> {
    pub along: &'a [f64],
    pub lengths: &'a [f64],
    pub tracks: &'a [[usize; 2]],
}

impl Channels<'_> {
    /// The place of a track next to the boxes before the channel (0) or after it (1).
    fn track(&self, channel: usize, side: usize, track: usize) -> f64 {
        let by = FIRST_TRACK + track as f64 * pitch(self.tracks[channel][side]);
        if side == 0 {
            self.along[channel] + self.lengths[channel] + by
        } else {
            self.along[channel + 1] - by
        }
    }
}

impl Route {
    /// The parts of the line. Together they are the whole line; where a part ends on another one,
    /// both have the same turns.
    pub fn parts(
        &self,
        reference: &Reference,
        nodes: &[Node],
        channels: &Channels<'_>,
    ) -> Vec<Part> {
        let side = reference.near();
        // Along a track from one place to another one, with a turn at both.
        let turn = |bends: &mut Vec<Bend>, (run, along): (&Run, f64), places: [f64; 2]| {
            if (places[0] - places[1]).abs() >= SAME {
                bends.extend(places.map(|across| Bend {
                    along,
                    across,
                    radius: run.radius(across),
                }));
            }
        };
        let enter = |index: usize| {
            let entry = reference.to[index];
            let node = &nodes[entry.node];
            let start = channels.along[node.depth];
            Bend {
                along: match reference.side {
                    End::Start => start + entry.inset,
                    End::Finish => start + node.length - entry.inset,
                },
                across: self.entries[index],
                radius: 0.0,
            }
        };
        let middle = self.entries.len() / 2;
        let first = &self.steps[0];

        // The alias with the longest way comes first: its part has every step. Another one ends on
        // it where both pass the same channel.
        let distance = |alias: usize| {
            let near = match self.joins[alias] {
                None => self.entries[middle],
                Some(step) => self.steps[step].cross,
            };
            (self.leaves[alias] - near).abs()
        };
        let mut order: Vec<usize> = (0..self.leaves.len()).collect();
        order.sort_by(|&a, &b| {
            let steps = self.joins[b].cmp(&self.joins[a]);
            steps.then_with(|| distance(b).total_cmp(&distance(a)))
        });
        let mut parts = Vec::with_capacity(order.len() + self.entries.len() - 1);
        for (index, &alias) in order.iter().enumerate() {
            let mut bends = Vec::new();
            let mut place = self.leaves[alias];
            let mut is_whole = true;
            for step in (0..self.joins[alias].map_or(0, |last| last + 1)).rev() {
                let of = &self.steps[step];
                turn(
                    &mut bends,
                    of.track(false, side, channels),
                    [place, of.cross],
                );
                if index > 0 {
                    bends.push(Bend {
                        along: of.track(true, side, channels).1,
                        across: of.cross,
                        radius: 0.0,
                    });
                    is_whole = false;
                    break;
                }
                place = match step.checked_sub(1) {
                    Some(next) => self.steps[next].passage,
                    None => self.entries[middle],
                };
                turn(
                    &mut bends,
                    of.track(true, side, channels),
                    [of.cross, place],
                );
            }
            if self.joins[alias].is_none() {
                turn(
                    &mut bends,
                    first.track(true, side, channels),
                    [place, self.entries[middle]],
                );
            }
            if is_whole {
                bends.push(enter(middle));
            }
            parts.push(Part {
                from: Some(alias),
                bends,
            });
        }
        // The other boxes of the value: from the place where the first alias reaches the last track.
        let alias = order[0];
        for index in (0..self.entries.len()).filter(|index| *index != middle) {
            let mut bends = Vec::new();
            let (from, place) = if self.joins[alias].is_some() {
                bends.push(Bend {
                    along: first.track(false, side, channels).1,
                    across: first.cross,
                    radius: 0.0,
                });
                (None, first.cross)
            } else {
                (Some(alias), self.leaves[alias])
            };
            turn(
                &mut bends,
                first.track(true, side, channels),
                [place, self.entries[index]],
            );
            bends.push(enter(index));
            parts.push(Part { from, bends });
        }
        parts
    }
}
