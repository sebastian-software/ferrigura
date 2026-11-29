// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/{graph,node}.go.

use std::collections::HashSet;
use std::hash::Hash;

use super::LayoutGraph;
use crate::layout_graph::geometry::LoopExtents;
use crate::{NodeGeometry, Point};

#[derive(Clone, Copy)]
pub(crate) enum Movement {
    By(Point),
    To(Point),
}

impl Movement {
    pub(crate) fn delta(self, origin: Point) -> Point {
        match self {
            Self::By(delta) => delta,
            Self::To(target) => Point {
                x: target.x - origin.x,
                y: target.y - origin.y,
            },
        }
    }
}

/// Collects the moving bodies once before applying a translation. The caller
/// supplies each node's direct ownership views in container, cluster and
/// sequence order. A body present in several views is translated only once.
pub(crate) fn subtree<Node, Children>(
    root: Node,
    mut children: impl FnMut(Node) -> Children,
) -> Vec<Node>
where
    Node: Copy + Eq + Hash,
    Children: DoubleEndedIterator<Item = Node>,
{
    let mut stack = vec![root];
    let mut seen = HashSet::new();
    let mut order = Vec::new();
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        order.push(node);
        stack.extend(children(node).rev());
    }
    order
}

pub(crate) fn move_bodies(
    bodies: &mut [NodeGeometry],
    graph: Option<&LayoutGraph>,
    root: usize,
    movement: Movement,
) {
    let origin = Point {
        x: bodies[root].x,
        y: bodies[root].y,
    };
    let delta = movement.delta(origin);
    if delta.x == 0.0 && delta.y == 0.0 {
        return;
    }
    if let Some(graph) = graph
        && !graph.nodes[root].children.is_empty()
    {
        for node in subtree(root, |index| graph.nodes[index].children.iter().copied()) {
            translate_body(&mut bodies[node], delta);
        }
    } else {
        translate_body(&mut bodies[root], delta);
    }
}

pub(crate) fn translate_body(body: &mut NodeGeometry, delta: Point) {
    body.x += delta.x;
    body.y += delta.y;
}

pub(crate) fn mirror_body(body: &mut NodeGeometry, loops: LoopExtents, axes: (bool, bool)) {
    if axes.0 {
        body.x = -body.x - body.width + loops.left - loops.right;
    }
    if axes.1 {
        body.y = -body.y - body.height + loops.top - loops.bottom;
    }
}

#[cfg(test)]
mod tests;
