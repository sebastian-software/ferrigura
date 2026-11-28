// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/loops/loops.go (RouteSelected, reserveFrozenCorners).

use super::{
    Corner, LAYOUT_STROKE_WIDTH, NodeGeometry, Point, RoutedLabel, corner_route, next_loop_offsets,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoopOrderEntry {
    pub(crate) index: usize,
    pub(crate) arrows: [bool; 2],
    pub(crate) label_dimensions: [f64; 2],
}

pub(super) fn order_loop_edges(
    entries: impl IntoIterator<Item = LoopOrderEntry>,
) -> Vec<LoopOrderEntry> {
    let rank = |[source, target]: [bool; 2]| match (source, target) {
        (true, false) | (false, true) => 0,
        (true, true) => 1,
        (false, false) => 2,
    };
    let mut ordered = entries.into_iter().collect::<Vec<_>>();
    ordered.sort_by(|a, b| {
        if a.arrows != b.arrows {
            return rank(a.arrows).cmp(&rank(b.arrows));
        }
        let area = |[width, height]: [f64; 2]| width * height;
        area(a.label_dimensions)
            .partial_cmp(&area(b.label_dimensions))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ordered
}

#[derive(Default)]
struct CornerReservation {
    offsets: [f64; 2],
    arrows: Option<[bool; 2]>,
}

pub(crate) fn plan_selected_rectangle_loops<'a>(
    node: &NodeGeometry,
    requested: impl IntoIterator<Item = LoopOrderEntry>,
    retained: impl IntoIterator<Item = (&'a [Point], Option<RoutedLabel>)>,
) -> Vec<(usize, [Point; 5])> {
    let corners = Corner::PORT_ORDER;
    let ports = corners.map(|corner| {
        let [first, _, _, _, last] = corner_route(node, corner, [0.0; 2]);
        [first, last]
    });
    let mut available: [CornerReservation; 4] = std::array::from_fn(|_| Default::default());
    for (path, label) in retained {
        let [minimum, maximum] = route_bounds(path, label);
        for ((corner, [first, last]), reservation) in
            corners.into_iter().zip(ports).zip(&mut available)
        {
            // Use each corner's two ports and the retained route's complete
            // bounds, including its caption. Retained geometry contributes
            // offsets without claiming an arrowhead class.
            let (horizontal, vertical) = match corner {
                Corner::TopLeft => (first.x - minimum.x, last.y - minimum.y),
                Corner::TopRight => (maximum.x - last.x, first.y - minimum.y),
                Corner::BottomLeft => (last.x - minimum.x, maximum.y - first.y),
                Corner::BottomRight => (maximum.x - first.x, maximum.y - last.y),
            };
            if horizontal > 0.0 && vertical > 0.0 {
                reservation.offsets[0] = reservation.offsets[0].max(horizontal);
                reservation.offsets[1] = reservation.offsets[1].max(vertical);
            }
        }
    }

    order_loop_edges(requested)
        .into_iter()
        .map(|entry| {
            let slot = available
                .iter()
                .position(|reservation| reservation.arrows == Some(entry.arrows))
                .or_else(|| {
                    available
                        .iter()
                        .position(|reservation| reservation.arrows.is_none())
                })
                .expect("four corners for the four measured arrowhead pairs");
            let reservation = &mut available[slot];
            let points = corner_route(node, corners[slot], reservation.offsets);
            reservation.offsets = next_loop_offsets(points, entry.label_dimensions);
            reservation.arrows = Some(entry.arrows);
            (entry.index, points)
        })
        .collect()
}

fn route_bounds(path: &[Point], caption: Option<RoutedLabel>) -> [Point; 2] {
    let mut minimum = Point {
        x: f64::INFINITY,
        y: f64::INFINITY,
    };
    let mut maximum = Point {
        x: f64::NEG_INFINITY,
        y: f64::NEG_INFINITY,
    };
    let mut include = |point: Point| {
        minimum.x = minimum.x.min(point.x);
        minimum.y = minimum.y.min(point.y);
        maximum.x = maximum.x.max(point.x);
        maximum.y = maximum.y.max(point.y);
    };
    for &point in path {
        include(point);
    }
    if let Some(caption) = caption
        && let Some(top_left) = caption.top_left(path, LAYOUT_STROKE_WIDTH)
    {
        include(top_left);
        include(Point {
            x: top_left.x + caption.width,
            y: top_left.y + caption.height,
        });
    }
    [minimum, maximum].map(|point| Point {
        x: point.x.round(),
        y: point.y.round(),
    })
}

#[cfg(test)]
mod tests;
