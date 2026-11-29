// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/stages.go (Prescale, scaleBasedOnEdges).

use std::collections::HashMap;

use crate::layout_graph::{
    Label,
    geometry::{go_max, go_min},
};
use crate::routing::SIDE_EDGE_SPACING;

const FONT_SIZES: [i32; 7] = [13, 14, 16, 20, 24, 28, 32];

pub(super) struct Node<'a> {
    pub width: &'a mut f64,
    pub height: &'a mut f64,
    pub aspect_ratio_one: bool,
    pub table_or_class: bool,
    pub has_fixed_geometry: bool,
    pub font_size: &'a mut Option<i32>,
    pub label: Option<&'a mut Label>,
}

impl Node<'_> {
    pub(super) fn apply(self, own_slot: usize, adjacent: impl Iterator<Item = usize>) {
        if self.aspect_ratio_one {
            let side = go_max(*self.width, *self.height);
            *self.width = side;
            *self.height = side;
        }
        self.scale_based_on_edges(own_slot, adjacent.peekable());
    }

    fn scale_based_on_edges(
        self,
        own_slot: usize,
        mut adjacent: std::iter::Peekable<impl Iterator<Item = usize>>,
    ) {
        if self.has_fixed_geometry || self.table_or_class || adjacent.peek().is_none() {
            return;
        }
        let mut edge_counts = HashMap::<usize, u32>::new();
        for neighbor in adjacent {
            if neighbor != own_slot {
                *edge_counts.entry(neighbor).or_default() += 1;
            }
        }
        let mut total_edges = 0;
        let mut edges_per_side = 0;
        for count in edge_counts.values().copied() {
            total_edges += count;
            edges_per_side = edges_per_side.max(count);
        }
        let sides = u32::try_from(edge_counts.len().min(4)).expect("at most four sides");
        if sides > 0 {
            edges_per_side = edges_per_side.max(total_edges.div_ceil(sides));
        }
        if edges_per_side == 1 {
            return;
        }
        let mut min_length = (f64::from(edges_per_side) + 1.0) * SIDE_EDGE_SPACING;
        if min_length < go_min(*self.width, *self.height) {
            return;
        }

        let (mut x_ratio, mut y_ratio) = (1.0, 1.0);
        if self.aspect_ratio_one {
            if *self.width < min_length {
                x_ratio = min_length / *self.width;
                y_ratio = min_length / *self.height;
                *self.width = min_length;
                *self.height = min_length;
            }
        } else {
            if *self.width < min_length {
                x_ratio = min_length / *self.width;
                *self.width = min_length;
            }
            if *self.height < min_length {
                y_ratio = min_length / *self.height;
                *self.height = min_length;
            }
        }
        let Some(font_size) = self.font_size else {
            return;
        };
        let min_ratio = go_min(x_ratio, y_ratio);
        let mut best_ratio = 1.0;
        let mut best_font = *font_size;
        let mut closest_distance = f64::INFINITY;
        for size in FONT_SIZES {
            let font_ratio = f64::from(size) / f64::from(*font_size);
            let distance = (font_ratio - min_ratio).abs();
            if distance < closest_distance {
                best_font = size;
                closest_distance = distance;
                best_ratio = font_ratio;
            }
        }
        if best_ratio > min_ratio {
            min_length = (min_length * best_ratio / min_ratio).ceil();
            if *self.width < min_length {
                *self.width = min_length;
            }
            if *self.height < min_length {
                *self.height = min_length;
            }
        }
        *font_size = best_font;
        if let Some(label) = self.label {
            label.width = (label.width * best_ratio).ceil();
            label.height = (label.height * best_ratio).ceil();
        }
    }
}

#[cfg(test)]
mod tests;
