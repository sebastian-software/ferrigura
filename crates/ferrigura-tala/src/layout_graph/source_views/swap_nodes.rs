// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/swap.go.

use super::{
    GraphArena, ViewId,
    cluster_optimization::source_mul_add,
    overlap::{Facing, Side},
};
use crate::{Error, Point, geometry::Box};

pub(crate) const SWAP_NEIGHBORHOOD: usize = 6;

#[derive(Clone, Copy)]
struct Neighbor {
    index: usize,
    distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwapPositions {
    Plain,
    Aligned,
}

impl GraphArena {
    /// Selects the closest placed, movable siblings and returns them in
    /// their authored order. The source pass reuses its output storage.
    pub(crate) fn nearest_swap_candidates(
        &self,
        view: ViewId,
        node: usize,
        siblings: &[usize],
        limit: usize,
        candidates: &mut Vec<usize>,
    ) -> Result<(), Error> {
        candidates.clear();
        let Some(origin) = self.node_box(node)? else {
            return Ok(());
        };
        let limit = limit.min(SWAP_NEIGHBORHOOD);
        if limit == 0 {
            return Ok(());
        }
        let origin_center = center(origin);
        let mut closest = [Neighbor {
            index: 0,
            distance: 0.0,
        }; SWAP_NEIGHBORHOOD];
        let mut found = 0;
        for (index, &candidate) in siblings.iter().enumerate() {
            if candidate == node
                || self.node_state.get(candidate).is_none()
                || self.skip_swap_node(view, candidate)
            {
                continue;
            }
            let Some(body) = self.node_box(candidate)? else {
                continue;
            };
            let point = center(body);
            let [dx, dy] = [point.x - origin_center.x, point.y - origin_center.y];
            let distance = source_mul_add(dy, dy, dx * dx);
            let current = Neighbor {
                index,
                distance: if distance.is_nan() {
                    f64::INFINITY
                } else {
                    distance
                },
            };
            let mut slot = found;
            if found < limit {
                found += 1;
            } else if current.distance >= closest[limit - 1].distance {
                continue;
            } else {
                slot = limit - 1;
            }
            while slot > 0 && current.distance < closest[slot - 1].distance {
                closest[slot] = closest[slot - 1];
                slot -= 1;
            }
            closest[slot] = current;
        }
        let selected = &mut closest[..found];
        selected.sort_unstable_by_key(|neighbor| neighbor.index);
        candidates.extend(selected.iter().map(|entry| siblings[entry.index]));
        Ok(())
    }

    pub(crate) fn skip_swap_node(&self, view: ViewId, node: usize) -> bool {
        self.node_state[node].hierarchy.is_some()
            || self.ordered_graph.nodes[node].fixed_top_left.is_some()
            || self
                .node_to_tree(view)
                .is_some_and(|index| index.contains_key(&node))
    }

    /// Applies the geometry operation used inside a source swap transaction.
    /// Children are translated in the order of the live node's owning view.
    pub(crate) fn swap_node_positions(
        &mut self,
        first: usize,
        second: usize,
        method: SwapPositions,
    ) -> Result<(), Error> {
        let a = self.node_box(first)?.ok_or(Error::InvalidGraph)?;
        let b = self.node_box(second)?.ok_or(Error::InvalidGraph)?;
        let old = Point { x: a.x, y: a.y };
        if method == SwapPositions::Plain {
            self.move_node_to(first, Point { x: b.x, y: b.y })?;
            return self.move_node_to(second, old);
        }
        let facing = Facing::at(old, [a.width, a.height], b);
        if facing.horizontal.is_none() && facing.vertical.is_none() {
            return Ok(());
        }
        let position = Point {
            x: match facing.horizontal {
                Some(Side::Left) => b.right() - a.width,
                Some(Side::Right) => b.x,
                _ => a.x,
            },
            y: match facing.vertical {
                Some(Side::Top) => b.bottom() - a.height,
                Some(Side::Bottom) => b.y,
                _ => a.y,
            },
        };
        self.move_node_to(first, position)?;

        let current = self.node_state[second]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let position = Point {
            x: match facing.horizontal {
                Some(Side::Left) => a.x,
                Some(Side::Right) => a.right() - b.width,
                _ => current.x,
            },
            y: match facing.vertical {
                Some(Side::Top) => a.y,
                Some(Side::Bottom) => a.bottom() - b.height,
                _ => current.y,
            },
        };
        self.move_node_to(second, position)
    }
}

fn center(body: Box) -> Point {
    Point {
        x: source_mul_add(body.width, 0.5, body.x),
        y: source_mul_add(body.height, 0.5, body.y),
    }
}

#[cfg(test)]
mod ordered_tests;
#[cfg(test)]
mod tests;
