// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_leaf.go.

use super::super::rect::Rect;
use super::{Direction, MAX_GRAPH_SIZE, Point, opposite};
use crate::{layout_graph::geometry::source_segment_intersection, limits::Cancellation};

const BOARD_GAP: i64 = 20;
const ARROW_CLEARANCE: i64 = 20;
const CONNECTED_GAP: i64 = 60;
const MAX_SIDE: i64 = MAX_GRAPH_SIZE as i64;

pub(in super::super) fn place<'a>(
    host: usize,
    boxes: impl IntoIterator<Item = [f64; 4]>,
    routes: impl IntoIterator<Item = &'a [Point]>,
    [width, height]: [f64; 2],
    preferred: Option<Direction>,
    leaf_is_source: bool,
    cancellation: Cancellation<'_>,
) -> Option<([f64; 4], [Point; 2])> {
    let mut host_rect = Rect::default();
    let mut others = Vec::new();
    let mut envelope = Rect::default();
    for (slot, body) in boxes.into_iter().enumerate() {
        let rect = Rect::of_body(body);
        if slot == host {
            host_rect = rect;
        } else {
            others.push(rect);
        }
        envelope = envelope.union(rect);
    }
    let mut segments = Vec::new();
    for path in routes {
        for point in path {
            envelope.min_x = envelope.min_x.min(point.x.floor() as i64);
            envelope.min_y = envelope.min_y.min(point.y.floor() as i64);
            envelope.max_x = envelope.max_x.max(point.x.ceil() as i64);
            envelope.max_y = envelope.max_y.max(point.y.ceil() as i64);
        }
        segments.extend(path.windows(2).map(|pair| [pair[0], pair[1]]));
    }
    let preferred = if leaf_is_source {
        preferred.map(opposite)
    } else {
        preferred
    };
    let mut faces = [
        Direction::Bottom,
        Direction::Right,
        Direction::Top,
        Direction::Left,
    ];
    if let Some(index) = faces.iter().position(|&face| Some(face) == preferred) {
        faces.swap(0, index);
    }
    let banned = preferred.map(opposite);
    let mut best = None;
    let mut best_area = i64::MAX;
    for gap in [48, CONNECTED_GAP, 80, 100] {
        for face in faces {
            if Some(face) == banned {
                continue;
            }
            if cancellation.reason().is_some() {
                return None;
            }
            let Some((rect, mut wire)) =
                candidate(host_rect, width as i64, height as i64, face, gap)
            else {
                continue;
            };
            let frame = envelope.union(rect);
            let area = frame.width() * frame.height();
            if rect.empty()
                || frame.width() > MAX_SIDE
                || frame.height() > MAX_SIDE
                || rect.min_x < -MAX_SIDE
                || rect.min_y < -MAX_SIDE
                || rect.max_x > MAX_SIDE
                || rect.max_y > MAX_SIDE
                || area >= best_area
                || !fits(rect, wire, &others, &segments)
            {
                continue;
            }
            best_area = area;
            if leaf_is_source {
                wire.reverse();
            }
            best = Some(([rect.min_x as f64, rect.min_y as f64, width, height], wire));
        }
    }
    best
}

fn candidate(
    host: Rect,
    width: i64,
    height: i64,
    face: Direction,
    gap: i64,
) -> Option<(Rect, [Point; 2])> {
    let x = (host.min_x + host.max_x) as f64 / 2.0;
    let y = (host.min_y + host.max_y) as f64 / 2.0;
    let mut left = (x - width as f64 / 2.0).round() as i64;
    let mut top = (y - height as f64 / 2.0).round() as i64;
    let mut source = Point { x, y };
    let mut target = source;
    match face {
        Direction::Right | Direction::Left if height.min(host.height()) < 2 => return None,
        Direction::Top | Direction::Bottom if width.min(host.width()) < 2 => return None,
        _ => {}
    }
    match face {
        Direction::Bottom => {
            top = host.max_y + gap;
            source.y = host.max_y as f64;
            target.y = top as f64;
        }
        Direction::Right => {
            left = host.max_x + gap;
            source.x = host.max_x as f64;
            target.x = left as f64;
        }
        Direction::Top => {
            top = host.min_y - gap - height;
            source.y = host.min_y as f64;
            target.y = (top + height) as f64;
        }
        Direction::Left => {
            left = host.min_x - gap - width;
            source.x = host.min_x as f64;
            target.x = (left + width) as f64;
        }
    }
    Some((Rect::with_size(left, top, width, height), [source, target]))
}

pub(in super::super) fn fits(
    body: Rect,
    [a, b]: [Point; 2],
    others: &[Rect],
    segments: &[[Point; 2]],
) -> bool {
    let corridor = Rect {
        min_x: a.x.min(b.x).floor() as i64,
        min_y: a.y.min(b.y).floor() as i64,
        max_x: a.x.max(b.x).ceil() as i64,
        max_y: a.y.max(b.y).ceil() as i64,
    }
    .grow(ARROW_CLEARANCE);
    let room = body.grow(BOARD_GAP);
    if others
        .iter()
        .any(|&other| other.overlaps(room) || other.overlaps(corridor))
    {
        return false;
    }
    for rect in [room, corridor] {
        let [left, top, right, bottom] = [
            rect.min_x as f64,
            rect.min_y as f64,
            rect.max_x as f64,
            rect.max_y as f64,
        ];
        let corners = [
            Point { x: left, y: top },
            Point { x: right, y: top },
            Point {
                x: right,
                y: bottom,
            },
            Point { x: left, y: bottom },
        ];
        let contains = |point: Point| {
            left <= point.x && point.x <= right && top <= point.y && point.y <= bottom
        };
        for &[from, to] in segments {
            if contains(from)
                || contains(to)
                || (0..corners.len()).any(|index| {
                    let start = corners[index];
                    let end = corners[(index + 1) % corners.len()];
                    source_segment_intersection(from, to, start, end).is_some()
                })
            {
                return false;
            }
        }
    }
    true
}
