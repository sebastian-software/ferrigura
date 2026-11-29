// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/compound.go.

use super::{GraphArena, Interface, position, tick};
use crate::layout_graph::geometry::source_difference_of_products;
use crate::limits::{WorkError, WorkGuard};
use crate::{Error, Point, go_sort};

pub(super) fn order_interfaces(
    arena: &mut GraphArena,
    levels: &[usize],
    count: usize,
    interfaces: &[Interface],
    horizontal: bool,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut rows = vec![Vec::new(); count];
    for (node, &level) in levels.iter().enumerate() {
        rows[level].push(node);
    }
    let get = |arena: &GraphArena, node: usize| {
        let point = arena.node_state[node].top_left.expect("placed proxy block");
        if horizontal { point.y } else { point.x }
    };
    let dimension = |arena: &GraphArena, node| {
        let body: &crate::layout_graph::LayoutNode = &arena.ordered_graph.nodes[node];
        if horizontal { body.height } else { body.width }
    };
    let set = |arena: &mut GraphArena, node: usize, value| {
        let point = arena.node_state[node]
            .top_left
            .as_mut()
            .expect("placed proxy block");
        if horizontal {
            point.y = value;
        } else {
            point.x = value;
        }
    };
    for row in &mut rows {
        go_sort::sort(row, |left, right| get(arena, left) < get(arena, right));
    }
    let mut incumbent = score(arena, interfaces, horizontal, work)?;
    for _ in 0..2 {
        let mut changed = false;
        for row in &mut rows {
            for i in 1..row.len() {
                tick(work)?;
                let [a, b] = [row[i - 1], row[i]];
                let [old_a, old_b] = [get(arena, a), get(arena, b)];
                set(arena, a, old_b + dimension(arena, b) - dimension(arena, a));
                set(arena, b, old_a);
                let proposal = score(arena, interfaces, horizontal, work)?;
                if proposal.0 < incumbent.0 || proposal.0 == incumbent.0 && proposal.1 < incumbent.1
                {
                    row.swap(i - 1, i);
                    changed = true;
                    incumbent = proposal;
                } else {
                    set(arena, a, old_a);
                    set(arena, b, old_b);
                }
            }
        }
        if !changed {
            break;
        }
    }
    work.finish().map_err(WorkError::into_layout_error)
}

fn score(
    arena: &GraphArena,
    interfaces: &[Interface],
    horizontal: bool,
    work: &mut WorkGuard<'_>,
) -> Result<(usize, f64), Error> {
    let mut span = 0.0;
    let mut segments = Vec::with_capacity(interfaces.len());
    for edge in interfaces {
        tick(work)?;
        let [from, to] = edge.blocks;
        let [from_pos, to_pos] = [position(arena, from)?, position(arena, to)?];
        let [from_box, to_box] = edge.blocks.map(|slot| &arena.ordered_graph.nodes[slot]);
        let [from_offset, to_offset] = edge.offsets;
        let mut a = Point {
            x: from_pos.x + from_offset.x,
            y: from_pos.y + from_offset.y,
        };
        let mut b = Point {
            x: to_pos.x + to_offset.x,
            y: to_pos.y + to_offset.y,
        };
        if horizontal {
            if from_pos.x + from_box.width / 2.0 < to_pos.x + to_box.width / 2.0 {
                a.x = from_pos.x + from_box.width;
                b.x = to_pos.x;
            } else {
                a.x = from_pos.x;
                b.x = to_pos.x + to_box.width;
            }
            span += (a.y - b.y).abs();
        } else {
            if from_pos.y + from_box.height / 2.0 < to_pos.y + to_box.height / 2.0 {
                a.y = from_pos.y + from_box.height;
                b.y = to_pos.y;
            } else {
                a.y = from_pos.y;
                b.y = to_pos.y + to_box.height;
            }
            span += (a.x - b.x).abs();
        }
        segments.push([a, b]);
    }
    let orientation = |a: Point, b: Point, c: Point| {
        source_difference_of_products(b.x - a.x, c.y - a.y, b.y - a.y, c.x - a.x)
    };
    let mut crossings = 0;
    for (index, &[a, b]) in segments.iter().enumerate() {
        for &[c, d] in &segments[index + 1..] {
            tick(work)?;
            if orientation(a, b, c) * orientation(a, b, d) < 0.0
                && orientation(c, d, a) * orientation(c, d, b) < 0.0
            {
                crossings += 1;
            }
        }
    }
    Ok((crossings, span))
}
