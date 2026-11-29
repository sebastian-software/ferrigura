// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/centered_branches.go.

use super::MAX_GRAPH_SIZE;
use crate::Point;
use crate::layout_graph::leaf_clusters::NODE_GAP;
use crate::ovg_seed::MIN_PORT_CLEARANCE;

const BRANCH_GAP: f64 = 42.0;

pub(super) struct BranchNode {
    cross_size: f64,
    depth_size: f64,
    old_cross: f64,
    old_depth: f64,
    pub(super) cross: f64,
    pub(super) depth: f64,
    pub(super) incoming: usize,
    pub(super) next: Vec<usize>,
    visited: bool,
}

impl BranchNode {
    pub(super) fn new(cross_size: f64, depth_size: f64, old_cross: f64, old_depth: f64) -> Self {
        Self {
            cross_size,
            depth_size,
            old_cross,
            old_depth,
            cross: 0.0,
            depth: 0.0,
            incoming: 0,
            next: Vec::new(),
            visited: false,
        }
    }

    pub(super) fn old_depth(&self) -> f64 {
        self.old_depth
    }

    pub(super) fn old_end(&self) -> f64 {
        self.old_depth + self.depth_size
    }

    pub(super) fn left(&self) -> f64 {
        self.cross - (self.cross_size / 2.0).floor()
    }

    pub(super) fn end(&self) -> f64 {
        self.depth + self.depth_size
    }

    fn side_toward(&self, other: &Self) -> f64 {
        let left = self.left();
        if other.cross > self.cross {
            left + self.cross_size
        } else {
            left
        }
    }

    pub(super) fn route_to(
        &self,
        other: &Self,
        point: impl Fn(f64, f64) -> Point,
    ) -> Option<Vec<Point>> {
        if self.cross == other.cross {
            Some(vec![
                point(self.cross, self.end()),
                point(other.cross, other.depth),
            ])
        } else if self.next.len() > 1 && other.incoming == 1 {
            let mut depth = midpoint(self.depth, self.depth_size);
            if self.incoming > 1 {
                if self.depth_size < 48.0 {
                    return None;
                }
                depth += 14.0;
            }
            Some(vec![
                point(self.side_toward(other), depth),
                point(other.cross, depth),
                point(other.cross, other.depth),
            ])
        } else if other.incoming > 1 && self.next.len() == 1 {
            let mut depth = midpoint(other.depth, other.depth_size);
            if other.next.len() > 1 {
                if other.depth_size < 48.0 {
                    return None;
                }
                depth -= 14.0;
            }
            Some(vec![
                point(self.cross, self.end()),
                point(self.cross, depth),
                point(other.side_toward(self), depth),
            ])
        } else {
            None
        }
    }
}

pub(super) fn midpoint(origin: f64, length: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        length.mul_add(0.5, origin)
    } else {
        origin + length / 2.0
    }
}

#[derive(Default)]
pub(super) struct BranchBlock {
    members: Vec<usize>,
    pub(super) left: f64,
    right: f64,
    pub(super) height: f64,
}

impl BranchBlock {
    fn add(&mut self, child: Self, cross: f64, depth: f64, nodes: &mut [BranchNode]) {
        for &node in &child.members {
            nodes[node].cross += cross;
            nodes[node].depth += depth;
        }
        self.members.extend(child.members);
        self.left = self.left.min(cross + child.left);
        self.right = self.right.max(cross + child.right);
        self.height = self.height.max(depth + child.height);
    }
}

pub(super) struct BranchLayout<'a> {
    nodes: &'a mut [BranchNode],
    unbalanced: bool,
}

impl<'a> BranchLayout<'a> {
    pub(super) fn compose(
        nodes: &'a mut [BranchNode],
        distinct_nodes: usize,
    ) -> Option<BranchBlock> {
        let mut roots = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.incoming == 0);
        let (root, _) = roots.next()?;
        if roots.next().is_some() {
            return None;
        }
        let mut layout = Self {
            nodes,
            unbalanced: false,
        };
        let (block, end) = layout.series(root)?;
        (end.is_none()
            && layout.unbalanced
            && block.members.len() == distinct_nodes
            && block.height <= MAX_GRAPH_SIZE
            && block.right - block.left <= MAX_GRAPH_SIZE)
            .then_some(block)
    }

    // Walk each arm to its first join. Only closed regions with disjoint
    // arms feeding one shared join can form a block.
    fn series(&mut self, mut node: usize) -> Option<(BranchBlock, Option<usize>)> {
        let mut block = BranchBlock::default();
        loop {
            let current = &mut self.nodes[node];
            if current.visited {
                return None;
            }
            current.visited = true;
            let half = (current.cross_size / 2.0).floor();
            let child = BranchBlock {
                members: vec![node],
                left: -half,
                right: current.cross_size - half,
                height: current.depth_size,
            };
            let depth = if block.members.is_empty() {
                block.height
            } else {
                block.height + BRANCH_GAP
            };
            block.add(child, 0.0, depth, self.nodes);
            match self.nodes[node].next.as_slice() {
                [] => return Some((block, None)),
                [next] => {
                    node = *next;
                    if self.nodes[node].incoming > 1 {
                        return Some((block, Some(node)));
                    }
                }
                next => {
                    let mut next = next.to_vec();
                    next.sort_by(|&a, &b| {
                        self.nodes[a]
                            .old_cross
                            .partial_cmp(&self.nodes[b].old_cross)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    let mut arms = Vec::with_capacity(next.len());
                    let mut end = None;
                    for next in next {
                        if self.nodes[next].incoming != 1 {
                            return None;
                        }
                        let (arm, stop) = self.series(next)?;
                        let stop = stop?;
                        if end.is_some_and(|end| end != stop) {
                            return None;
                        }
                        arms.push(arm);
                        end = Some(stop);
                    }
                    let end = end?;
                    if self.nodes[end].incoming != arms.len() {
                        return None;
                    }
                    self.place_arms(&mut block, arms, node, end);
                    node = end;
                }
            }
        }
    }

    fn place_arms(
        &mut self,
        block: &mut BranchBlock,
        arms: Vec<BranchBlock>,
        start: usize,
        end: usize,
    ) {
        let height = arms.iter().map(|arm| arm.height).fold(0.0, f64::max);
        let clearance = (self.nodes[start].cross_size.max(self.nodes[end].cross_size) / 2.0).ceil()
            + MIN_PORT_CLEARANCE;
        let separation =
            |left: usize, right: usize| arms[left].right - arms[right].left + BRANCH_GAP;
        let offsets = if arms.len() == 2 {
            let offset = clearance.max((separation(0, 1) / 2.0).ceil());
            [-offset, offset, 0.0]
        } else {
            [
                -clearance.max(separation(0, 1).ceil()),
                0.0,
                clearance.max(separation(1, 2).ceil()),
            ]
        };
        let top = block.height + BRANCH_GAP;
        for (arm, cross) in arms.into_iter().zip(offsets) {
            if arm.height < height {
                let first = &self.nodes[arm.members[0]];
                let last = &self.nodes[*arm.members.last().expect("nonempty branch arm")];
                let above = first.old_depth - self.nodes[start].old_end();
                let below = self.nodes[end].old_depth - last.old_end();
                self.unbalanced |= (above - below).abs() > NODE_GAP;
            }
            let depth = top + ((height - arm.height) / 2.0).floor();
            block.add(arm, cross, depth, self.nodes);
        }
    }
}
