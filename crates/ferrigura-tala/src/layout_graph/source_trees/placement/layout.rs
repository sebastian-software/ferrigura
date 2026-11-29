// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{geometry,layout}.go.

use std::collections::{HashMap, HashSet};

use super::{Direction, Error, Point, Preprocessing, SIBLING_SPACING, TreeId};
use crate::layout_graph::geometry::{go_max, go_min};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Overhang {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

#[derive(Default)]
struct Rank {
    height: f64,
    above_center: f64,
    below_center: f64,
}

#[derive(Default)]
struct Overhangs(HashMap<TreeId, Overhang>);

impl Overhangs {
    fn at(&self, tree: TreeId) -> Overhang {
        self.0.get(&tree).copied().unwrap_or_default()
    }

    fn insert(&mut self, tree: TreeId, overhang: Overhang) {
        self.0.insert(tree, overhang);
    }
}

impl Preprocessing<'_, '_, '_> {
    pub(super) fn construct_to_orientation(
        &mut self,
        tree: TreeId,
        orientation: Direction,
    ) -> Result<(), Error> {
        self.set_orientation(tree, orientation)?;
        self.invert_orientation_to_bottom(tree, orientation)?;
        self.layout_tree(tree)?;
        self.center_align_children(tree)?;
        self.invert_orientation_to_bottom(tree, orientation)
    }

    fn levels_by_depth(&mut self, root: TreeId) -> Result<Vec<Vec<TreeId>>, Error> {
        let mut levels: Vec<Vec<TreeId>> = Vec::new();
        let mut queue = vec![(root, 0)];
        let mut seen = HashSet::new();
        let mut index = 0;
        while let Some(&(tree, depth)) = queue.get(index) {
            index += 1;
            self.step()?;
            if !seen.insert(tree) || self.arena.tree_records.get(tree.0).is_none() {
                return Err(Error::InvalidGraph);
            }
            if depth == levels.len() {
                levels.push(Vec::new());
            }
            levels[depth].push(tree);
            for index in 0..self.tree(tree).children.len() {
                self.step()?;
                queue.push((self.tree(tree).children[index], depth + 1));
            }
        }
        Ok(levels)
    }

    fn layout_tree(&mut self, tree: TreeId) -> Result<(), Error> {
        let levels = self.levels_by_depth(tree)?;
        let mut overhangs = Overhangs::default();
        let mut ranks = Vec::with_capacity(levels.len());
        for level in &levels {
            let mut rank = Rank::default();
            for &member in level {
                self.step()?;
                let overhang = self.tree_decoration_overhang(member);
                if overhang != Overhang::default() {
                    overhangs.insert(member, overhang);
                }
                let height = self.tree_dimensions(member)[1];
                rank.height = go_max(rank.height, height);
                rank.above_center = go_max(rank.above_center, height / 2.0 + overhang.top);
                rank.below_center = go_max(rank.below_center, height / 2.0 + overhang.bottom);
            }
            ranks.push(rank);
        }

        let mut spacings = vec![0.0; levels.len()];
        let mut caption_pitches = HashMap::new();
        for (index, level) in levels.iter().enumerate().take(levels.len() - 1) {
            for &member in level {
                self.step()?;
                let (spacing, pitch) = self.spacing_to_children(member, ranks[index + 1].height)?;
                if pitch > 0.0 {
                    caption_pitches.insert(member, pitch);
                }
                spacings[index + 1] = go_max(spacings[index + 1], spacing);
            }
        }

        let mut bottom = (ranks[0].below_center - ranks[0].height / 2.0).ceil();
        for (index, level) in levels.iter().enumerate().skip(1) {
            let rank = &ranks[index];
            let top = bottom + spacings[index] + (rank.above_center - rank.height / 2.0).ceil();
            for &member in level {
                self.step()?;
                let node = self.tree(member).node;
                let center_offset = ((rank.height - self.tree_dimensions(member)[1]) / 2.0).round();
                let target = Point {
                    x: self.point(node)?.x,
                    y: top + center_offset,
                };
                self.move_tree_node_to(node, target)?;
                #[cfg(test)]
                super::tests::observe_layout_mutation(self, member);
            }
            bottom = top + rank.height + (rank.below_center - rank.height / 2.0).ceil();
        }

        for depth in (1..levels.len()).rev() {
            let next = levels.get(depth + 1).map_or(&[][..], Vec::as_slice);
            self.position_rank_x(&levels[depth], next, &caption_pitches, &overhangs)?;
        }
        self.check()
    }

    fn position_rank_x(
        &mut self,
        level: &[TreeId],
        next: &[TreeId],
        caption_pitches: &HashMap<TreeId, f64>,
        overhangs: &Overhangs,
    ) -> Result<(), Error> {
        let mut next_position = 0.0;
        let mut first_subsequent = 0;
        for (index, &member) in level.iter().enumerate() {
            self.step()?;
            let node = self.tree(member).node;
            let width = self.tree_dimensions(member)[0];
            if index > 0 {
                let prior = level[index - 1];
                let parent = self.tree(member).parent;
                if self.tree(prior).parent == parent {
                    let pitch = parent
                        .and_then(|id| caption_pitches.get(&id).copied())
                        .unwrap_or_default();
                    let prior_width = self.tree_dimensions(prior)[0];
                    next_position +=
                        go_max(0.0, pitch - (prior_width + width) / 2.0 - SIBLING_SPACING);
                }
            }
            let overhang = overhangs.at(member);
            next_position += overhang.left;
            let count = self.tree(member).children.len();
            if count == 0 {
                self.move_tree_node_to(
                    node,
                    Point {
                        x: next_position,
                        y: self.point(node)?.y,
                    },
                )?;
            } else {
                first_subsequent += count;
                let subsequent = &next[first_subsequent..];
                let before = self.total_children_spacing(member)?;
                self.space_children_evenly(member, overhangs)?;
                let shift = self.total_children_spacing(member)? - before;
                if shift > 0.0 {
                    self.shift_subsequent(subsequent, shift)?;
                }
                let center = self.children_center_x(member)?;
                let target = Point {
                    x: (center - width / 2.0).round(),
                    y: self.point(node)?.y,
                };
                self.move_tree_node_to(node, target)?;
                let shortfall = next_position - self.point(node)?.x;
                if shortfall > 0.0 {
                    self.offset_subtree(
                        member,
                        Point {
                            x: shortfall,
                            y: 0.0,
                        },
                    )?;
                    self.shift_subsequent(subsequent, shortfall)?;
                }
            }
            next_position = self.point(node)?.x + width + overhang.right + SIBLING_SPACING;
        }
        Ok(())
    }

    fn shift_subsequent(&mut self, children: &[TreeId], shift: f64) -> Result<(), Error> {
        for &child in children {
            self.step()?;
            self.offset_subtree(child, Point { x: shift, y: 0.0 })?;
        }
        Ok(())
    }

    pub(super) fn tree_dimensions(&self, tree: TreeId) -> [f64; 2] {
        let node = &self.arena.ordered_graph.nodes[self.tree(tree).node];
        [node.width, node.height]
    }

    fn children_center_x(&mut self, tree: TreeId) -> Result<f64, Error> {
        let count = self.tree(tree).children.len();
        if count == 0 {
            return Err(Error::InvalidGraph);
        }
        let mut center = 0.0;
        for index in 0..count {
            self.step()?;
            let child = self.tree(tree).children[index];
            let x = self.point(self.tree(child).node)?.x;
            center += x + self.tree_dimensions(child)[0] / 2.0;
        }
        Ok(center / count as f64)
    }

    fn total_children_spacing(&mut self, tree: TreeId) -> Result<f64, Error> {
        let mut spacing = 0.0;
        for index in 1..self.tree(tree).children.len() {
            self.step()?;
            let left = self.tree(tree).children[index - 1];
            let right = self.tree(tree).children[index];
            let left_end = self.point(self.tree(left).node)?.x + self.tree_dimensions(left)[0];
            spacing += self.point(self.tree(right).node)?.x - left_end;
        }
        Ok(spacing)
    }

    fn space_children_evenly(&mut self, tree: TreeId, overhangs: &Overhangs) -> Result<(), Error> {
        let count = self.tree(tree).children.len();
        let mut spacings = Vec::with_capacity(count);
        spacings.push(0.0);
        let mut largest = SIBLING_SPACING;
        for index in 1..count {
            self.step()?;
            let left = self.tree(tree).children[index - 1];
            let right = self.tree(tree).children[index];
            let left_end = self.contour_position(left, overhangs, true)?;
            let right_start = self.contour_position(right, overhangs, false)?;
            let spacing = right_start - left_end;
            largest = go_max(largest, spacing);
            spacings.push(spacing);
        }
        for index in 1..count {
            self.step()?;
            let shift = largest - spacings[index];
            if shift == 0.0 {
                continue;
            }
            let children = &self.tree(tree).children;
            if self.spacing_before(children[index - 1], children[index], overhangs)? + shift
                > 10.0 * SIBLING_SPACING
            {
                return Ok(());
            }
            if index + 1 < count {
                spacings[index + 1] -= shift;
            }
        }
        for (index, spacing) in spacings.into_iter().enumerate().skip(1) {
            self.step()?;
            let shift = largest - spacing;
            if shift > 0.0 {
                let child = self.tree(tree).children[index];
                self.offset_subtree(child, Point { x: shift, y: 0.0 })?;
            }
        }
        Ok(())
    }

    fn spacing_before(
        &mut self,
        left: TreeId,
        right: TreeId,
        overhangs: &Overhangs,
    ) -> Result<f64, Error> {
        let rights = self.level_contour(left, overhangs, true)?;
        let lefts = self.level_contour(right, overhangs, false)?;
        let mut minimum = lefts[0] - rights[0];
        for (left, right) in lefts.into_iter().zip(rights).skip(1) {
            self.step()?;
            minimum = go_min(minimum, left - right);
        }
        Ok(minimum)
    }

    fn level_contour(
        &mut self,
        tree: TreeId,
        overhangs: &Overhangs,
        right: bool,
    ) -> Result<Vec<f64>, Error> {
        let levels = self.levels_by_depth(tree)?;
        let mut contour = Vec::with_capacity(levels.len());
        for level in &levels {
            let member =
                if right { level.last() } else { level.first() }.ok_or(Error::InvalidGraph)?;
            self.point(self.tree(*member).node)?;
            self.step()?;
            contour.push(self.contour_position(*member, overhangs, right)?);
        }
        Ok(contour)
    }

    fn contour_position(
        &self,
        tree: TreeId,
        overhangs: &Overhangs,
        right: bool,
    ) -> Result<f64, Error> {
        let x = self.point(self.tree(tree).node)?.x;
        let overhang = overhangs.at(tree);
        Ok(if right {
            x + self.tree_dimensions(tree)[0] + overhang.right
        } else {
            x - overhang.left
        })
    }

    fn center_align_children(&mut self, tree: TreeId) -> Result<(), Error> {
        let children_center = self.children_center_x(tree)?;
        let node = self.tree(tree).node;
        let root_center = self.point(node)?.x + self.tree_dimensions(tree)[0] / 2.0;
        let shift = (root_center - children_center).round();
        for index in 0..self.tree(tree).children.len() {
            self.step()?;
            let child = self.tree(tree).children[index];
            self.offset_subtree(child, Point { x: shift, y: 0.0 })?;
        }
        self.check()
    }
}
