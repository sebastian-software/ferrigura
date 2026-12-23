//! The order of the routing slots in the default rendering (`docs/diagrams/flowchart.md#routing-slots`).
//!
//! Between two layers, ELK's orthogonal router runs the segments across the layer direction
//! (horizontal in a top-down drawing) in slots, one above the other, so that none overlaps another
//! and few cross. It counts crossings per pair of segments and knows nothing of the merged edges
//! that run on one line ([`super::merge`]): a crossing beside the fork of a shared line weighs no
//! more to it than one on a free stretch. This step runs on the finished routes, before the members
//! of a merged group are cut back to the line they join, and swaps the slots of two such segments,
//! with the segments in either slot that would come too close to them, where that lowers the cost
//! of the drawing:
//!
//! - each crossing counts once: a distinct point where a segment along the layer direction crosses
//!   one across it, so that a crossing of a shared line counts once;
//! - a crossing beside a fork or a join of a merged group, within [`NEAR`] of the stretch of the
//!   shared line where the leaving line turns off it, weighs [`NEAR_WEIGHT`] crossings more.
//!
//! A swap is taken only where it lowers this cost and adds no crossing, so no drawing gains one; a
//! swap that only shortens the lines is not taken. Only the coordinate of the moved segments
//! changes, to the other slot: the segments that lead into them grow or shrink inside the channel,
//! and the nodes, the ends of every edge and the drawing's size stay. A swap is refused where a
//! moved segment would pass a node, a subgraph's border or a label it did not pass before, come
//! within [`GAP`] of another line, or leave a segment leading into it shorter than it was and than
//! the room of a turn. The passes, the candidates of a pass, the slots a segment may swap with and
//! the pairs of segments the step looks at are bounded, the last in step with the size of the
//! drawing, so the step costs little on any input.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::merge::Group;
use crate::style::TURN_ROOM;
use crate::unified::data::LayoutData;
use crate::unified::geom::Point;

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// How close to the corner of a fork or a join a crossing counts as beside it.
const NEAR: f64 = 14.0;

/// How many crossings more a crossing beside a fork or a join weighs.
const NEAR_WEIGHT: usize = 2;

/// The distance a moved segment keeps from every other line: ELK's spacing between edges.
const GAP: f64 = 10.0;

/// The most passes over a drawing; each takes every improving swap it finds.
const MAX_PASSES: usize = 6;

/// The most swaps a pass tries.
const MAX_CANDIDATES: usize = 4096;

/// The most slots below a segment, among the segments that overlap it, that it may swap with.
const MAX_REACH: usize = 2;

/// The most pairs of segments the step looks at in one drawing, which bounds its time.
const MAX_WORK: usize = 1_500_000;

/// The pairs of segments the step may look at for each segment of a drawing, which keeps its
/// time in step with the rest of the rendering.
const WORK_PER_SEGMENT: usize = 600;

/// The most units a swap moves.
const MAX_CLUSTER: usize = 24;

/// Swaps routing slots where that makes the drawing better (see the module documentation).
/// `groups` are the merged groups of the layout data's edges. Returns the number of swaps made.
pub(crate) fn reorder(data: &mut LayoutData, groups: &[Group]) -> usize {
    let across = matches!(data.direction.as_str(), "LR" | "RL");
    let mut model = Model::of(data, groups, across);
    let swaps = model.improve();
    if swaps > 0 {
        for (edge, line) in data.edges.iter_mut().zip(&model.lines) {
            edge.points = line.iter().map(|&p| model.out(p)).collect();
        }
    }
    swaps
}

/// An axis-aligned rectangle: `x0 <= x1`, `y0 <= y1`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Rect {
    fn overlaps(&self, other: &Self) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    /// Where `y` lies against the rectangle's rows: above, among them or below.
    fn side(&self, y: f64) -> i8 {
        if y < self.y0 {
            -1
        } else if y > self.y1 {
            1
        } else {
            0
        }
    }
}

/// A segment along the layer direction that may move: `line`'s points `at` and `at + 1`, with
/// a segment across it before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Piece {
    line: usize,
    at: usize,
}

/// Segments in one slot that touch one another, which move together.
#[derive(Debug, Clone)]
struct Unit {
    pieces: Vec<Piece>,
}

/// The corner of a fork or a join: from where the leaving line's rounding starts on the shared
/// line to where the lines part.
#[derive(Debug, Clone, Copy)]
struct Fork {
    group: usize,
    from: Point,
    to: Point,
}

/// The routes in the step's frame, where the slots run along x: a drawing across (`LR`, `RL`)
/// has its coordinates swapped.
struct Model {
    across: bool,
    lines: Vec<Vec<Point>>,
    /// The merged groups each line belongs to.
    groups_of: Vec<Vec<usize>>,
    groups: Vec<Group>,
    /// The boxes a moved segment must not newly pass: nodes, subgraphs, edge labels.
    boxes: Vec<Rect>,
    forks: Vec<Vec<Fork>>,
    /// The pairs of segments looked at so far, which `budget` bounds.
    work: usize,
    /// The most pairs of segments to look at: [`WORK_PER_SEGMENT`] for each segment of the
    /// drawing, [`MAX_WORK`] at most.
    budget: usize,
    /// The segments by cells of the drawing.
    index: Index,
}

/// What a region of the drawing holds that the cost and the checks read.
#[derive(Debug, Default, PartialEq)]
struct Census {
    crossings: Vec<(i64, i64)>,
    near: Vec<(i64, i64)>,
    /// Pairs of segments of different lines closer than [`GAP`] that do not cross.
    tight: Vec<(usize, usize, usize, usize)>,
}

impl Model {
    fn of(data: &LayoutData, groups: &[Group], across: bool) -> Self {
        let flip = |p: Point| if across { Point::new(p.y, p.x) } else { p };
        let rect = |cx: f64, cy: f64, w: f64, h: f64| {
            let (a, b) = (
                flip(Point::new(cx - w / 2.0, cy - h / 2.0)),
                flip(Point::new(cx + w / 2.0, cy + h / 2.0)),
            );
            Rect {
                x0: a.x.min(b.x),
                y0: a.y.min(b.y),
                x1: a.x.max(b.x),
                y1: a.y.max(b.y),
            }
        };
        let lines: Vec<Vec<Point>> = data
            .edges
            .iter()
            .map(|edge| edge.points.iter().map(|&p| flip(p)).collect())
            .collect();
        let mut groups_of = vec![Vec::new(); lines.len()];
        for (at, group) in groups.iter().enumerate() {
            for &edge in &group.edges {
                groups_of[edge].push(at);
            }
        }
        let mut boxes: Vec<Rect> = data
            .nodes
            .iter()
            .filter_map(|node| Some(rect(node.x?, node.y?, node.width?, node.height?)))
            .collect();
        boxes.extend(
            data.edges
                .iter()
                .filter(|edge| !edge.label.trim().is_empty())
                .filter_map(|edge| Some(rect(edge.x?, edge.y?, edge.width?, edge.height?))),
        );
        let mut model = Self {
            across,
            lines,
            groups_of,
            groups: groups.to_vec(),
            boxes,
            forks: Vec::new(),
            work: 0,
            budget: 0,
            index: Index::default(),
        };
        let segments: usize = model
            .lines
            .iter()
            .map(|line| line.len().saturating_sub(1))
            .sum();
        model.budget = segments.saturating_mul(WORK_PER_SEGMENT).min(MAX_WORK);
        model.forks = (0..groups.len())
            .map(|group| model.forks_of(group))
            .collect();
        model
    }

    /// A point of the step's frame in the drawing's.
    fn out(&self, p: Point) -> Point {
        if self.across { Point::new(p.y, p.x) } else { p }
    }

    /// Runs passes until one finds nothing better or the passes run out.
    fn improve(&mut self) -> usize {
        let mut swaps = 0;
        // After the first pass, only where the pass before swapped can a swap have become better.
        let mut changed: Option<Vec<Rect>> = None;
        for _ in 0..MAX_PASSES {
            let units = self.units();
            let mut rows = Rows::of(self, &units);
            self.index = Index::of(&self.lines);
            let mut tried: HashSet<Vec<usize>> = HashSet::new();
            let mut made = 0;
            let mut regions = Vec::new();
            for (a, b) in self.candidates(&units) {
                let Some(cluster) = rows.cluster(a, b) else {
                    continue;
                };
                let mut signature: Vec<usize> =
                    cluster.0.iter().chain(&cluster.1).copied().collect();
                signature.sort_unstable();
                if !tried.insert(signature) {
                    continue;
                }
                let region = rows.region(&cluster);
                if changed
                    .as_ref()
                    .is_some_and(|changed| !changed.iter().any(|rect| rect.overlaps(&region)))
                {
                    continue;
                }
                if self.work > self.budget {
                    return swaps + made;
                }
                if self.try_swap(&units, &cluster) {
                    made += 1;
                    regions.push(rows.region(&cluster));
                    rows.swap(&cluster);
                    for &unit in cluster.0.iter().chain(&cluster.1) {
                        for piece in &units[unit].pieces {
                            for at in piece.at - 1..=piece.at + 1 {
                                self.index.add(&self.lines, piece.line, at);
                            }
                        }
                    }
                }
            }
            swaps += made;
            if made == 0 {
                break;
            }
            changed = Some(regions);
        }
        swaps
    }

    fn point(&self, piece: Piece, offset: usize) -> Point {
        self.lines[piece.line][piece.at + offset]
    }

    /// The slot of a unit: the coordinate of its first piece.
    fn slot(&self, unit: &Unit) -> f64 {
        self.point(unit.pieces[0], 0).y
    }

    /// The extent of a unit along its slot.
    fn span(&self, unit: &Unit) -> (f64, f64) {
        unit.pieces
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &piece| {
                let (a, b) = (self.point(piece, 0).x, self.point(piece, 1).x);
                (lo.min(a.min(b)), hi.max(a.max(b)))
            })
    }

    /// The segments along the layer direction, joined into units where they touch in one slot. A
    /// unit moves only where each of its segments has a segment across it at both ends, inside
    /// its route.
    fn units(&self) -> Vec<Unit> {
        // (slot, from, to, piece, movable)
        let mut runs: Vec<(f64, f64, f64, Piece, bool)> = Vec::new();
        for (line, points) in self.lines.iter().enumerate() {
            for at in 0..points.len().saturating_sub(1) {
                let (a, b) = (points[at], points[at + 1]);
                if !along(a, b) {
                    continue;
                }
                let movable = at >= 1
                    && at + 2 < points.len()
                    && across(points[at - 1], a)
                    && across(b, points[at + 2]);
                runs.push((a.y, a.x.min(b.x), a.x.max(b.x), Piece { line, at }, movable));
            }
        }
        runs.sort_by(|p, q| {
            p.0.total_cmp(&q.0)
                .then(p.1.total_cmp(&q.1))
                .then(p.3.line.cmp(&q.3.line))
                .then(p.3.at.cmp(&q.3.at))
        });
        let mut units = Vec::new();
        let mut at = 0;
        while at < runs.len() {
            let (slot, _, mut reach, first, mut movable) = runs[at];
            let mut pieces = vec![first];
            let mut next = at + 1;
            while next < runs.len()
                && (runs[next].0 - slot).abs() <= EPSILON
                && runs[next].1 <= reach + EPSILON
            {
                reach = reach.max(runs[next].2);
                movable &= runs[next].4;
                pieces.push(runs[next].3);
                next += 1;
            }
            if movable {
                units.push(Unit { pieces });
            }
            at = next;
        }
        units
    }

    /// The coordinates a unit may take: open between the far ends of the segments that lead into
    /// it, each kept at least as long as it is or as the room of a turn.
    fn room(&self, unit: &Unit) -> (f64, f64) {
        let slot = self.slot(unit);
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        for &piece in &unit.pieces {
            for far in [
                self.lines[piece.line][piece.at - 1].y,
                self.point(piece, 2).y,
            ] {
                let keep = (far - slot).abs().min(TURN_ROOM);
                if far < slot {
                    lo = lo.max(far + keep);
                } else {
                    hi = hi.min(far - keep);
                }
            }
        }
        (lo, hi)
    }

    /// The pairs of units that may swap: in one channel, overlapping along it, each within the
    /// other's room, the nearest few slots of each unit first.
    fn candidates(&self, units: &[Unit]) -> Vec<(usize, usize)> {
        let slots: Vec<f64> = units.iter().map(|unit| self.slot(unit)).collect();
        let mut order: Vec<usize> = (0..units.len()).collect();
        order.sort_by(|&a, &b| slots[a].total_cmp(&slots[b]).then(a.cmp(&b)));
        let spans: Vec<(f64, f64)> = units.iter().map(|unit| self.span(unit)).collect();
        let rooms: Vec<(f64, f64)> = units.iter().map(|unit| self.room(unit)).collect();
        let mut pairs = Vec::new();
        for (rank, &a) in order.iter().enumerate() {
            let (slot, (lo, hi)) = (slots[a], spans[a]);
            let mut levels = 0;
            let mut last = slot;
            for &b in &order[rank + 1..] {
                let other = slots[b];
                if other > rooms[a].1 {
                    break;
                }
                if other - slot <= EPSILON
                    || spans[b].0 >= hi - EPSILON
                    || spans[b].1 <= lo + EPSILON
                {
                    continue;
                }
                // The slots of the units that overlap this one, nearest first.
                if other - last > EPSILON {
                    levels += 1;
                    last = other;
                }
                if levels > MAX_REACH {
                    break;
                }
                if slot < rooms[b].0 {
                    continue;
                }
                pairs.push((a, b));
                if pairs.len() == MAX_CANDIDATES {
                    return pairs;
                }
            }
        }
        pairs
    }

    /// Sets every piece of a unit to the slot `y`.
    fn put(&mut self, unit: &Unit, y: f64) {
        for &piece in &unit.pieces {
            self.lines[piece.line][piece.at].y = y;
            self.lines[piece.line][piece.at + 1].y = y;
        }
    }

    /// Swaps the slots of a cluster's two rows where that lowers the cost and passes the checks.
    fn try_swap(&mut self, units: &[Unit], (upper, lower): &(Vec<usize>, Vec<usize>)) -> bool {
        let (y0, y1) = (self.slot(&units[upper[0]]), self.slot(&units[lower[0]]));
        let fits = |model: &Self, unit: usize, y: f64| {
            let (lo, hi) = model.room(&units[unit]);
            y > lo - EPSILON && y < hi + EPSILON
        };
        if !upper.iter().all(|&unit| fits(self, unit, y1))
            || !lower.iter().all(|&unit| fits(self, unit, y0))
        {
            return false;
        }
        let moved: Vec<&Unit> = upper
            .iter()
            .chain(lower)
            .map(|&unit| &units[unit])
            .collect();
        let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
        for unit in &moved {
            let (lo, hi) = self.span(unit);
            x0 = x0.min(lo);
            x1 = x1.max(hi);
        }
        let pad = TURN_ROOM + NEAR + GAP;
        let region = Rect {
            x0: x0 - pad,
            y0: y0 - pad,
            x1: x1 + pad,
            y1: y1 + pad,
        };
        let mut moving: Vec<(usize, usize)> = moved
            .iter()
            .flat_map(|unit| &unit.pieces)
            .flat_map(|piece| (piece.at - 1..=piece.at + 1).map(|at| (piece.line, at)))
            .collect();
        moving.sort_unstable();
        moving.dedup();
        let mut touched: Vec<usize> = moved
            .iter()
            .flat_map(|unit| &unit.pieces)
            .flat_map(|piece| self.groups_of[piece.line].iter().copied())
            .collect();
        touched.sort_unstable();
        touched.dedup();
        let forked = self
            .forks
            .iter()
            .flatten()
            .any(|fork| bounds(&[fork.from, fork.to]).overlaps(&grow(&region, NEAR)));
        let mut zones = self.zones(&touched);
        // Only the moving segments change the crossings, and only between the two slots: counted
        // there alone, they turn most swaps down before the forks and the spacing are looked at.
        let band = self.gather(&Rect {
            y0: y0 - EPSILON,
            y1: y1 + EPSILON,
            ..region
        });
        let first = self.census(&band, &moving, &[], false);
        let swap = |model: &mut Self, back: bool| {
            let (to_upper, to_lower) = if back { (y0, y1) } else { (y1, y0) };
            for &unit in upper {
                model.put(&units[unit], to_upper);
            }
            for &unit in lower {
                model.put(&units[unit], to_lower);
            }
        };
        swap(self, false);
        let second = self.census(&band, &moving, &[], false);
        let hopeless = match second.crossings.len().cmp(&first.crossings.len()) {
            Ordering::Greater => true,
            Ordering::Equal => !forked,
            Ordering::Less => false,
        };
        if hopeless || self.blocked(&moved, y0, y1) {
            swap(self, true);
            return false;
        }
        let refs = self.gather(&region);
        let kept: Vec<(usize, Vec<Fork>)> = touched
            .iter()
            .map(|&group| (group, self.forks_of(group)))
            .collect();
        let saved: Vec<(usize, Vec<Fork>)> = kept
            .into_iter()
            .map(|(group, forks)| (group, std::mem::replace(&mut self.forks[group], forks)))
            .collect();
        zones.extend(self.zones(&touched));
        zones.sort_by(|a, b| {
            a.x0.total_cmp(&b.x0)
                .then(a.y0.total_cmp(&b.y0))
                .then(a.x1.total_cmp(&b.x1))
                .then(a.y1.total_cmp(&b.y1))
        });
        zones.dedup();
        let after = self.census(&refs, &moving, &zones, true);
        // The census before the swap reads the geometry and the forks before it.
        swap(self, true);
        let swapped: Vec<(usize, Vec<Fork>)> = saved
            .into_iter()
            .map(|(group, forks)| (group, std::mem::replace(&mut self.forks[group], forks)))
            .collect();
        let before = self.census(&refs, &moving, &zones, true);
        let cost = |census: &Census| census.crossings.len() + NEAR_WEIGHT * census.near.len();
        let better =
            after.crossings.len() <= before.crossings.len() && cost(&after) < cost(&before);
        if !better
            || !after
                .tight
                .iter()
                .all(|pair| before.tight.binary_search(pair).is_ok())
        {
            return false;
        }
        swap(self, false);
        for (group, forks) in swapped {
            self.forks[group] = forks;
        }
        true
    }

    /// The neighborhoods of the forks of `groups`, within which a crossing lies beside one.
    fn zones(&self, groups: &[usize]) -> Vec<Rect> {
        groups
            .iter()
            .flat_map(|&group| &self.forks[group])
            .map(|fork| grow(&bounds(&[fork.from, fork.to]), NEAR))
            .collect()
    }

    /// Whether a box stands between the slots `y0` and `y1` of a moved unit: one it would pass
    /// on the other side, or start or stop running through.
    fn blocked(&self, moved: &[&Unit], y0: f64, y1: f64) -> bool {
        moved.iter().any(|unit| {
            let (lo, hi) = self.span(unit);
            self.boxes.iter().any(|rect| {
                rect.x0 <= hi + EPSILON
                    && lo - EPSILON <= rect.x1
                    && rect.y0 <= y1
                    && y0 <= rect.y1
                    && rect.side(y0) != rect.side(y1)
            })
        })
    }

    /// What a swap can change in `region`: the crossings and the tight pairs of the `moving`
    /// segments, and the crossings in the `zones` around the forks that move, each marked where
    /// it lies beside a fork.
    fn census(
        &mut self,
        refs: &[(usize, usize)],
        moving: &[(usize, usize)],
        zones: &[Rect],
        full: bool,
    ) -> Census {
        let segments: Vec<(usize, usize, Point, Point)> = refs
            .iter()
            .map(|&(line, at)| (line, at, self.lines[line][at], self.lines[line][at + 1]))
            .collect();
        let region = refs.iter().fold(
            Rect {
                x0: f64::INFINITY,
                y0: f64::INFINITY,
                x1: f64::NEG_INFINITY,
                y1: f64::NEG_INFINITY,
            },
            |r, &(line, at)| {
                let b = bounds(&[self.lines[line][at], self.lines[line][at + 1]]);
                Rect {
                    x0: r.x0.min(b.x0),
                    y0: r.y0.min(b.y0),
                    x1: r.x1.max(b.x1),
                    y1: r.y1.max(b.y1),
                }
            },
        );
        let forks: Vec<&Fork> = self
            .forks
            .iter()
            .flatten()
            .filter(|fork| full && bounds(&[fork.from, fork.to]).overlaps(&grow(&region, NEAR)))
            .collect();
        let mut census = Census::default();
        let count = |census: &mut Census,
                     s: &(usize, usize, Point, Point),
                     t: &(usize, usize, Point, Point),
                     tight: bool| {
            let (&(line_a, at_a, a0, a1), &(line_b, at_b, b0, b1)) = (s, t);
            if line_a == line_b {
                return;
            }
            if let Some(p) = crossing(a0, a1, b0, b1) {
                let point = (key(p.x), key(p.y));
                census.crossings.push(point);
                let beside = forks.iter().any(|fork| {
                    p.x > fork.from.x.min(fork.to.x) - NEAR
                        && p.x < fork.from.x.max(fork.to.x) + NEAR
                        && p.y > fork.from.y.min(fork.to.y) - NEAR
                        && p.y < fork.from.y.max(fork.to.y) + NEAR
                        && distance_to(p, fork.from, fork.to) < NEAR
                        && !(self.groups_of[line_a].contains(&fork.group)
                            && self.groups_of[line_b].contains(&fork.group))
                });
                if beside {
                    census.near.push(point);
                }
            } else if tight
                && full
                && !self.related(line_a, line_b)
                && !crosses(a0, a1, b0, b1)
                && gap(a0, a1, b0, b1) < GAP - EPSILON
            {
                let pair = if (line_a, at_a) < (line_b, at_b) {
                    (line_a, at_a, line_b, at_b)
                } else {
                    (line_b, at_b, line_a, at_a)
                };
                census.tight.push(pair);
            }
        };
        let (movers, rest): (Vec<_>, Vec<_>) = segments
            .into_iter()
            .partition(|(line, at, _, _)| moving.binary_search(&(*line, *at)).is_ok());
        let boxed = |segment: &(usize, usize, Point, Point)| bounds(&[segment.2, segment.3]);
        let rest_boxes: Vec<Rect> = rest.iter().map(boxed).collect();
        let mut work = movers.len() * (movers.len() + rest.len());
        for (i, s) in movers.iter().enumerate() {
            let near = grow(&boxed(s), GAP);
            for t in &movers[i + 1..] {
                count(&mut census, s, t, true);
            }
            for (t, bound) in rest.iter().zip(&rest_boxes) {
                if bound.overlaps(&near) {
                    count(&mut census, s, t, true);
                }
            }
        }
        for zone in zones {
            let inside: Vec<&(usize, usize, Point, Point)> = rest
                .iter()
                .zip(&rest_boxes)
                .filter(|(_, bound)| bound.overlaps(zone))
                .map(|(segment, _)| segment)
                .collect();
            work += rest.len() + inside.len() * inside.len();
            for (i, s) in inside.iter().enumerate() {
                for t in &inside[i + 1..] {
                    count(&mut census, s, t, false);
                }
            }
        }
        self.work += work;
        for list in [&mut census.crossings, &mut census.near] {
            list.sort_unstable();
            list.dedup();
        }
        census.tight.sort_unstable();
        census.tight.dedup();
        census
    }

    /// The segments that lie in `region`, at least in part: those a swap there can meet.
    fn gather(&mut self, region: &Rect) -> Vec<(usize, usize)> {
        let (refs, scanned) = self.index.gather(&self.lines, region);
        self.work += scanned;
        refs
    }

    /// Whether two lines belong to one merged group.
    fn related(&self, a: usize, b: usize) -> bool {
        self.groups_of[a]
            .iter()
            .any(|group| self.groups_of[b].contains(group))
    }

    /// The forks or joins of a group: for each two members, where their routes part, from the
    /// shared end.
    fn forks_of(&self, group: usize) -> Vec<Fork> {
        let Group {
            edges, incoming, ..
        } = &self.groups[group];
        let routes: Vec<Vec<Point>> = edges
            .iter()
            .map(|&edge| {
                let line = &self.lines[edge];
                let points: Vec<Point> = if *incoming {
                    line.iter().rev().copied().collect()
                } else {
                    line.clone()
                };
                simplify(&points)
            })
            .collect();
        // In the routes' order by their points, where two routes part is where two neighbors
        // do, as the branches of a tree are.
        let mut routes = routes;
        routes.sort_by_cached_key(|route| {
            route
                .iter()
                .map(|p| (key(p.x), key(p.y)))
                .collect::<Vec<_>>()
        });
        let mut forks: Vec<Fork> = Vec::new();
        for pair in routes.windows(2) {
            if let Some((from, to)) = parting(&pair[0], &pair[1])
                && !forks.iter().any(|fork| {
                    distance(fork.from, from) <= EPSILON && distance(fork.to, to) <= EPSILON
                })
            {
                forks.push(Fork { group, from, to });
            }
        }
        forks
    }
}

/// Where two routes from one shared end part: the corner from where the leaving route's rounding
/// starts on the shared line ([`TURN_ROOM`] back along it) to the point where they part. `None`
/// where they do not start together or one runs on the other to its end.
fn parting(p: &[Point], q: &[Point]) -> Option<(Point, Point)> {
    if p.len() < 2 || q.len() < 2 || distance(p[0], q[0]) > EPSILON {
        return None;
    }
    let mut k = 1;
    while k < p.len() && k < q.len() && distance(p[k], q[k]) <= EPSILON {
        k += 1;
    }
    if k == p.len() || k == q.len() {
        return None;
    }
    let corner = p[k - 1];
    let (dp, dq) = (direction(corner, p[k]), direction(corner, q[k]));
    let (to, before) = if dp.x.mul_add(dq.x, dp.y * dq.y) > 0.999 {
        let nearer = if distance(corner, p[k]) <= distance(corner, q[k]) {
            p[k]
        } else {
            q[k]
        };
        (nearer, Some(corner))
    } else {
        (corner, k.checked_sub(2).map(|at| p[at]))
    };
    let from = before.map_or(to, |before| {
        let back = direction(to, before);
        let reach = TURN_ROOM.min(distance(to, before));
        Point::new(back.x.mul_add(reach, to.x), back.y.mul_add(reach, to.y))
    });
    Some((from, to))
}

/// A route without repeated points and without points inside a straight run.
fn simplify(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_some_and(|last| distance(*last, p) <= EPSILON) {
            continue;
        }
        if let [.., a, b] = out.as_slice() {
            let cross = (b.x - a.x).mul_add(p.y - b.y, -((b.y - a.y) * (p.x - b.x)));
            let ahead = (b.x - a.x).mul_add(p.x - b.x, (b.y - a.y) * (p.y - b.y));
            if cross.abs() <= 1e-6 && ahead > 0.0 {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// Whether a segment runs along the slots (horizontal in the step's frame).
fn along(a: Point, b: Point) -> bool {
    (a.y - b.y).abs() < EPSILON && (a.x - b.x).abs() >= EPSILON
}

/// Whether a segment runs across the slots.
fn across(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < EPSILON && (a.y - b.y).abs() >= EPSILON
}

/// The point where a segment along the slots crosses one across them, both in their interiors
/// and a unit clear of their ends, as the route metrics count it.
fn crossing(a0: Point, a1: Point, b0: Point, b1: Point) -> Option<Point> {
    let (h0, h1, v0, v1) = if along(a0, a1) && across(b0, b1) {
        (a0, a1, b0, b1)
    } else if across(a0, a1) && along(b0, b1) {
        (b0, b1, a0, a1)
    } else {
        return None;
    };
    let (x, y) = (v0.x, h0.y);
    (x > h0.x.min(h1.x) + 1.0
        && x < h0.x.max(h1.x) - 1.0
        && y > v0.y.min(v1.y) + 1.0
        && y < v0.y.max(v1.y) - 1.0)
        .then_some(Point::new(x, y))
}

/// Whether two segments cross properly, each through the other's interior.
fn crosses(a0: Point, a1: Point, b0: Point, b1: Point) -> bool {
    let turn =
        |p: Point, q: Point, r: Point| (q.x - p.x).mul_add(r.y - p.y, -((q.y - p.y) * (r.x - p.x)));
    let (d1, d2) = (turn(b0, b1, a0), turn(b0, b1, a1));
    let (d3, d4) = (turn(a0, a1, b0), turn(a0, a1, b1));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// The distance between two segments that do not cross.
fn gap(a0: Point, a1: Point, b0: Point, b1: Point) -> f64 {
    distance_to(a0, b0, b1)
        .min(distance_to(a1, b0, b1))
        .min(distance_to(b0, a0, a1))
        .min(distance_to(b1, a0, a1))
}

/// The distance from `p` to the segment from `a` to `b`.
fn distance_to(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx.mul_add(dx, dy * dy);
    if length <= f64::EPSILON {
        return distance(p, a);
    }
    let t = ((p.x - a.x).mul_add(dx, (p.y - a.y) * dy) / length).clamp(0.0, 1.0);
    distance(p, Point::new(t.mul_add(dx, a.x), t.mul_add(dy, a.y)))
}

/// The distance between two points.
fn distance(a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    dx.mul_add(dx, dy * dy).sqrt()
}

/// The unit vector from `a` toward `b`.
fn direction(a: Point, b: Point) -> Point {
    let length = distance(a, b);
    if length <= f64::EPSILON {
        return Point::new(0.0, 0.0);
    }
    Point::new((b.x - a.x) / length, (b.y - a.y) / length)
}

fn bounds(points: &[Point]) -> Rect {
    points.iter().fold(
        Rect {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        },
        |r, p| Rect {
            x0: r.x0.min(p.x),
            y0: r.y0.min(p.y),
            x1: r.x1.max(p.x),
            y1: r.y1.max(p.y),
        },
    )
}

fn grow(rect: &Rect, by: f64) -> Rect {
    Rect {
        x0: rect.x0 - by,
        y0: rect.y0 - by,
        x1: rect.x1 + by,
        y1: rect.y1 + by,
    }
}

/// A coordinate as a key: tenths of a unit.
fn key(value: f64) -> i64 {
    (value * 10.0).round() as i64
}

/// The units by slot, with their extent along it, as a pass swaps them.
struct Rows {
    slots: Vec<f64>,
    spans: Vec<(f64, f64)>,
    rows: HashMap<i64, Vec<usize>>,
}

impl Rows {
    fn of(model: &Model, units: &[Unit]) -> Self {
        let slots: Vec<f64> = units.iter().map(|unit| model.slot(unit)).collect();
        let spans = units.iter().map(|unit| model.span(unit)).collect();
        let mut rows: HashMap<i64, Vec<usize>> = HashMap::new();
        for (unit, &slot) in slots.iter().enumerate() {
            rows.entry(key(slot)).or_default().push(unit);
        }
        Self { slots, spans, rows }
    }

    /// The units that swap together with `a` and `b`: every unit in the slot of either that comes
    /// within [`GAP`] of a unit moving into that slot, and so on. `None` where the two share a slot
    /// or the cluster grows past [`MAX_CLUSTER`].
    fn cluster(&self, a: usize, b: usize) -> Option<(Vec<usize>, Vec<usize>)> {
        let (ya, yb) = (self.slots[a], self.slots[b]);
        if (ya - yb).abs() <= EPSILON {
            return None;
        }
        let (mut upper, mut lower) = if ya < yb {
            (vec![a], vec![b])
        } else {
            (vec![b], vec![a])
        };
        let empty = Vec::new();
        let row0 = self.rows.get(&key(ya.min(yb))).unwrap_or(&empty);
        let row1 = self.rows.get(&key(ya.max(yb))).unwrap_or(&empty);
        let close = |unit: usize, others: &[usize]| {
            let (lo, hi) = self.spans[unit];
            others.iter().any(|&other| {
                let (l, h) = self.spans[other];
                lo < h + GAP && l < hi + GAP
            })
        };
        loop {
            let mut grew = false;
            for &unit in row0 {
                if !upper.contains(&unit) && close(unit, &lower) {
                    upper.push(unit);
                    grew = true;
                }
            }
            for &unit in row1 {
                if !lower.contains(&unit) && close(unit, &upper) {
                    lower.push(unit);
                    grew = true;
                }
            }
            if upper.len() + lower.len() > MAX_CLUSTER {
                return None;
            }
            if !grew {
                return Some((upper, lower));
            }
        }
    }

    /// The part of the drawing a swap of a cluster's rows can change: its extent, with the room
    /// of a turn, a fork's neighborhood and the gap around it.
    fn region(&self, (upper, lower): &(Vec<usize>, Vec<usize>)) -> Rect {
        let pad = TURN_ROOM + NEAR + GAP;
        let (y0, y1) = (self.slots[upper[0]], self.slots[lower[0]]);
        let (x0, x1) = upper
            .iter()
            .chain(lower)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &unit| {
                (lo.min(self.spans[unit].0), hi.max(self.spans[unit].1))
            });
        Rect {
            x0: x0 - pad,
            y0: y0.min(y1) - pad,
            x1: x1 + pad,
            y1: y0.max(y1) + pad,
        }
    }

    /// Records a swap of a cluster's rows.
    fn swap(&mut self, (upper, lower): &(Vec<usize>, Vec<usize>)) {
        let (y0, y1) = (self.slots[upper[0]], self.slots[lower[0]]);
        for (moved, to) in [(upper, y1), (lower, y0)] {
            for &unit in moved {
                self.rows
                    .entry(key(self.slots[unit]))
                    .or_default()
                    .retain(|&other| other != unit);
            }
            for &unit in moved {
                self.slots[unit] = to;
                self.rows.entry(key(to)).or_default().push(unit);
            }
        }
    }
}

/// The segments of the routes by cells of the drawing, so that a swap looks only at its region:
/// a segment is listed in every cell it reaches. Entries are only added, so a cell may list a
/// segment that has moved away; the reader checks where it is.
#[derive(Default)]
struct Index {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    columns: usize,
    rows: usize,
    cells: Vec<Vec<(usize, usize)>>,
    /// Where each line's segments start in `seen`.
    first: Vec<usize>,
    /// The last search that found each segment, so that a search lists it once.
    seen: Vec<u32>,
    search: u32,
}

impl Index {
    /// The most cells along each axis.
    const SIDE: usize = 256;

    fn of(lines: &[Vec<Point>]) -> Self {
        let all = bounds(&lines.iter().flatten().copied().collect::<Vec<_>>());
        if !(all.x0.is_finite() && all.y0.is_finite() && all.x1.is_finite() && all.y1.is_finite()) {
            return Self::default();
        }
        let side = Self::SIDE as f64;
        let width = ((all.x1 - all.x0) / side).max(128.0);
        let height = ((all.y1 - all.y0) / side).max(32.0);
        let columns = (((all.x1 - all.x0) / width) as usize + 1).min(Self::SIDE);
        let rows = (((all.y1 - all.y0) / height) as usize + 1).min(Self::SIDE);
        let mut index = Self {
            left: all.x0,
            top: all.y0,
            width,
            height,
            columns,
            rows,
            cells: vec![Vec::new(); columns * rows],
            first: Vec::with_capacity(lines.len()),
            seen: Vec::new(),
            search: 0,
        };
        let mut total = 0;
        for line in lines {
            index.first.push(total);
            total += line.len().saturating_sub(1);
        }
        index.seen = vec![0; total];
        for (line, points) in lines.iter().enumerate() {
            for at in 0..points.len().saturating_sub(1) {
                index.add(lines, line, at);
            }
        }
        index
    }

    /// The cells a box reaches: columns and rows, first and last.
    fn reach(&self, rect: &Rect) -> (usize, usize, usize, usize) {
        let column =
            |x: f64| (((x - self.left) / self.width).max(0.0) as usize).min(self.columns - 1);
        let row = |y: f64| (((y - self.top) / self.height).max(0.0) as usize).min(self.rows - 1);
        (column(rect.x0), column(rect.x1), row(rect.y0), row(rect.y1))
    }

    /// Lists a segment where it stands now.
    fn add(&mut self, lines: &[Vec<Point>], line: usize, at: usize) {
        if self.cells.is_empty() {
            return;
        }
        let (c0, c1, r0, r1) = self.reach(&bounds(&[lines[line][at], lines[line][at + 1]]));
        for row in r0..=r1 {
            for column in c0..=c1 {
                self.cells[row * self.columns + column].push((line, at));
            }
        }
    }

    /// The segments that lie in `rect`, at least in part, each once, and how many entries the
    /// search read.
    fn gather(&mut self, lines: &[Vec<Point>], rect: &Rect) -> (Vec<(usize, usize)>, usize) {
        if self.cells.is_empty() {
            return (Vec::new(), 0);
        }
        self.search += 1;
        let (c0, c1, r0, r1) = self.reach(rect);
        let (mut found, mut scanned) = (Vec::new(), 0);
        for row in r0..=r1 {
            for column in c0..=c1 {
                let cell = &self.cells[row * self.columns + column];
                scanned += cell.len();
                for &(line, at) in cell {
                    let id = self.first[line] + at;
                    if self.seen[id] != self.search
                        && bounds(&[lines[line][at], lines[line][at + 1]]).overlaps(rect)
                    {
                        self.seen[id] = self.search;
                        found.push((line, at));
                    }
                }
            }
        }
        (found, scanned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unified::data::{Edge, Node};

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn edge(points: &[(f64, f64)]) -> Edge {
        Edge {
            points: points.iter().map(|&(x, y)| p(x, y)).collect(),
            ..Edge::default()
        }
    }

    fn data(direction: &str, lines: &[&[(f64, f64)]]) -> LayoutData {
        LayoutData {
            direction: direction.to_owned(),
            edges: lines.iter().map(|line| edge(line)).collect(),
            ..LayoutData::default()
        }
    }

    fn ys(data: &LayoutData, edge: usize) -> Vec<f64> {
        data.edges[edge].points.iter().map(|p| p.y).collect()
    }

    /// Two routes whose slots, swapped, cross no more: each crosses the other once as drawn.
    const A: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 40.0), (100.0, 40.0), (100.0, 100.0)];
    const B: &[(f64, f64)] = &[(50.0, 0.0), (50.0, 60.0), (150.0, 60.0), (150.0, 100.0)];

    #[test]
    fn a_swap_that_removes_crossings_is_taken() {
        let mut data = data("TB", &[A, B]);
        assert_eq!(reorder(&mut data, &[]), 1);
        assert_eq!(ys(&data, 0), [0.0, 60.0, 60.0, 100.0]);
        assert_eq!(ys(&data, 1), [0.0, 40.0, 40.0, 100.0]);
        // The ends stay.
        assert_eq!(data.edges[0].points[0], p(0.0, 0.0));
        assert_eq!(data.edges[1].points[3], p(150.0, 100.0));
        // Settled, the drawing stays as it is.
        assert_eq!(reorder(&mut data, &[]), 0);
    }

    #[test]
    fn a_drawing_across_swaps_in_its_own_frame() {
        let flip = |line: &[(f64, f64)]| line.iter().map(|&(x, y)| (y, x)).collect::<Vec<_>>();
        let (a, b) = (flip(A), flip(B));
        let mut data = data("LR", &[&a, &b]);
        assert_eq!(reorder(&mut data, &[]), 1);
        let xs: Vec<f64> = data.edges[0].points.iter().map(|p| p.x).collect();
        assert_eq!(xs, [0.0, 60.0, 60.0, 100.0]);
        assert_eq!(data.edges[0].points[1].y, 0.0);
    }

    #[test]
    fn a_node_between_the_slots_blocks_a_swap() {
        let mut data = data("TB", &[A, B]);
        data.nodes.push(Node {
            x: Some(75.0),
            y: Some(50.0),
            width: Some(6.0),
            height: Some(10.0),
            ..Node::default()
        });
        assert_eq!(reorder(&mut data, &[]), 0);
        assert_eq!(ys(&data, 0), [0.0, 40.0, 40.0, 100.0]);
    }

    #[test]
    fn an_edge_label_between_the_slots_blocks_a_swap() {
        let mut data = data("TB", &[A, B]);
        let labeled = Edge {
            label: "x".to_owned(),
            x: Some(75.0),
            y: Some(50.0),
            width: Some(6.0),
            height: Some(10.0),
            ..edge(&[(300.0, 0.0), (300.0, 100.0)])
        };
        data.edges.push(labeled);
        assert_eq!(reorder(&mut data, &[]), 0);
    }

    #[test]
    fn a_swap_that_brings_a_line_too_close_is_refused() {
        // After the swap, the first route's slot would run 6 from this line.
        let close: &[(f64, f64)] = &[(10.0, 66.0), (40.0, 66.0)];
        assert_eq!(reorder(&mut data("TB", &[A, B, close]), &[]), 0);
        // In any order of the edges.
        assert_eq!(reorder(&mut data("TB", &[close, A, B]), &[]), 0);
    }

    #[test]
    fn a_short_lead_keeps_a_segment_in_its_slot() {
        // The route leaves its slot 30 before its end: it may not move 20 toward it.
        let short = &[(0.0, 0.0), (0.0, 40.0), (100.0, 40.0), (100.0, 70.0)];
        let mut data = data("TB", &[short, B]);
        assert_eq!(reorder(&mut data, &[]), 0);
    }

    #[test]
    fn the_fork_of_a_shared_line_moves_clear_of_a_crossing() {
        let trunk: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 100.0)];
        let left: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 60.0), (-50.0, 60.0), (-50.0, 100.0)];
        let right: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 60.0), (50.0, 60.0), (50.0, 100.0)];
        let other: &[(f64, f64)] = &[(-30.0, 0.0), (-30.0, 40.0), (30.0, 40.0), (30.0, 100.0)];
        let mut data = data("TB", &[trunk, left, right, other]);
        let groups = [Group {
            node: "a".to_owned(),
            incoming: false,
            edges: vec![0, 1, 2],
        }];
        // The crossings stay three, but the one of the shared line no longer lies by the fork.
        assert_eq!(reorder(&mut data, &groups), 1);
        assert_eq!(ys(&data, 1), [0.0, 40.0, 40.0, 100.0]);
        assert_eq!(ys(&data, 2), [0.0, 40.0, 40.0, 100.0]);
        assert_eq!(ys(&data, 3), [0.0, 60.0, 60.0, 100.0]);
    }

    #[test]
    fn a_join_is_read_from_its_shared_end() {
        let trunk: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 100.0)];
        let left: &[(f64, f64)] = &[(-50.0, 0.0), (-50.0, 40.0), (0.0, 40.0), (0.0, 100.0)];
        let right: &[(f64, f64)] = &[(50.0, 0.0), (50.0, 40.0), (0.0, 40.0), (0.0, 100.0)];
        let other: &[(f64, f64)] = &[(-30.0, 0.0), (-30.0, 60.0), (30.0, 60.0), (30.0, 100.0)];
        let mut data = data("TB", &[trunk, left, right, other]);
        let groups = [Group {
            node: "b".to_owned(),
            incoming: true,
            edges: vec![0, 1, 2],
        }];
        assert_eq!(reorder(&mut data, &groups), 1);
        assert_eq!(ys(&data, 1), [0.0, 60.0, 60.0, 100.0]);
        assert_eq!(ys(&data, 3), [0.0, 40.0, 40.0, 100.0]);
    }

    #[test]
    fn a_crossing_by_a_fork_counts_once_and_as_near() {
        let trunk: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 100.0)];
        let branch: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 60.0), (50.0, 60.0), (50.0, 100.0)];
        let through: &[(f64, f64)] = &[(-20.0, 50.0), (20.0, 50.0)];
        let data = data("TB", &[trunk, branch, through]);
        let groups = [Group {
            node: "a".to_owned(),
            incoming: false,
            edges: vec![0, 1],
        }];
        let mut model = Model::of(&data, &groups, false);
        model.index = Index::of(&model.lines);
        let zones = model.zones(&[0]);
        let refs = model.gather(&Rect {
            x0: -100.0,
            y0: -100.0,
            x1: 200.0,
            y1: 200.0,
        });
        let census = model.census(&refs, &[], &zones, true);
        // The line crosses both routes on their shared line: one point, beside the fork.
        assert_eq!(census.crossings, [(0, 500)]);
        assert_eq!(census.near, [(0, 500)]);
    }

    #[test]
    fn the_step_stops_when_its_work_runs_out() {
        let data = data("TB", &[A, B]);
        let mut model = Model::of(&data, &[], false);
        model.budget = 0;
        model.work = 1;
        assert_eq!(model.improve(), 0);
    }

    #[test]
    fn an_empty_drawing_has_nothing_to_swap() {
        let mut data = data("TB", &[]);
        assert_eq!(reorder(&mut data, &[]), 0);
        let mut index = Index::of(&[]);
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        assert_eq!(index.gather(&[], &rect), (Vec::new(), 0));
        index.add(&[vec![p(0.0, 0.0), p(1.0, 0.0)]], 0, 0);
        assert!(index.cells.is_empty());
    }

    #[test]
    fn a_unit_that_does_not_fit_the_other_slot_stops_a_swap() {
        let short = &[(0.0, 0.0), (0.0, 40.0), (100.0, 40.0), (100.0, 70.0)];
        let data = data("TB", &[short, B]);
        let mut model = Model::of(&data, &[], false);
        let units = model.units();
        assert_eq!(units.len(), 2);
        assert!(!model.try_swap(&units, &(vec![0], vec![1])));
        assert!(!model.try_swap(&units, &(vec![1], vec![0])));
    }

    #[test]
    fn a_crowded_slot_does_not_swap() {
        // A long segment below comes near every unit of the slot above, which all move with it.
        let mut lines: Vec<Vec<(f64, f64)>> = (0..MAX_CLUSTER)
            .map(|at| {
                let x = at as f64 * 20.0;
                vec![(x, 0.0), (x, 40.0), (x + 15.0, 40.0), (x + 15.0, 100.0)]
            })
            .collect();
        let end = MAX_CLUSTER as f64 * 20.0;
        lines.push(vec![(5.0, 0.0), (5.0, 60.0), (end, 60.0), (end, 100.0)]);
        let refs: Vec<&[(f64, f64)]> = lines.iter().map(Vec::as_slice).collect();
        let data = data("TB", &refs);
        let model = Model::of(&data, &[], false);
        let units = model.units();
        let rows = Rows::of(&model, &units);
        let last = units.len() - 1;
        assert_eq!(rows.cluster(0, last), None);
        assert_eq!(rows.cluster(last, 0), None);
        assert_eq!(rows.cluster(0, 1), None);
        assert_eq!(reorder(&mut data.clone(), &[]), 0);
    }

    #[test]
    fn boxes_without_a_place_block_nothing() {
        let mut data = data("TB", &[A, B]);
        let at = |x, y, width, height| Node {
            x,
            y,
            width,
            height,
            ..Node::default()
        };
        data.nodes.extend([
            at(None, None, None, None),
            at(Some(75.0), None, None, None),
            at(Some(75.0), Some(50.0), None, None),
            at(Some(75.0), Some(50.0), Some(6.0), None),
        ]);
        for missing in 0..4 {
            let mut labeled = edge(&[(300.0, 0.0), (300.0, 100.0)]);
            labeled.label = "x".to_owned();
            let fields = [
                &mut labeled.x,
                &mut labeled.y,
                &mut labeled.width,
                &mut labeled.height,
            ];
            for (at, field) in fields.into_iter().enumerate() {
                if at < missing {
                    *field = Some(1.0);
                }
            }
            data.edges.push(labeled);
        }
        assert_eq!(reorder(&mut data, &[]), 1);
    }

    #[test]
    fn a_later_pass_looks_only_where_the_pass_before_swapped() {
        // A settled pair far off is tried in the first pass and not again.
        let shift = |line: &[(f64, f64)], dx: f64, swap: bool| {
            line.iter()
                .map(|&(x, y)| {
                    let y = match (swap, y) {
                        (true, 40.0) => 60.0,
                        (true, 60.0) => 40.0,
                        _ => y,
                    };
                    (x + dx, y)
                })
                .collect::<Vec<_>>()
        };
        let (a, b) = (shift(A, 1000.0, true), shift(B, 1000.0, true));
        let mut data = data("TB", &[A, B, &a, &b]);
        assert_eq!(reorder(&mut data, &[]), 1);
        assert_eq!(ys(&data, 2), [0.0, 60.0, 60.0, 100.0]);
    }

    #[test]
    fn a_cluster_is_tried_once() {
        let first: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 40.0), (40.0, 40.0), (40.0, 100.0)];
        let second: &[(f64, f64)] = &[(45.0, 0.0), (45.0, 40.0), (100.0, 40.0), (100.0, 100.0)];
        let below: &[(f64, f64)] = &[(20.0, 0.0), (20.0, 60.0), (80.0, 60.0), (80.0, 100.0)];
        let mut data = data("TB", &[first, second, below]);
        let model = Model::of(&data, &[], false);
        let units = model.units();
        let rows = Rows::of(&model, &units);
        assert_eq!(model.candidates(&units), [(0, 2), (1, 2)]);
        let (one, two) = (rows.cluster(0, 2).unwrap(), rows.cluster(1, 2).unwrap());
        let sorted = |mut list: Vec<usize>| {
            list.sort_unstable();
            list
        };
        assert_eq!(sorted(one.0), sorted(two.0));
        // Swapped together, the first two cross the one below at the same two points.
        assert_eq!(reorder(&mut data, &[]), 0);
    }

    #[test]
    fn a_cluster_takes_the_close_units_of_both_rows() {
        let above: &[(f64, f64)] = &[(0.0, 0.0), (0.0, 40.0), (100.0, 40.0), (100.0, 100.0)];
        let first: &[(f64, f64)] = &[(10.0, 0.0), (10.0, 60.0), (40.0, 60.0), (40.0, 100.0)];
        let second: &[(f64, f64)] = &[(60.0, 0.0), (60.0, 60.0), (90.0, 60.0), (90.0, 100.0)];
        let data = data("TB", &[above, first, second]);
        let model = Model::of(&data, &[], false);
        let units = model.units();
        let rows = Rows::of(&model, &units);
        // Both units of the lower slot overlap the upper one: a candidate each, at one level.
        assert_eq!(model.candidates(&units), [(0, 1), (0, 2)]);
        assert_eq!(rows.cluster(0, 1), Some((vec![0], vec![1, 2])));
    }

    #[test]
    fn a_segment_swaps_with_the_nearest_slots_it_can_reach() {
        let line = |y: f64, far: f64| vec![(0.0, far), (0.0, y), (100.0, y), (100.0, 200.0)];
        // The third leads in from 10 above its own slot and may not move up; the first reaches two
        // slots down, past the third, but not the fourth.
        let lines = [
            line(40.0, 0.0),
            line(50.0, 0.0),
            line(60.0, 50.0),
            line(70.0, 0.0),
        ];
        let refs: Vec<&[(f64, f64)]> = lines.iter().map(Vec::as_slice).collect();
        let data = data("TB", &refs);
        let model = Model::of(&data, &[], false);
        let units = model.units();
        assert_eq!(model.candidates(&units), [(0, 1), (1, 3), (2, 3)]);
    }

    #[test]
    fn the_candidates_of_a_pass_are_bounded() {
        let lines: Vec<Vec<(f64, f64)>> = (0..2200)
            .map(|at| {
                let (x, y) = (f64::from(at), 40.0 + f64::from(at));
                vec![(x, 0.0), (x, y), (x + 5000.0, y), (x + 5000.0, 5000.0)]
            })
            .collect();
        let refs: Vec<&[(f64, f64)]> = lines.iter().map(Vec::as_slice).collect();
        let data = data("TB", &refs);
        let model = Model::of(&data, &[], false);
        assert_eq!(model.candidates(&model.units()).len(), MAX_CANDIDATES);
    }

    #[test]
    fn routes_part_where_they_leave_one_another() {
        let parted = |p: &[(f64, f64)], q: &[(f64, f64)]| {
            let line =
                |l: &[(f64, f64)]| l.iter().map(|&(x, y)| Point::new(x, y)).collect::<Vec<_>>();
            parting(&line(p), &line(q))
        };
        // Apart from the start, or one on the other to its end: no fork.
        assert_eq!(
            parted(&[(0.0, 0.0), (0.0, 9.0)], &[(5.0, 0.0), (5.0, 9.0)]),
            None
        );
        assert_eq!(parted(&[(0.0, 0.0)], &[(0.0, 0.0), (0.0, 9.0)]), None);
        assert_eq!(
            parted(
                &[(0.0, 0.0), (0.0, 50.0)],
                &[(0.0, 0.0), (0.0, 50.0), (9.0, 50.0)]
            ),
            None
        );
        // Both straight on, the shorter stops: the fork is where it turns.
        let (from, to) = parted(
            &[(0.0, 0.0), (0.0, 50.0), (10.0, 50.0)],
            &[(0.0, 0.0), (0.0, 80.0), (10.0, 80.0)],
        )
        .unwrap();
        assert_eq!(to, p(0.0, 50.0));
        assert!((from.y - (50.0 - TURN_ROOM)).abs() < 1e-9);
        let (from, to) = parted(
            &[(0.0, 0.0), (0.0, 80.0), (10.0, 80.0)],
            &[(0.0, 0.0), (0.0, 50.0), (10.0, 50.0)],
        )
        .unwrap();
        assert_eq!(to, p(0.0, 50.0));
        assert!(from.y < to.y);
        // Turning apart at the very start: the fork is a point.
        assert_eq!(
            parted(&[(0.0, 0.0), (9.0, 0.0)], &[(0.0, 0.0), (-9.0, 0.0)]),
            Some((p(0.0, 0.0), p(0.0, 0.0)))
        );
    }

    #[test]
    fn a_route_is_simplified_to_its_corners() {
        let route = [
            p(0.0, 0.0),
            p(0.0, 0.2),
            p(0.0, 10.0),
            p(0.0, 20.0),
            p(5.0, 20.0),
        ];
        assert_eq!(simplify(&route), [p(0.0, 0.0), p(0.0, 20.0), p(5.0, 20.0)]);
        // A route that turns back keeps the point where it does.
        let back = [p(0.0, 0.0), p(0.0, 20.0), p(0.0, 10.0)];
        assert_eq!(simplify(&back), back);
    }

    #[test]
    fn the_geometry_helpers_read_points_and_segments() {
        assert_eq!(direction(p(1.0, 1.0), p(1.0, 1.0)), p(0.0, 0.0));
        assert_eq!(distance_to(p(3.0, 4.0), p(0.0, 0.0), p(0.0, 0.0)), 5.0);
        assert_eq!(distance_to(p(5.0, 3.0), p(0.0, 0.0), p(10.0, 0.0)), 3.0);
        assert_eq!(
            gap(p(0.0, 0.0), p(10.0, 0.0), p(0.0, 4.0), p(10.0, 4.0)),
            4.0
        );
        assert!(crosses(
            p(0.0, 5.0),
            p(10.0, 5.0),
            p(5.0, 0.0),
            p(5.0, 10.0)
        ));
        assert!(!crosses(
            p(0.0, 5.0),
            p(10.0, 5.0),
            p(0.0, 6.0),
            p(10.0, 6.0)
        ));
        let h = (p(0.0, 5.0), p(10.0, 5.0));
        let v = (p(5.0, 0.0), p(5.0, 10.0));
        assert_eq!(crossing(h.0, h.1, v.0, v.1), Some(p(5.0, 5.0)));
        assert_eq!(crossing(v.0, v.1, h.0, h.1), Some(p(5.0, 5.0)));
        assert_eq!(crossing(h.0, h.1, h.0, h.1), None);
        // A touch at an end is no crossing.
        assert_eq!(crossing(h.0, h.1, p(10.0, 0.0), p(10.0, 10.0)), None);
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        assert_eq!(
            (rect.side(-1.0), rect.side(0.5), rect.side(2.0)),
            (-1, 0, 1)
        );
        assert_eq!(key(1.26), 13);
    }
}
