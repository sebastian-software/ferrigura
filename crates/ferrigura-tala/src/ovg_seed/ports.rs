// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go.

use crate::node_shape::PortShape;

impl PortShape {
    pub(super) fn port_indices(
        self,
        orientation: super::slingshot::Orientation,
    ) -> impl Iterator<Item = usize> {
        use super::slingshot::Orientation::*;
        let sides: &[usize] = match orientation {
            TopLeft => &[0, 1],
            TopRight => &[0, 3],
            BottomLeft => &[2, 1],
            BottomRight => &[2, 3],
            Top => &[0],
            Left => &[1],
            Bottom => &[2],
            Right => &[3],
            Overlap => &[],
        };
        let counts = self.side_counts();
        sides.iter().flat_map(move |&side| {
            let start = counts[..side].iter().sum::<usize>();
            start..start + counts[side]
        })
    }
}

#[cfg(test)]
mod tests;
