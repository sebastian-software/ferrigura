// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/nodeshape/{policy,shape}.go.

use super::{Direction, Error, GraphArena};
use crate::node_shape::D2ShapeKind;

impl GraphArena {
    pub(super) fn tree_side_ports(
        &self,
        node: usize,
        direction: Direction,
    ) -> Result<(usize, std::ops::Range<usize>), Error> {
        let (sides, centers) = match self.source_shape_kind(node) {
            D2ShapeKind::Table if self.node_state[node].table_columns != 0 => {
                return Err(Error::InvalidGraph);
            }
            D2ShapeKind::Table => ([3, 1, 3, 1], [1, 3, 5, 7]),
            D2ShapeKind::Step => ([3, 3, 3, 1], [1, 4, 7, 9]),
            D2ShapeKind::Callout => ([3, 3, 4, 3], [1, 4, 8, 11]),
            D2ShapeKind::Cloud | D2ShapeKind::Person => ([3, 2, 3, 2], [1, 3, 6, 8]),
            D2ShapeKind::Diamond => ([1, 1, 1, 1], [0, 1, 2, 3]),
            D2ShapeKind::C4Person => ([1, 3, 3, 3], [0, 2, 5, 7]),
            _ => ([3, 3, 3, 3], [1, 4, 7, 10]),
        };
        let side = match direction {
            Direction::Top => 0,
            Direction::Left => 1,
            Direction::Bottom => 2,
            Direction::Right => 3,
        };
        let first = sides[..side].iter().sum::<usize>();
        Ok((centers[side], first..first + sides[side]))
    }
}
