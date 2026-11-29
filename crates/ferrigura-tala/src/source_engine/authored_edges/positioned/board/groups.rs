// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_groups.go.

use std::collections::HashMap;

use super::{
    Anchor, Board, BoardPatch, OffsetBounds, Point, board_dimension, board_point, offset,
    rect::Rect,
    reparent::{MovedPanels, moved_panels},
};
use crate::{layout_graph::Direction, limits::Cancellation};

mod flow;
mod route;

#[derive(Clone, Copy)]
struct Placement {
    side: Option<Direction>,
    compact: bool,
    ordinary: Option<usize>,
}

pub(super) fn improve(
    previous: &Board<'_>,
    current: &Board<'_>,
    anchors: &[Anchor],
    cancellation: Cancellation<'_>,
) -> Option<BoardPatch> {
    let moved = moved_panels(previous, current);
    if moved.panels.is_empty()
        && !anchors.iter().any(|a| {
            offset(previous.nodes[a.old].body, current.nodes[a.current].body)
                != (Point { x: 0.0, y: 0.0 })
        })
    {
        return None;
    }
    let old: HashMap<_, _> = previous
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, n)| (n.identity.as_str(), slot))
        .collect();
    let flows = flow::edges(current);
    let mut placements = vec![Placement {
        side: None,
        compact: false,
        ordinary: None,
    }];
    for side in [
        None,
        Some(Direction::Right),
        Some(Direction::Bottom),
        Some(Direction::Left),
        Some(Direction::Top),
    ] {
        placements.push(Placement {
            side,
            compact: true,
            ordinary: None,
        });
    }
    for &root in &current.root_children {
        if placements.len() == 10 {
            break;
        }
        if current.nodes[root].container {
            placements.push(Placement {
                side: None,
                compact: true,
                ordinary: Some(root),
            });
        }
    }

    let mut tried = Vec::new();
    for placement in placements {
        if cancellation.reason().is_some() {
            return None;
        }
        let mut candidate = Candidate {
            previous,
            current,
            old: &old,
            moved: &moved,
            plan: vec![[0.0; 4]; current.nodes.len()],
            placement,
        };
        candidate.group(None);
        if !flow::advance(current, &mut candidate.plan, &flows)
            || !candidate.valid()
            || !candidate.better(anchors)
            || tried.contains(&candidate.plan)
        {
            continue;
        }
        if let Some(patch) = route::plan(
            previous,
            current,
            &candidate.plan,
            &moved.wires,
            cancellation,
        ) {
            return Some(patch);
        }
        tried.push(candidate.plan);
    }
    None
}

struct BoardGroup {
    root: Option<usize>,
    members: Vec<usize>,
    retained: usize,
}

struct Candidate<'a, 'source> {
    previous: &'a Board<'source>,
    current: &'a Board<'source>,
    old: &'a HashMap<&'source str, usize>,
    moved: &'a MovedPanels,
    plan: Vec<[f64; 4]>,
    placement: Placement,
}

impl Candidate<'_, '_> {
    fn group(&mut self, root: Option<usize>) -> BoardGroup {
        let mut group = BoardGroup {
            root,
            members: Vec::new(),
            retained: 0,
        };
        let mut peer = None;
        let children = if let Some(slot) = root {
            let node = &self.current.nodes[slot];
            if let Some(pairs) = self.moved.panels.get(&slot) {
                for pair in pairs {
                    group.members.push(pair.current);
                    self.plan[pair.current] = self.previous.nodes[pair.old].body;
                }
                let want = center(node.body);
                let old = center(self.plan[slot]);
                self.shift(
                    &group,
                    [
                        (want.x - old.x).round() as i64,
                        (want.y - old.y).round() as i64,
                    ],
                );
                return group;
            }
            group.members.push(slot);
            peer = self
                .old
                .get(node.identity.as_str())
                .map(|&old| &self.previous.nodes[old]);
            self.plan[slot] = node.body;
            if node.children.is_empty() {
                if let Some(peer) =
                    peer.filter(|peer| !peer.container && peer.body[2..] == node.body[2..])
                {
                    self.plan[slot] = peer.body;
                    group.retained = 1;
                }
                return group;
            }
            node.children.as_slice()
        } else {
            self.current.root_children.as_slice()
        };

        let mut established = Vec::new();
        let mut added = Vec::new();
        let mut fresh = Rect::default();
        let mut moving = Rect::default();
        let mut anchors = Vec::new();
        for &node in children {
            let child = self.group(Some(node));
            fresh = fresh.union(Rect::outer(self.current.nodes[node].body));
            group.members.extend(&child.members);
            group.retained += child.retained;
            if child.retained == 0 {
                moving = moving.union(Rect::outer(self.plan[node]));
                added.push(child);
            } else {
                established.push(child);
                if let Some(&old) = self.old.get(self.current.nodes[node].identity.as_str()) {
                    anchors.push(Anchor { old, current: node });
                }
            }
        }

        let transferred = group
            .members
            .iter()
            .any(|slot| self.moved.panels.contains_key(slot));
        if root.is_some() && root == self.placement.ordinary && group.retained > 0 && !transferred {
            let mut anchors = Vec::new();
            for &slot in &group.members {
                let node = &self.current.nodes[slot];
                self.plan[slot] = node.body;
                if let Some(&old) = self.old.get(node.identity.as_str())
                    && !node.container
                    && !self.previous.nodes[old].container
                {
                    anchors.push(Anchor { old, current: slot });
                }
            }
            self.shift(&group, self.choose_offset(&anchors));
            group.retained = 1;
            return group;
        }

        if established.is_empty() {
            if !transferred {
                return group;
            }
            established = std::mem::take(&mut added);
        }
        established.sort_by_key(|child| std::cmp::Reverse(child.retained));
        let mut occupied: Vec<Rect> = Vec::new();
        let mut content = Rect::default();
        for child in established {
            let slot = child.root.expect("child root");
            let mut rect = Rect::outer(self.plan[slot]);
            if occupied.iter().any(|other| other.grow(4).overlaps(rect)) {
                let shift = pack(rect, &occupied, 36);
                self.shift(&child, shift);
                rect = rect.translate(shift);
            }
            occupied.push(rect);
            content = content.union(rect);
        }
        if !added.is_empty() {
            let mut desired = self.choose_offset(&anchors);
            match self.placement.side {
                Some(Direction::Right) => desired[0] = content.max_x + 40 - moving.min_x,
                Some(Direction::Left) => desired[0] = content.min_x - 40 - moving.max_x,
                Some(Direction::Top) => desired[1] = content.min_y - 40 - moving.max_y,
                Some(Direction::Bottom) => desired[1] = content.max_y + 40 - moving.min_y,
                None => {}
            }
            let [x, y] = pack(moving.translate(desired), &occupied, 40);
            let shift = [desired[0] + x, desired[1] + y];
            for child in added {
                self.shift(&child, shift);
                content = content.union(Rect::outer(self.plan[child.root.expect("child root")]));
            }
        }
        if let Some(slot) = root {
            let node = &self.current.nodes[slot];
            let frame = Rect::outer(node.body);
            let mut required = Rect {
                min_x: content.min_x - (fresh.min_x - frame.min_x),
                min_y: content.min_y - (fresh.min_y - frame.min_y),
                max_x: content.max_x + (frame.max_x - fresh.max_x),
                max_y: content.max_y + (frame.max_y - fresh.max_y),
            };
            if let Some(peer) = peer.filter(|peer| {
                peer.container
                    && (!self.placement.compact || node.children.len() == peer.children.len())
                    && peer.label == node.label
                    && peer.label_size == node.label_size
            }) {
                let prior = Rect::outer(peer.body);
                if required.inside(prior) {
                    self.plan[slot] = peer.body;
                    return group;
                }
                required = required.union(prior);
            }
            required.max_x = required.max_x.max(required.min_x + node.label_size[0] + 16);
            self.plan[slot] = required.body();
        }
        group
    }

    fn choose_offset(&self, anchors: &[Anchor]) -> [i64; 2] {
        let offsets: Vec<_> = anchors
            .iter()
            .map(|a| {
                offset(
                    self.previous.nodes[a.old].body,
                    self.current.nodes[a.current].body,
                )
            })
            .collect();
        let choice = OffsetBounds::full().select(&offsets);
        [choice.x as i64, choice.y as i64]
    }

    fn shift(&mut self, group: &BoardGroup, [x, y]: [i64; 2]) {
        for &slot in &group.members {
            self.plan[slot][0] += x as f64;
            self.plan[slot][1] += y as f64;
        }
    }

    fn valid(&self) -> bool {
        for (slot, node) in self.current.nodes.iter().enumerate() {
            let [x, y, w, h] = self.plan[slot];
            if !board_point(Point { x, y })
                || !board_point(Point { x: x + w, y: y + h })
                || !board_dimension(w)
                || !board_dimension(h)
            {
                return false;
            }
            if let Some(parent) = node.parent {
                let [px, py, pw, ph] = self.plan[parent];
                if x < px || y < py || x + w > px + pw || y + h > py + ph {
                    return false;
                }
            }
        }
        for members in self.moved.panels.values() {
            let root = members[0];
            let [x, y, ..] = self.plan[root.current];
            let [ox, oy, ..] = self.previous.nodes[root.old].body;
            let dx = x.trunc() - ox.trunc();
            let dy = y.trunc() - oy.trunc();
            if members.iter().any(|a| {
                let [x, y, ..] = self.plan[a.current];
                let [ox, oy, ..] = self.previous.nodes[a.old].body;
                x.trunc() - ox.trunc() != dx || y.trunc() - oy.trunc() != dy
            }) {
                return false;
            }
        }
        true
    }

    fn better(&self, anchors: &[Anchor]) -> bool {
        let mut old_fixed = 0;
        let mut new_fixed = 0;
        let mut old_travel = 0.0;
        let mut new_travel = 0.0;
        for a in anchors {
            let old = self.previous.nodes[a.old].body;
            let difference = |body| {
                let p = offset(body, old);
                p.x.abs() + p.y.abs()
            };
            let base = difference(self.current.nodes[a.current].body);
            let trial = difference(self.plan[a.current]);
            old_travel += base;
            new_travel += trial;
            old_fixed += i32::from(base == 0.0);
            new_fixed += i32::from(trial == 0.0);
        }
        if new_fixed < old_fixed || new_travel > old_travel {
            return false;
        }
        if new_fixed > old_fixed || new_travel < old_travel {
            return true;
        }
        self.moved.panels.values().any(|members| {
            let root = members[0];
            let [x, y, ..] = self.current.nodes[root.current].body;
            let [ox, oy, ..] = self.previous.nodes[root.old].body;
            let [dx, dy] = [x - ox, y - oy];
            members.iter().any(|a| {
                let [x, y, w, h] = self.current.nodes[a.current].body;
                let [ox, oy, ow, oh] = self.previous.nodes[a.old].body;
                x - ox != dx || y - oy != dy || w != ow || h != oh
            })
        })
    }
}

fn center([x, y, w, h]: [f64; 4]) -> Point {
    Point {
        x: x + w / 2.0,
        y: y + h / 2.0,
    }
}

fn pack(rect: Rect, obstacles: &[Rect], gap: i64) -> [i64; 2] {
    let mut xs = vec![0];
    let mut ys = vec![0];
    for &other in obstacles {
        let other = other.grow(gap);
        xs.extend([other.min_x - rect.max_x, other.max_x - rect.min_x]);
        ys.extend([other.min_y - rect.max_y, other.max_y - rect.min_y]);
    }
    let mut best = [0, 0];
    let mut cost = f64::INFINITY;
    for x in xs {
        for &y in &ys {
            let distance = x as f64 * x as f64 + y as f64 * y as f64;
            if distance >= cost {
                continue;
            }
            let probe = rect.translate([x, y]);
            if !obstacles
                .iter()
                .any(|other| other.grow(gap).overlaps(probe))
            {
                best = [x, y];
                cost = distance;
                if distance == 0.0 {
                    return best;
                }
            }
        }
    }
    best
}
