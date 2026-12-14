//! The native layout of a mindmap in the default rendering
//! (`docs/diagrams/mindmap.md#default-look`, `docs/decisions/0023-the-default-rendering.md`).
//!
//! The root stands in the middle. Branches run clockwise in source order, down the right side and
//! up the left. The split balances the heights of the two sides. Within a branch, each subtree
//! takes the space of its measured nodes and its children, which grow outward in source order.
//! Layout and routing are deterministic (decision 0018).

use std::collections::HashMap;

use crate::unified::data::LayoutData;
use crate::unified::geom::Point;

/// The minimum gap between the root's outer side and its branches' inner sides.
const ROOT_GAP: f64 = 108.0;

/// The maximum rise over the root gap, which can grow to fit a tall diagram.
const ROOT_SLOPE: f64 = 3.0;

/// The gap between a node's outer side and its children's measured inner sides, below the root.
const LEVEL_GAP: f64 = 59.0;

/// The gap between the boxes of two branches of the root on one side.
const BRANCH_GAP: f64 = 38.0;

/// The height reserved for a branch whose measured subtree is shorter.
const BRANCH_ROW: f64 = 60.0;

/// The minimum vertical space reserved for a node below a branch.
const DESCENDANT_ROW: f64 = 44.0;

/// The vertical space between measured nodes taller than their usual row.
const SIBLING_GAP: f64 = 10.0;

/// How much more padding the root has than its shape gives it.
pub const ROOT_PADDING: f64 = 5.0;

/// How much less padding a node below a branch has than its shape gives it.
pub const LEAF_PADDING: f64 = 6.0;

/// The least padding of a node below a branch.
pub const MIN_PADDING: f64 = 6.0;

/// Gives the nodes the padding of their depth, before they are measured: the root more than its
/// shape gives it, the root's branches what their shapes give them, and the nodes below a branch
/// less, so that a node's size says how far from the center it stands.
pub fn pad_by_depth(data: &mut LayoutData) {
    let index = indices(data);
    let mut depths = vec![0_usize; data.nodes.len()];
    // The edges are in pre-order, so a parent's depth is known before its children's.
    for edge in &data.edges {
        if let (Some(&parent), Some(&child)) =
            (index.get(edge.start.as_str()), index.get(edge.end.as_str()))
        {
            depths[child] = depths[parent] + 1;
        }
    }
    for (node, depth) in data.nodes.iter_mut().zip(depths) {
        node.padding = match depth {
            0 => node.padding + ROOT_PADDING,
            1 => node.padding,
            _ => (node.padding - LEAF_PADDING).max(MIN_PADDING),
        };
    }
}

/// A subtree laid out on its own, from the top of its box: its height, the offset of its node's
/// center from its top, and the tops of its children relative to its top.
#[derive(Debug, Clone, Default)]
struct Block {
    height: f64,
    anchor: f64,
    tops: Vec<f64>,
}

/// The tree of a mindmap's layout data: the root and each node's children in the order of the text,
/// as indices into the nodes, and the nodes' measured sizes.
struct Tree {
    root: usize,
    children: Vec<Vec<usize>>,
    sizes: Vec<(f64, f64)>,
}

impl Tree {
    /// The tree of the data, or `None` when its edges do not form one tree.
    fn of(data: &LayoutData) -> Option<Self> {
        let index = indices(data);
        let mut children = vec![Vec::new(); data.nodes.len()];
        let mut has_parent = vec![false; data.nodes.len()];
        // The DB generates the edges in pre-order, so each node's children come in the order of the
        // text.
        for edge in &data.edges {
            let (Some(&parent), Some(&child)) =
                (index.get(edge.start.as_str()), index.get(edge.end.as_str()))
            else {
                return None;
            };
            if has_parent[child] || parent == child {
                return None;
            }
            has_parent[child] = true;
            children[parent].push(child);
        }
        let mut roots = has_parent.iter().enumerate().filter(|(_, has)| !**has);
        let (root, _) = roots.next()?;
        if roots.next().is_some() {
            return None;
        }
        let sizes = data
            .nodes
            .iter()
            .map(|node| (node.width.unwrap_or(0.0), node.height.unwrap_or(0.0)))
            .collect();
        Some(Self {
            root,
            children,
            sizes,
        })
    }

    /// The block of a node's subtree, including its row and the stack of its children's blocks.
    fn block(&self, node: usize, min_height: f64, blocks: &mut [Block]) {
        for &child in &self.children[node] {
            let child_height = self.sizes[child].1;
            self.block(
                child,
                DESCENDANT_ROW.max(child_height + SIBLING_GAP),
                blocks,
            );
        }
        blocks[node] = stack(
            &self.children[node],
            self.sizes[node].1.max(min_height),
            blocks,
        );
    }
}

fn indices(data: &LayoutData) -> HashMap<&str, usize> {
    data.nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect()
}

/// Stacks the child blocks and places the node's row between the first and last child centers.
/// The block covers both the children and the row.
fn stack(children: &[usize], height: f64, blocks: &[Block]) -> Block {
    let (Some(&first), Some(&last)) = (children.first(), children.last()) else {
        return Block {
            height,
            anchor: height / 2.0,
            tops: Vec::new(),
        };
    };
    let mut tops = Vec::with_capacity(children.len());
    let mut y = 0.0;
    for &child in children {
        tops.push(y);
        y += blocks[child].height;
    }
    let first_center = tops[0] + blocks[first].anchor;
    let last_center = tops[tops.len() - 1] + blocks[last].anchor;
    let center = (first_center + last_center) / 2.0;
    let top = (center - height / 2.0).min(0.0);
    let bottom = (center + height / 2.0).max(y);
    for t in &mut tops {
        *t -= top;
    }
    Block {
        height: bottom - top,
        anchor: center - top,
        tops,
    }
}

/// The height of one side of the root that holds `branches`.
fn side_height(branches: &[usize], blocks: &[Block]) -> f64 {
    let gaps = branches.len().saturating_sub(1) as f64 * BRANCH_GAP;
    branches.iter().map(|&b| blocks[b].height).sum::<f64>() + gaps
}

/// How many of the root's branches, in the order of the text, go to the right: the split that makes
/// the taller side the least tall, and of those the one that puts more on the right.
fn split(branches: &[usize], blocks: &[Block]) -> usize {
    let mut best = (f64::INFINITY, branches.len());
    for count in (0..=branches.len()).rev() {
        let (right, left) = branches.split_at(count);
        let tallest = side_height(right, blocks).max(side_height(left, blocks));
        if tallest < best.0 - 1e-9 {
            best = (tallest, count);
        }
    }
    best.1
}

/// Places the nodes around the root and gives each edge its cubic Bézier controls.
/// Returns `false` when the edges do not form one tree.
pub fn lay_out(data: &mut LayoutData) -> bool {
    let Some(tree) = Tree::of(data) else {
        return false;
    };
    let mut blocks = vec![Block::default(); data.nodes.len()];
    let branches = &tree.children[tree.root];
    for &branch in branches {
        tree.block(branch, BRANCH_ROW, &mut blocks);
    }
    let count = split(branches, &blocks);
    let (right, left) = branches.split_at(count);
    let right = right.to_vec();
    let left = left.iter().rev().copied().collect();

    let mut placed = Placed {
        centers: vec![None; data.nodes.len()],
        sides: vec![1.0; data.nodes.len()],
    };
    placed.centers[tree.root] = Some(Point::new(0.0, 0.0));
    // The left side reads from bottom to top. Center each side by its full stack.
    let sides = [(1.0, right), (-1.0, left)].map(|(side, list)| {
        let mut top = -side_height(&list, &blocks) / 2.0;
        let tops: Vec<_> = list
            .into_iter()
            .map(|branch| {
                let item = (branch, top);
                top += blocks[branch].height + BRANCH_GAP;
                item
            })
            .collect();
        (side, tops)
    });
    let rise = sides
        .iter()
        .flat_map(|(_, tops)| tops)
        .map(|&(branch, top)| (top + blocks[branch].anchor).abs())
        .fold(0.0, f64::max);
    let (root_width, root_height) = tree.sizes[tree.root];
    let gap = ROOT_GAP.max(rise / ROOT_SLOPE);
    for (side, tops) in sides {
        let near = side * (root_width / 2.0 + gap);
        for (branch, top) in tops {
            placed.place(&tree, &blocks, branch, top, near, side);
        }
    }

    let Some(centers) = placed.centers.into_iter().collect::<Option<Vec<_>>>() else {
        return false;
    };
    for (node, center) in data.nodes.iter_mut().zip(&centers) {
        node.x = Some(center.x);
        node.y = Some(center.y);
    }

    let index = indices(data);
    let lines: Vec<_> = data
        .edges
        .iter()
        .map(|edge| {
            let (parent, child) = (index[edge.start.as_str()], index[edge.end.as_str()]);
            let (from, to) = (centers[parent], centers[child]);
            let side = placed.sides[child];
            let outer = from.x + side * tree.sizes[parent].0 / 2.0;
            let inner = to.x - side * tree.sizes[child].0 / 2.0;
            let child_node = &data.nodes[child];
            // Run under filled shapes so curves meet even an irregular outline. Text-only leaves
            // take their endpoint at the inner edge of the measured padding.
            let end = if child_node.node_type.as_deref() == Some("mindmapLeaf") {
                inner
            } else if child_node.node_type.as_deref() == Some("mindmapBranch") {
                inner + side * 5.0
            } else {
                to.x
            };
            let end = Point::new(end, to.y);
            let parent_node = &data.nodes[parent];
            if parent == tree.root {
                // Evaluate tanh with the same math on native and WebAssembly targets.
                let offset = (to.y - from.y) / 95.0;
                let decay = ferrigura_jsmath::pow(std::f64::consts::E, -2.0 * offset.abs());
                let anchor = from.y
                    + offset.signum() * (1.0 - decay) / (1.0 + decay)
                        * 21.0_f64.min(root_height / 3.0);
                let start = if parent_node.node_type.as_deref() == Some("mindmapRoot") {
                    outer - side * 10.0
                } else {
                    from.x
                };
                [
                    Point::new(start, anchor),
                    Point::new(outer + side * (gap * 53.0 / ROOT_GAP), anchor),
                    Point::new(inner - side * (gap * 60.0 / ROOT_GAP), to.y),
                    end,
                ]
            } else {
                let start = if parent_node.node_type.as_deref() == Some("mindmapBranch") {
                    outer - side * 4.0
                } else {
                    from.x
                };
                [
                    Point::new(start, from.y),
                    Point::new(outer + side * 39.0, from.y),
                    Point::new(inner - side * 30.0, to.y),
                    end,
                ]
            }
        })
        .collect();
    for (edge, points) in data.edges.iter_mut().zip(lines) {
        edge.points = points.to_vec();
        edge.cubic_route = true;
    }
    true
}

/// The centers of the placed nodes, and the side of the root each one grows to.
struct Placed {
    centers: Vec<Option<Point>>,
    sides: Vec<f64>,
}

impl Placed {
    /// Places the subtree of `node` with its block's top at `top` and its node's inner side at
    /// `near`, growing towards `side` (1 to the right, -1 to the left).
    fn place(
        &mut self,
        tree: &Tree,
        blocks: &[Block],
        node: usize,
        top: f64,
        near: f64,
        side: f64,
    ) {
        let width = tree.sizes[node].0;
        let block = &blocks[node];
        self.centers[node] = Some(Point::new(near + side * width / 2.0, top + block.anchor));
        self.sides[node] = side;
        let far = near + side * (width + LEVEL_GAP);
        for (&child, &child_top) in tree.children[node].iter().zip(&block.tops) {
            self.place(tree, blocks, child, top + child_top, far, side);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(height: f64) -> Block {
        Block {
            height,
            anchor: height / 2.0,
            tops: Vec::new(),
        }
    }

    #[test]
    fn the_split_evens_the_sides_and_favors_the_right() {
        // Two equal branches: one on each side.
        let blocks = vec![leaf(40.0), leaf(40.0)];
        assert_eq!(split(&[0, 1], &blocks), 1);
        // Three equal branches: two on the right.
        let blocks = vec![leaf(40.0), leaf(40.0), leaf(40.0)];
        assert_eq!(split(&[0, 1, 2], &blocks), 2);
        // A tall first branch stands alone on its side.
        let blocks = vec![leaf(200.0), leaf(40.0), leaf(40.0), leaf(40.0)];
        assert_eq!(split(&[0, 1, 2, 3], &blocks), 1);
        // One branch goes right.
        assert_eq!(split(&[0], &[leaf(40.0)]), 1);
    }

    #[test]
    fn a_node_taller_than_its_children_keeps_its_block() {
        let blocks = vec![leaf(10.0), leaf(10.0)];
        let block = stack(&[0, 1], 60.0, &blocks);
        assert_eq!(block.height, 60.0);
        assert_eq!(block.anchor, 30.0);
        assert_eq!(block.tops, vec![20.0, 30.0]);
    }
}
