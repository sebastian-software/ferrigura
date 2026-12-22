// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{geometry,layout}.go.

use std::collections::HashSet;

use super::{Direction, LayoutGraph, TreePreprocess, Work};
use crate::{Error, Point, geometry::Box};

const SIBLING_SPACING: f64 = 50.0;
pub(super) const PARENT_SPACING: f64 = 100.0;
const ARROWHEAD_CLEARANCE: f64 = 20.0;

pub(super) struct Tile {
    pub nodes: Vec<TileNode>,
    levels: Vec<Vec<usize>>,
}

pub(super) struct TileNode {
    pub node: usize,
    pub edge: Option<usize>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
}

impl Tile {
    pub(super) fn new(
        sentinel: usize,
        branches: &[usize],
        trees: &TreePreprocess,
        work: &mut Work<'_>,
    ) -> Result<Self, Error> {
        let mut nodes = vec![TileNode {
            node: sentinel,
            edge: None,
            parent: None,
            children: Vec::new(),
        }];
        let mut levels = vec![vec![0]];
        let mut seen = HashSet::from([sentinel]);
        let mut depth = 0;
        while depth < levels.len() {
            let mut level = Vec::new();
            for &parent in &levels[depth] {
                let current = nodes[parent].node;
                let children = if parent == 0 {
                    branches
                } else {
                    &trees.members[current].children
                };
                work.spend(children.len() + 1)?;
                for &node in children {
                    if !seen.insert(node) {
                        return Err(Error::InvalidGraph);
                    }
                    let edge = trees.members[node]
                        .sentinel_edge
                        .ok_or(Error::InvalidGraph)?;
                    let slot = nodes.len();
                    nodes[parent].children.push(slot);
                    nodes.push(TileNode {
                        node,
                        edge: Some(edge),
                        parent: Some(parent),
                        children: Vec::new(),
                    });
                    level.push(slot);
                }
            }
            if !level.is_empty() {
                levels.push(level);
            }
            depth += 1;
        }
        Ok(Self { nodes, levels })
    }

    pub(super) fn preorder(&self) -> Vec<usize> {
        let mut result = Vec::with_capacity(self.nodes.len().saturating_sub(1));
        let mut pending: Vec<_> = self.nodes[0].children.iter().rev().copied().collect();
        while let Some(slot) = pending.pop() {
            result.push(slot);
            pending.extend(self.nodes[slot].children.iter().rev().copied());
        }
        result
    }

    pub(super) fn construct(
        &self,
        graph: &LayoutGraph,
        mut bodies: Vec<Box>,
        direction: Direction,
        work: &mut Work<'_>,
    ) -> Result<Vec<Box>, Error> {
        for body in &mut bodies {
            *body = bottom_axes(*body, direction);
        }
        let mut level_bottom = 0.0;
        for depth in 1..self.levels.len() {
            let level = &self.levels[depth];
            let height = level
                .iter()
                .map(|&node| bodies[node].height)
                .fold(0.0_f64, f64::max);
            let mut spacing = 0.0_f64;
            for &parent in &self.levels[depth - 1] {
                spacing = spacing.max(self.parent_spacing(graph, parent, direction, work)?);
            }
            let level_top = level_bottom + spacing;
            for &node in level {
                work.spend(1)?;
                bodies[node].y = level_top + ((height - bodies[node].height) / 2.0).round();
            }
            level_bottom = level_top + height;
        }
        for level in (1..self.levels.len()).rev() {
            let mut next_x = 0.0;
            let mut following = 0;
            for &node in &self.levels[level] {
                work.spend(1)?;
                let children = &self.nodes[node].children;
                if children.is_empty() {
                    bodies[node].x = next_x;
                } else {
                    following += children.len();
                    let spacing_before = total_spacing(children, &bodies);
                    self.space_evenly(children, &mut bodies, work)?;
                    let shift = total_spacing(children, &bodies) - spacing_before;
                    if shift > 0.0 {
                        self.shift_following(level, following, shift, &mut bodies, work)?;
                    }
                    bodies[node].x =
                        (children_center(children, &bodies)? - bodies[node].width / 2.0).round();
                    let shortfall = next_x - bodies[node].x;
                    if shortfall > 0.0 {
                        self.shift_subtree(node, shortfall, &mut bodies, work)?;
                        self.shift_following(level, following, shortfall, &mut bodies, work)?;
                    }
                }
                next_x = bodies[node].right() + SIBLING_SPACING;
            }
        }
        let roots = &self.nodes[0].children;
        let dx = (bodies[0].x + bodies[0].width / 2.0 - children_center(roots, &bodies)?).round();
        for &root in roots {
            self.shift_subtree(root, dx, &mut bodies, work)?;
        }
        for body in &mut bodies {
            *body = bottom_axes(*body, direction);
        }
        Ok(bodies)
    }

    fn parent_spacing(
        &self,
        graph: &LayoutGraph,
        parent: usize,
        direction: Direction,
        work: &mut Work<'_>,
    ) -> Result<f64, Error> {
        let children = &self.nodes[parent].children;
        work.spend(children.len())?;
        let label = children
            .iter()
            .map(|&child| {
                let edge = &graph.edges[self.nodes[child]
                    .edge
                    .expect("a child has its incoming tree edge")];
                if horizontal(direction) {
                    edge.min_width
                } else {
                    edge.min_height
                }
            })
            .fold(0.0, f64::max);
        if label == 0.0 {
            return Ok(PARENT_SPACING);
        }
        let clearance = label + 2.0 * ARROWHEAD_CLEARANCE;
        if children.len() == 1 {
            Ok(PARENT_SPACING.max(clearance))
        } else {
            Ok(PARENT_SPACING / 2.0 + (PARENT_SPACING / 2.0).max(clearance))
        }
    }

    fn space_evenly(
        &self,
        children: &[usize],
        bodies: &mut [Box],
        work: &mut Work<'_>,
    ) -> Result<(), Error> {
        let mut spacing: Vec<_> = children
            .windows(2)
            .map(|pair| bodies[pair[1]].x - bodies[pair[0]].right())
            .collect();
        let maximum = spacing.iter().copied().fold(SIBLING_SPACING, f64::max);
        for index in 0..spacing.len() {
            work.spend(1)?;
            let shift = maximum - spacing[index];
            if shift == 0.0 {
                continue;
            }
            let before =
                self.sibling_clearance(children[index], children[index + 1], bodies, work)?;
            if before + shift > 10.0 * SIBLING_SPACING {
                return Ok(());
            }
            if let Some(next) = spacing.get_mut(index + 1) {
                *next -= shift;
            }
        }
        for (&child, spacing) in children.iter().skip(1).zip(spacing) {
            let shift = maximum - spacing;
            if shift > 0.0 {
                self.shift_subtree(child, shift, bodies, work)?;
            }
        }
        Ok(())
    }

    fn sibling_clearance(
        &self,
        left: usize,
        right: usize,
        bodies: &[Box],
        work: &mut Work<'_>,
    ) -> Result<f64, Error> {
        let mut left = vec![left];
        let mut right = vec![right];
        let mut spacing = f64::INFINITY;
        while let (Some(&last), Some(&first)) = (left.last(), right.first()) {
            spacing = spacing.min(bodies[first].x - bodies[last].right());
            work.spend(left.len() + right.len())?;
            left = left
                .into_iter()
                .flat_map(|slot| self.nodes[slot].children.iter().copied())
                .collect();
            right = right
                .into_iter()
                .flat_map(|slot| self.nodes[slot].children.iter().copied())
                .collect();
        }
        Ok(spacing)
    }

    fn shift_following(
        &self,
        level: usize,
        index: usize,
        dx: f64,
        bodies: &mut [Box],
        work: &mut Work<'_>,
    ) -> Result<(), Error> {
        for &child in &self.levels[level + 1][index..] {
            self.shift_subtree(child, dx, bodies, work)?;
        }
        Ok(())
    }

    fn shift_subtree(
        &self,
        root: usize,
        dx: f64,
        bodies: &mut [Box],
        work: &mut Work<'_>,
    ) -> Result<(), Error> {
        let mut pending = vec![root];
        while let Some(slot) = pending.pop() {
            work.spend(1)?;
            bodies[slot].x += dx;
            pending.extend(self.nodes[slot].children.iter().rev().copied());
        }
        Ok(())
    }
}

fn total_spacing(children: &[usize], bodies: &[Box]) -> f64 {
    children
        .windows(2)
        .map(|pair| bodies[pair[1]].x - bodies[pair[0]].right())
        .sum()
}

fn children_center(children: &[usize], bodies: &[Box]) -> Result<f64, Error> {
    let count = u32::try_from(children.len()).map_err(|_| Error::WorkLimit)?;
    let total: f64 = children
        .iter()
        .map(|&slot| bodies[slot].x + bodies[slot].width / 2.0)
        .sum();
    Ok(total / f64::from(count))
}

/// Go's `invertOrientationToBottom`: `swapDimensions`, then `flip`.
pub(super) fn bottom_axes(mut body: Box, direction: Direction) -> Box {
    if horizontal(direction) {
        let (x, y) = (body.y, body.x);
        move_to(&mut body, x, y);
        std::mem::swap(&mut body.width, &mut body.height);
    }
    if matches!(direction, Direction::Left | Direction::Top) {
        let (x, y) = (-body.right(), -body.bottom());
        move_to(&mut body, x, y);
    }
    body
}

/// Go's `moveTreeNodeAbsWithChildren` on a leaf: a node already at the target
/// stays, otherwise it moves by the difference. A zero target therefore ends
/// up as `+0`, never `-0`.
fn move_to(body: &mut Box, x: f64, y: f64) {
    if body.x == x && body.y == y {
        return;
    }
    let (dx, dy) = (x - body.x, y - body.y);
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    body.x += dx;
    body.y += dy;
}

pub(super) fn horizontal(direction: Direction) -> bool {
    matches!(direction, Direction::Left | Direction::Right)
}

pub(super) fn top_left(body: Box) -> Point {
    Point {
        x: body.x,
        y: body.y,
    }
}
