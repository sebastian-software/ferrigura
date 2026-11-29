// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_groups.go.

use super::{Board, Direction, Rect, center};

pub(super) struct Flow {
    from: usize,
    to: usize,
    direction: Direction,
    progress: f64,
}

fn root(board: &Board<'_>, node: usize) -> usize {
    let mut root = node;
    while let Some(parent) = board.nodes[root].parent {
        root = parent;
    }
    root
}

fn progress(from: [f64; 4], to: [f64; 4], direction: Direction) -> f64 {
    let a = center(from);
    let b = center(to);
    match direction {
        Direction::Right => b.x - a.x,
        Direction::Left => a.x - b.x,
        Direction::Top => a.y - b.y,
        Direction::Bottom => b.y - a.y,
    }
}

pub(super) fn edges(board: &Board<'_>) -> Vec<Flow> {
    let Some(direction) = board.direction else {
        return Vec::new();
    };
    board
        .edges
        .iter()
        .filter_map(|edge| {
            if edge.arrows[0] == edge.arrows[1] {
                return None;
            }
            let mut ends = edge.endpoints.map(|slot| root(board, slot));
            if edge.arrows[0] {
                ends.reverse();
            }
            let [from, to] = ends;
            let progress = progress(board.nodes[from].body, board.nodes[to].body, direction);
            (from != to && progress > 0.0).then_some(Flow {
                from,
                to,
                direction,
                progress,
            })
        })
        .collect()
}

pub(super) fn advance(board: &Board<'_>, plan: &mut [[f64; 4]], edges: &[Flow]) -> bool {
    for _ in 0..=board.root_children.len() {
        let mut changed = false;
        for edge in edges {
            let distance = progress(plan[edge.from], plan[edge.to], edge.direction);
            if distance >= 0.0 {
                continue;
            }
            let mut advance = (-distance + 24.0_f64.min(edge.progress)).ceil() as i64;
            let [x, y] = match edge.direction {
                Direction::Right => [1, 0],
                Direction::Left => [-1, 0],
                Direction::Top => [0, -1],
                Direction::Bottom => [0, 1],
            };
            let origin = Rect::outer(plan[edge.to]);
            for _ in &board.root_children {
                let at = origin.translate([x * advance, y * advance]);
                let mut next = advance;
                for &other in &board.root_children {
                    if other == edge.to {
                        continue;
                    }
                    let rect = Rect::outer(plan[other]).grow(24);
                    if !at.overlaps(rect) {
                        continue;
                    }
                    let distance = match edge.direction {
                        Direction::Right => rect.max_x - origin.min_x,
                        Direction::Left => origin.max_x - rect.min_x,
                        Direction::Top => origin.max_y - rect.min_y,
                        Direction::Bottom => rect.max_y - origin.min_y,
                    };
                    next = next.max(distance);
                }
                if next == advance {
                    break;
                }
                advance = next;
            }
            for (node, body) in plan.iter_mut().enumerate() {
                if root(board, node) == edge.to {
                    body[0] += (x * advance) as f64;
                    body[1] += (y * advance) as f64;
                }
            }
            changed = true;
        }
        if !changed {
            return true;
        }
    }
    false
}
