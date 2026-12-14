//! Align simple grids and tighten empty corridors after TALA routing.

mod grid;

use crate::unified::pipeline::Measured;

// Two adjacent boxes keep at least the default root spacing. Preserve a
// full turn on each side of a bend and breathing room around each caption.
const BOX_GUTTER: f64 = crate::design::ROOT_SPACING / 2.0;
const TURN_GUTTER: f64 = crate::design::TURN_ROOM / 2.0;
const CAPTION_GUTTER: f64 = 8.0;

#[derive(Default)]
struct Axis(Vec<(f64, f64)>);

impl Axis {
    fn protect(&mut self, center: f64, radius: f64) {
        self.0.push((center - radius, center + radius));
    }

    /// Keep up to twelve extra units beyond the protected gutters.
    /// Each stop stores the cumulative translation of everything to its right.
    fn finish(mut self) -> impl Fn(f64) -> f64 {
        self.0.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut right = self.0.first().map_or(0.0, |band| band.1);
        let mut shift = 0.0;
        let mut stops = Vec::new();
        for (start, end) in self.0 {
            if start > right {
                let gap = start - right;
                shift += (gap - (gap / 3.0).min(12.0)).floor();
                stops.push((start, shift));
            }
            right = right.max(end);
        }
        move |value| {
            let count = stops.partition_point(|&(start, _)| start <= value);
            if count == 0 {
                value
            } else {
                value - stops[count - 1].1
            }
        }
    }
}

pub(super) fn compact(measured: &mut Measured) -> bool {
    // Only rectilinear segments survive independent, piecewise translations
    // of their endpoints. Preserve the entire drawing for other routes.
    let data = &mut measured.data;
    if data.edges.iter().any(|edge| {
        edge.cubic_route
            || edge
                .points
                .windows(2)
                .any(|p| p[0].x != p[1].x && p[0].y != p[1].y)
    }) {
        return false;
    }
    let mut x = Axis::default();
    let mut y = Axis::default();
    for node in &data.nodes {
        x.protect(
            node.x.unwrap_or_default(),
            node.width.unwrap_or_default() / 2.0 + BOX_GUTTER,
        );
        y.protect(
            node.y.unwrap_or_default(),
            node.height.unwrap_or_default() / 2.0 + BOX_GUTTER,
        );
    }
    for edge in &data.edges {
        if let (Some(cx), Some(cy)) = (edge.x, edge.y) {
            x.protect(cx, edge.width.unwrap_or_default() / 2.0 + CAPTION_GUTTER);
            y.protect(cy, edge.height.unwrap_or_default() / 2.0 + CAPTION_GUTTER);
        }
        for point in &edge.points {
            x.protect(point.x, TURN_GUTTER);
            y.protect(point.y, TURN_GUTTER);
        }
    }
    let x = x.finish();
    let y = y.finish();
    for node in &mut data.nodes {
        node.x = node.x.map(&x);
        node.y = node.y.map(&y);
    }
    for edge in &mut data.edges {
        edge.x = edge.x.map(&x);
        edge.y = edge.y.map(&y);
        for point in &mut edge.points {
            point.x = x(point.x);
            point.y = y(point.y);
        }
    }
    // Compare the grid against the already shortened routes.
    grid::align(data).is_some()
}

#[cfg(test)]
mod tests {
    use super::Axis;

    #[test]
    fn only_empty_bands_contract_and_shared_ports_move_together() {
        let mut axis = Axis::default();
        // Insert in reverse order. A label spans two overlapping bands.
        axis.protect(200.0, 20.0);
        axis.protect(110.0, 10.0);
        axis.protect(95.0, 15.0);
        axis.protect(0.0, 20.0);
        let x = axis.finish();
        // Both 60-unit gaps become 12. Everything in a band translates rigidly.
        assert_eq!(x(-20.0), -20.0);
        assert_eq!(x(80.0), 32.0);
        assert_eq!(x(120.0) - x(80.0), 40.0);
        assert_eq!(x(200.0), 104.0);
        assert_eq!(x(220.0) - x(180.0), 40.0);
    }
}
