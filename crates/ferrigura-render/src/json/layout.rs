//! The places of the boxes and of the lines between them (`docs/diagrams/json.md`).
//!
//! The boxes form a tree, so this is a tidy tree drawing and not a call of a layout engine. `along`
//! is the axis from a box to the boxes under it, and `across` is the other one. Boxes of the same
//! depth start at the same place along, which leaves a channel between two depths for the lines.
//! Across, the boxes under a box keep its order, take the least room that their own trees need, and
//! move as close to the rows that lead to them as that room allows.
//!
//! The lines of aliases (`alias`) go around the boxes and do not move them. The channels grow by the
//! tracks that these lines need.

use std::collections::BinaryHeap;

use super::alias::{self, Channels, Part, Reference};

/// The least room across between two boxes of the same depth.
const SIBLING_GAP: f64 = 24.0;

/// The least length of a channel.
const CHANNEL: f64 = 64.0;

/// The least room between a box and the first line across in the channel next to it.
const CHANNEL_MARGIN: f64 = 24.0;

/// The distance between two lines across in a channel.
const TRACK_PITCH: f64 = 10.0;

/// The length that all lines across of a channel take at most: more of them move closer together.
const TRACKS_LENGTH: f64 = 200.0;

/// How close a line may end beside the start of the next one before both need their own track.
const CLEARANCE: f64 = 14.0;

/// The least part across of a line that turns: a shorter one is an error of the calculation.
const STRAIGHT: f64 = 0.05;

/// A box as the layout sees it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Node {
    /// How deep the box is nested.
    pub depth: usize,
    /// How long the box is along.
    pub length: f64,
    /// Where the room of the box starts and ends across, from the box's own origin.
    pub room: (f64, f64),
    /// Where a line enters the box across, from its origin.
    pub entry: f64,
    /// How far from `entry` a line may enter when it can run straight on then.
    pub give: f64,
    /// The lines that leave the box, in ascending order of where they leave.
    pub links: Vec<Link>,
}

/// The line from one row to the boxes under it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Link {
    /// Where the line leaves across, from the box's origin.
    pub at: f64,
    /// The boxes that it leads to, in order.
    pub children: Vec<usize>,
}

impl Node {
    /// Where a line that comes from `from` enters the box, whose origin is at `origin`.
    pub fn target(&self, origin: f64, from: f64) -> f64 {
        let entry = origin + self.entry;
        if (entry - from).abs() <= self.give.max(STRAIGHT) {
            from
        } else {
            entry
        }
    }
}

/// The places that [`arrange`] found.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Places {
    /// The origin of each box across.
    pub across: Vec<f64>,
    /// Where the boxes of each depth start along.
    pub along: Vec<f64>,
    /// For each box, where each of its lines runs across in the channel after it.
    pub tracks: Vec<Vec<f64>>,
    /// The parts of the line of each reference.
    pub references: Vec<Vec<Part>>,
}

/// Arranges the boxes. They come in document order: a box before the boxes under it, and the boxes
/// under one before those under the next one of the same depth.
pub(super) fn arrange(nodes: &[Node], references: &[Reference]) -> Places {
    let across = across(nodes);
    let depths = nodes.iter().map(|node| node.depth + 1).max().unwrap_or(0);
    let mut lengths = vec![0.0_f64; depths];
    let mut by_depth: Vec<Vec<usize>> = vec![Vec::new(); depths];
    for (index, node) in nodes.iter().enumerate() {
        lengths[node.depth] = lengths[node.depth].max(node.length);
        by_depth[node.depth].push(index);
    }
    let routes = alias::route(nodes, &across, &by_depth, references);
    let mut along = Vec::with_capacity(depths);
    let mut tracks: Vec<Vec<f64>> = nodes.iter().map(|_| Vec::new()).collect();
    let mut start = 0.0;
    for (depth, members) in by_depth.iter().enumerate() {
        along.push(start);
        let end = start + lengths[depth];
        let levels = levels(nodes, &across, members);
        let most = levels.iter().copied().max().unwrap_or(1).max(1);
        let gaps = (most - 1) as f64;
        let used = (gaps * TRACK_PITCH).min(TRACKS_LENGTH);
        let own = CHANNEL.max(used + 2.0 * CHANNEL_MARGIN);
        let [before, after] = routes.tracks[depth].map(alias::tracks_length);
        let first = end + before + (own - used) / 2.0;
        let pitch = if most > 1 { used / gaps } else { 0.0 };
        let mut levels = levels.into_iter();
        for &index in members {
            tracks[index] = levels
                .by_ref()
                .take(nodes[index].links.len())
                .map(|level| first + level.saturating_sub(1) as f64 * pitch)
                .collect();
        }
        start = end + before + own + after;
    }
    let channels = Channels {
        along: &along,
        lengths: &lengths,
        tracks: &routes.tracks,
    };
    let references = routes
        .routes
        .iter()
        .zip(references)
        .map(|(route, reference)| route.parts(reference, nodes, &channels))
        .collect();
    Places {
        across,
        along,
        tracks,
        references,
    }
}

/// The level of each line of the boxes `members`, which have the same depth and come in order:
/// which track of the channel it takes, from 1, or 0 for a line that runs straight on.
///
/// The lines leave and arrive in the same order, so none has to cross another. Of two lines that go
/// down side by side, the upper one turns later, and of two that go up, the lower one does.
fn levels(nodes: &[Node], across: &[f64], members: &[usize]) -> Vec<usize> {
    let spans: Vec<(f64, f64, f64)> = members
        .iter()
        .flat_map(|&index| {
            nodes[index].links.iter().map(move |link| {
                let from = across[index] + link.at;
                let target = |child: Option<&usize>| {
                    child.map_or(from, |&child| nodes[child].target(across[child], from))
                };
                (
                    from,
                    target(link.children.first()),
                    target(link.children.last()),
                )
            })
        })
        .collect();
    let mut levels = vec![0_usize; spans.len()];
    let mut below: Option<(f64, usize)> = None;
    for (level, &(at, _, last)) in levels.iter_mut().zip(&spans).rev() {
        let mut down = 0;
        if last > at {
            down = match below {
                Some((next, next_level)) if next < last + CLEARANCE => next_level + 1,
                _ => 1,
            };
        }
        *level = down;
        below = Some((at, down));
    }
    let mut above: Option<(f64, usize)> = None;
    for (level, &(at, first, _)) in levels.iter_mut().zip(&spans) {
        let mut up = 0;
        if first < at {
            up = match above {
                Some((previous, previous_level)) if previous > first - CLEARANCE => {
                    previous_level + 1
                }
                _ => 1,
            };
        }
        *level = up.max(*level);
        above = Some((at, up));
    }
    levels
}

/// The room that a tree of boxes takes at one depth, from the origin of its first box.
type Room = (f64, f64);

/// The origins of the boxes across.
fn across(nodes: &[Node]) -> Vec<f64> {
    // The room of each tree at each depth, the deepest one first. The boxes are read from the last
    // one to the first, so the trees under a box are there before the box itself.
    let mut trees: Vec<Vec<Room>> = nodes.iter().map(|_| Vec::new()).collect();
    let mut offsets = vec![0.0_f64; nodes.len()];
    for (index, node) in nodes.iter().enumerate().rev() {
        let children = || {
            node.links
                .iter()
                .flat_map(|link| link.children.iter().map(move |&child| (child, link.at)))
        };
        // Pack the trees, and find how far each one wants to move from there for a straight line.
        let mut packed: Vec<Room> = Vec::new();
        let mut wishes = Vec::new();
        for (child, at) in children() {
            let place = distance(&packed, &trees[child]);
            join(&mut packed, &trees[child], place);
            offsets[child] = place;
            wishes.push(at - nodes[child].entry - place);
        }
        let mut tree: Vec<Room> = Vec::new();
        for ((child, _), by) in children().zip(ascending(&wishes)) {
            offsets[child] += by;
            join(
                &mut tree,
                &std::mem::take(&mut trees[child]),
                offsets[child],
            );
        }
        tree.push(node.room);
        trees[index] = tree;
    }
    let mut origins = vec![0.0_f64; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        for &child in node.links.iter().flat_map(|link| &link.children) {
            origins[child] = origins[index] + offsets[child];
        }
    }
    origins
}

/// How far the tree `next` is from the origin of `tree` when it follows as closely as it can.
fn distance(tree: &[Room], next: &[Room]) -> f64 {
    tree.iter()
        .rev()
        .zip(next.iter().rev())
        .map(|((_, end), (start, _))| end + SIBLING_GAP - start)
        .reduce(f64::max)
        .unwrap_or(0.0)
}

/// Adds the room of the tree `next`, moved by `offset`, to that of `tree`.
fn join(tree: &mut Vec<Room>, next: &[Room], offset: f64) {
    let moved = |&(start, end): &Room| (start + offset, end + offset);
    let deeper = next.len().saturating_sub(tree.len());
    for (room, next) in tree.iter_mut().rev().zip(next.iter().rev()) {
        let (start, end) = moved(next);
        *room = (room.0.min(start), room.1.max(end));
    }
    tree.splice(0..0, next[..deeper].iter().map(moved));
}

/// The moves that fulfil `wishes` best without the trees coming closer to each other than packed:
/// no move is less than the one before it, and the sum of the differences to the wishes is the
/// least. A block of trees that moves as one fulfils the wish of its middle tree, so its line is
/// straight; of two middle ones, that of the first.
fn ascending(wishes: &[f64]) -> Vec<f64> {
    #[derive(PartialEq)]
    struct Wish(f64);
    impl Eq for Wish {}
    impl PartialOrd for Wish {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for Wish {
        // The least wish is on top of the heap.
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            other.0.total_cmp(&self.0)
        }
    }

    let mut moves = wishes.to_vec();
    let mut heap = BinaryHeap::with_capacity(wishes.len() + 1);
    for by in moves.iter_mut().rev() {
        heap.push(Wish(*by));
        if heap.peek().is_some_and(|least| least.0 < *by) {
            heap.pop();
            heap.push(Wish(*by));
        }
        if let Some(least) = heap.peek() {
            *by = least.0;
        }
    }
    for index in 1..moves.len() {
        moves[index] = moves[index].max(moves[index - 1]);
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(depth: usize, size: f64, links: &[(f64, &[usize])]) -> Node {
        Node {
            depth,
            length: 100.0,
            room: (0.0, size),
            entry: 20.0,
            give: 5.0,
            links: links
                .iter()
                .map(|(at, children)| Link {
                    at: *at,
                    children: children.to_vec(),
                })
                .collect(),
        }
    }

    #[test]
    fn moves_ascend_and_the_first_of_two_middle_trees_gets_its_wish() {
        assert_eq!(ascending(&[]), Vec::<f64>::new());
        assert_eq!(ascending(&[3.0]), [3.0]);
        assert_eq!(ascending(&[1.0, 2.0]), [1.0, 2.0]);
        assert_eq!(ascending(&[5.0, 1.0]), [5.0, 5.0]);
        assert_eq!(ascending(&[5.0, 3.0, 1.0]), [3.0, 3.0, 3.0]);
        assert_eq!(
            ascending(&[0.0, 9.0, 7.0, 5.0, 20.0]),
            [0.0, 7.0, 7.0, 7.0, 20.0]
        );
    }

    /// The best sum by trying every ascending choice among the wishes.
    fn best(wishes: &[f64]) -> f64 {
        fn go(rest: &[f64], least: f64, choices: &[f64]) -> f64 {
            let Some((wish, rest)) = rest.split_first() else {
                return 0.0;
            };
            choices
                .iter()
                .filter(|choice| **choice >= least)
                .map(|choice| (choice - wish).abs() + go(rest, *choice, choices))
                .fold(f64::INFINITY, f64::min)
        }
        go(wishes, f64::NEG_INFINITY, wishes)
    }

    #[test]
    fn the_moves_are_as_close_to_the_wishes_as_ascending_moves_can_be() {
        let mut state = 7_u64;
        let mut random = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 60) as f64
        };
        for round in 0..400 {
            let wishes: Vec<f64> = (0..round % 6).map(|_| random()).collect();
            let moves = ascending(&wishes);
            assert!(
                moves.windows(2).all(|pair| pair[0] <= pair[1]),
                "{wishes:?}"
            );
            let sum: f64 = moves
                .iter()
                .zip(&wishes)
                .map(|(by, wish)| (by - wish).abs())
                .sum();
            let best = if wishes.is_empty() {
                0.0
            } else {
                best(&wishes)
            };
            assert!((sum - best).abs() < 1e-9, "{wishes:?} {moves:?} {best}");
        }
    }

    #[test]
    fn one_box_under_a_row_is_entered_straight() {
        let places = arrange(&[node(0, 80.0, &[(60.0, &[1])]), node(1, 40.0, &[])], &[]);
        assert_eq!(places.across, [0.0, 40.0]);
        assert_eq!(places.along, [0.0, 100.0 + CHANNEL]);
        assert_eq!(places.tracks[0].len(), 1);
    }

    #[test]
    fn trees_keep_apart_at_every_depth() {
        // The second box is short, and the one under the first box is tall.
        let nodes = [
            node(0, 100.0, &[(50.0, &[1]), (80.0, &[3])]),
            node(1, 40.0, &[(30.0, &[2])]),
            node(2, 300.0, &[]),
            node(1, 40.0, &[(30.0, &[4])]),
            node(2, 300.0, &[]),
        ];
        let places = arrange(&nodes, &[]);
        assert!(places.across[4] - places.across[2] >= 300.0 + SIBLING_GAP);
        // The line of the first middle tree is straight.
        assert_eq!(places.across[1] + 20.0, 50.0);
    }

    #[test]
    fn lines_take_tracks_on_which_they_do_not_cross() {
        // Three rows close together lead to three tall boxes.
        let nodes = [
            node(0, 100.0, &[(20.0, &[1]), (40.0, &[2]), (60.0, &[3])]),
            node(1, 200.0, &[]),
            node(1, 200.0, &[]),
            node(1, 200.0, &[]),
        ];
        let places = arrange(&nodes, &[]);
        let targets: Vec<f64> = (1..4).map(|child| places.across[child] + 20.0).collect();
        assert_eq!(targets[1], 40.0, "the middle line is straight");
        assert_eq!(levels(&nodes, &places.across, &[0]), [1, 0, 1]);

        // All of them go down: the first one turns last.
        let mut across = places.across;
        for (child, place) in [(1, 300.0), (2, 600.0), (3, 900.0)] {
            across[child] = place;
        }
        assert_eq!(levels(&nodes, &across, &[0]), [3, 2, 1]);
        // All of them go up: the last one turns last.
        for (child, place) in [(1, -900.0), (2, -600.0), (3, -300.0)] {
            across[child] = place;
        }
        assert_eq!(levels(&nodes, &across, &[0]), [1, 2, 3]);
    }

    #[test]
    fn a_line_that_almost_meets_the_entry_runs_straight_on() {
        let node = node(1, 40.0, &[]);
        assert_eq!(node.target(100.0, 124.0), 124.0);
        assert_eq!(node.target(100.0, 116.0), 116.0);
        assert_eq!(node.target(100.0, 126.0), 120.0);
    }

    #[test]
    fn many_tracks_move_closer_together() {
        let count = 100;
        let links: Vec<Link> = (0..count)
            .map(|index| Link {
                at: index as f64 * 10.0,
                children: vec![index + 1],
            })
            .collect();
        let mut nodes = vec![Node {
            links,
            ..node(0, 1000.0, &[])
        }];
        nodes.extend((0..count).map(|_| node(1, 200.0, &[])));
        let places = arrange(&nodes, &[]);
        assert_eq!(
            places.along[1],
            100.0 + TRACKS_LENGTH + 2.0 * CHANNEL_MARGIN
        );
        let tracks = &places.tracks[0];
        assert!(tracks.iter().all(|track| {
            (100.0 + CHANNEL_MARGIN..=places.along[1] - CHANNEL_MARGIN).contains(track)
        }));
    }
}
