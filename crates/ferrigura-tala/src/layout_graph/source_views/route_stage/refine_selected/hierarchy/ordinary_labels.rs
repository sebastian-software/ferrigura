// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/selected_label_clearance.go.

use super::*;
use crate::{
    layout_graph::source_views::{decorations::outside_position, route_stage::shortcut::bends},
    ovg_seed::flat_search::{Rectangle, SourceFanFace as Face},
};

const LABEL_PADDING: f64 = 5.0;

impl GraphArena {
    pub(in crate::layout_graph::source_views::route_stage::refine_selected) fn refine_source_ordinary_labels(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        if self.skips_source_ordinary_label_routes(view) {
            return check_cancel(cancellation);
        }
        let graph = self.view(view);
        let mut nodes = Vec::new();
        for &node in &graph.nodes {
            nodes.push(Ink::body(self.node_box(node)?.ok_or(Error::InvalidGraph)?));
            if let Some(caption) = self.ordinary_node_caption(node, false)? {
                nodes.push(Ink::text(caption));
            }
        }
        let slots = graph.edges.clone();
        let mut ink = Vec::new();
        for &edge in &slots {
            let Some(current) = self.edge_label_ink(edge, self.selected_route(edge))? else {
                return check_cancel(cancellation);
            };
            ink.push(current);
        }
        for loops in [true, false] {
            for (index, &edge) in slots.iter().enumerate() {
                check_cancel(cancellation)?;
                let record = &self.ordered_graph.edges[edge];
                if (record.from == record.to) != loops {
                    continue;
                }
                let candidates = if loops {
                    self.label_loop_corners(edge)?
                } else {
                    self.label_port_lanes(edge)?
                };
                if candidates.is_empty() {
                    continue;
                }
                let mut obstacles = nodes.clone();
                for (other, paint) in ink.iter().enumerate() {
                    if other != index {
                        obstacles.extend_from_slice(paint);
                    }
                }
                let mut best = None;
                let (mut best_gain, mut best_length) = (0, f64::INFINITY);
                for candidate in candidates {
                    check_cancel(cancellation)?;
                    let Some(paint) = self.edge_label_ink(edge, &candidate)? else {
                        continue;
                    };
                    let gain = text_clearance_gain(&ink[index], &paint, &obstacles);
                    let trial_length = length(&candidate);
                    if gain > 0
                        && (gain > best_gain || gain == best_gain && trial_length < best_length)
                    {
                        best = Some((candidate, paint));
                        best_gain = gain;
                        best_length = trial_length;
                    }
                }
                if let Some((candidate, paint)) = best {
                    self.edge_routes.insert(edge, candidate);
                    ink[index] = paint;
                }
            }
        }
        check_cancel(cancellation)
    }

    fn ordinary_node_caption(&self, node: usize, outside: bool) -> Result<Option<Box>, Error> {
        let Some(label) = &self.ordered_graph.nodes[node].label else {
            return Ok(None);
        };
        let Some(position) = self
            .label_position(node)
            .filter(|&position| position != 0 && (!outside || outside_position(position)))
        else {
            return Ok(None);
        };
        Ok(Some(
            self.source_label_host(node)?
                .caption_box(position, [label.width, label.height]),
        ))
    }

    pub(super) fn edge_label_ink(
        &self,
        edge: usize,
        points: &[Point],
    ) -> Result<Option<Vec<Ink>>, Error> {
        let labels = self.selected_lane_text(edge, points)?;
        let mut ink = Vec::new();
        for Rectangle {
            x,
            y,
            width,
            height,
        } in labels
            .main
            .into_iter()
            .chain(labels.endpoints.into_iter().flatten())
        {
            ink.push(Ink::text(Box {
                x,
                y,
                width,
                height,
            }));
        }
        for (index, pair) in points.windows(2).enumerate() {
            ink.push(Ink::body(shaft_box(pair[0], pair[1])));
            if let Some(corner) = fan_corner_box(points, index + 1) {
                ink.push(Ink::body(corner));
            }
        }
        for (endpoint, points) in endpoints(points).into_iter().enumerate() {
            match self.hierarchy_marker_box(edge, endpoint, points) {
                Ok(Some(marker)) => ink.push(Ink::body(marker)),
                Ok(None) => {}
                Err(()) => return Ok(None),
            }
        }
        Ok(Some(ink))
    }

    fn label_loop_corners(&self, edge: usize) -> Result<Vec<Vec<Point>>, Error> {
        let record = &self.ordered_graph.edges[edge];
        let points = self.selected_route(edge);
        if points.len() != 5
            || bends(points) != 3
            || self.selected_edge_unlabeled(edge)
            || self.ordered_graph.nodes[record.from]
                .incident_edges
                .iter()
                .any(|&other| {
                    let route = &self.ordered_graph.edges[other];
                    other != edge && route.from == route.to
                })
        {
            return Ok(Vec::new());
        }
        let body = self.node_box(record.from)?.ok_or(Error::InvalidGraph)?;
        let center = Point {
            x: body.x + body.width / 2.0,
            y: body.y + body.height / 2.0,
        };
        let mut result = Vec::new();
        let labels = self.selected_endpoint_captions(edge);
        for (flip_x, flip_y) in [(false, true), (true, false), (true, true)] {
            let mirrored: Vec<_> = points
                .iter()
                .map(|point| Point {
                    x: if flip_x {
                        2.0 * center.x - point.x
                    } else {
                        point.x
                    },
                    y: if flip_y {
                        2.0 * center.y - point.y
                    } else {
                        point.y
                    },
                })
                .collect();
            result.push(mirrored.clone());
            for (endpoint, present) in labels.into_iter().enumerate() {
                if !present {
                    continue;
                }
                let [first, elbow] = if endpoint == 0 { [0, 1] } else { [4, 3] };
                let x_axis = mirrored[first].y == mirrored[elbow].y;
                let lane = coordinate(mirrored[elbow], x_axis);
                let lane =
                    lane + CORNER_RADIUS.copysign(lane - coordinate(mirrored[first], x_axis));
                let mut extended = mirrored.clone();
                extended[elbow] = at_coordinate(extended[elbow], x_axis, lane);
                extended[2] = at_coordinate(extended[2], x_axis, lane);
                result.push(extended);
            }
        }
        Ok(result)
    }

    fn label_port_lanes(&self, edge: usize) -> Result<Vec<Vec<Point>>, Error> {
        let record = &self.ordered_graph.edges[edge];
        let route = self.selected_route(edge);
        let nodes = [record.from, record.to];
        let mut candidates = Vec::new();
        for (endpoint, node) in nodes.into_iter().enumerate() {
            let [tip, next] = endpoints(route)[endpoint];
            let geometry = self.selected_node_geometry(node)?;
            let Some(face) = Face::identify(&geometry, tip, next) else {
                continue;
            };
            let x_axis = matches!(face, Face::Top | Face::Bottom);
            let track = coordinate(tip, x_axis);
            let mut slots = Vec::new();
            if let Some(caption) = self.ordinary_node_caption(node, true)? {
                let [lo, hi] = side_span(caption, x_axis);
                let [near, far] = side_span(caption, !x_axis);
                let (a, b) = (coordinate(tip, !x_axis), coordinate(next, !x_axis));
                if track >= lo - MARKER_PITCH / 2.0
                    && track <= hi + MARKER_PITCH / 2.0
                    && a.min(b) < far
                    && a.max(b) > near
                {
                    slots.extend([lo - MARKER_PITCH / 2.0 - 1.0, hi + MARKER_PITCH / 2.0 + 1.0]);
                }
            }
            if let Some(own) = self.source_terminal_caption_box(edge, endpoint)? {
                let [a, b] = side_span(own, x_axis);
                for &other in &self.ordered_graph.nodes[node].incident_edges {
                    let other_edge = &self.ordered_graph.edges[other];
                    if other == edge || other_edge.from == other_edge.to {
                        continue;
                    }
                    let other_endpoint = usize::from(other_edge.to == node);
                    if let Some(text) = self.source_terminal_caption_box(other, other_endpoint)?
                        && boxes_overlap(own, text, 0.0)
                    {
                        let [lo, hi] = side_span(text, x_axis);
                        slots.extend([
                            track + lo - b - LABEL_PADDING,
                            track + hi - a + LABEL_PADDING,
                        ]);
                    }
                }
            }
            slots.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            slots.dedup_by(|a, b| *a == *b);
            let [lo, hi] = side_span(self.node_box(node)?.ok_or(Error::InvalidGraph)?, x_axis);
            for slot in slots {
                let lane = slot.round();
                if lane < lo + MARKER_PITCH / 2.0 || lane > hi - MARKER_PITCH / 2.0 {
                    continue;
                }
                let mut candidate = route.to_vec();
                let [first, second] = if endpoint == 0 {
                    [0, 1]
                } else {
                    [route.len() - 1, route.len() - 2]
                };
                candidate[first] = at_coordinate(tip, x_axis, lane);
                candidate[second] = at_coordinate(next, x_axis, lane);
                if route.len() == 2 {
                    let other = nodes[1 - endpoint];
                    let body = self.selected_node_geometry(other)?;
                    let Some(face) = Face::identify(&body, candidate[second], candidate[first])
                    else {
                        continue;
                    };
                    let other_x = matches!(face, Face::Top | Face::Bottom);
                    let [lo, hi] =
                        side_span(self.node_box(other)?.ok_or(Error::InvalidGraph)?, other_x);
                    if lane < lo + MARKER_PITCH / 2.0 || lane > hi - MARKER_PITCH / 2.0 {
                        continue;
                    }
                } else {
                    let third = 2 * second - first;
                    if !same_direction(
                        route[second],
                        route[third],
                        candidate[second],
                        candidate[third],
                    ) {
                        continue;
                    }
                }
                candidates.push(candidate);
            }
        }
        Ok(candidates)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub(super) area: Box,
    text: bool,
}

impl Ink {
    fn body(area: Box) -> Self {
        Self { area, text: false }
    }
    fn text(area: Box) -> Self {
        Self { area, text: true }
    }
}

fn text_clearance_gain(before: &[Ink], after: &[Ink], obstacles: &[Ink]) -> i32 {
    if before.len() != after.len() {
        return -1;
    }
    let mut gain = 0;
    for (index, (&new, &old)) in after.iter().zip(before).enumerate() {
        for (&other_new, &other_old) in after[..index].iter().zip(&before[..index]) {
            if (new.text || other_new.text)
                && overlap_area(new.area, other_new.area) > overlap_area(old.area, other_old.area)
            {
                return -1;
            }
        }
        if new.area == old.area {
            continue;
        }
        for obstacle in obstacles {
            let (was, now) = (
                overlap_area(old.area, obstacle.area),
                overlap_area(new.area, obstacle.area),
            );
            if now > was {
                return -1;
            }
            if was > 0.0 && now == 0.0 && (new.text || obstacle.text) {
                gain += 1;
            }
        }
    }
    gain
}

fn overlap_area(a: Box, b: Box) -> f64 {
    if !boxes_overlap(a, b, 0.0) {
        return 0.0;
    }
    let x = a.right().min(b.right()) - a.x.max(b.x);
    let y = a.bottom().min(b.bottom()) - a.y.max(b.y);
    x * y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_route_repair_does_not_worsen_an_unrelated_overlap() {
        let text = |x| {
            Ink::text(Box {
                x,
                y: 0.0,
                width: 20.0,
                height: 10.0,
            })
        };
        let before = [text(10.0)];
        let after = [text(20.0)];
        let obstacles = [text(-1.0), text(29.0)];
        assert!(text_clearance_gain(&before, &after, &obstacles) < 0);
        assert_eq!(text_clearance_gain(&before, &after, &obstacles[..1]), 1);
    }
}
