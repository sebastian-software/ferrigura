// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/step_connectors.go.

use std::collections::HashMap;

use super::{
    decoration_clearance::{DecorationBoxes, box_center},
    *,
};
use crate::{
    go_sort,
    layout_graph::{
        source_sequences::StepPresentation, source_views::decorations::outside_position,
    },
    node_shape::step_wedge_width,
    ovg_seed::flat_search::{Rectangle, trace_d2_shape_border},
};

struct RouteDecoration {
    visible: Box,
    bounds: Box,
    full_width: bool,
}

impl GraphArena {
    pub(crate) fn clear_source_step_connector_decorations(
        &mut self,
        view: ViewId,
        source: &SourcePolishAuthored,
    ) {
        let graph = self.view(view);
        if !(2..=16).contains(&graph.nodes.len())
            || self.source_shape_kind(graph.nodes[0]) != D2ShapeKind::Step
            || graph.edges.len() + 1 != graph.nodes.len()
            || source.nodes.len() != graph.nodes.len()
            || source.edges.len() != graph.edges.len()
            || graph.is_root_hierarchy
            || source.outer_container_double_border
            || source.step_connections_blocked
        {
            return;
        }
        let fixed = |node: usize| {
            let body = &self.ordered_graph.nodes[node];
            [
                body.packing_decoration.label_position_fixed
                    && self.label_position(node).is_some_and(outside_position),
                body.packing_decoration.icon_position_fixed
                    && self.icon_position(node).is_some_and(outside_position),
            ]
        };
        if !graph
            .nodes
            .iter()
            .any(|&node| fixed(node).into_iter().any(|value| value))
        {
            return;
        }
        let mut nodes = graph.nodes.clone();
        go_sort::sort(&mut nodes, |a, b| {
            self.node_state[a].top_left.map_or(0.0, |point| point.x)
                < self.node_state[b].top_left.map_or(0.0, |point| point.x)
        });
        let Some(first) = self.node_box(nodes[0]).ok().flatten() else {
            return;
        };
        let mut previous = None;
        let mut items: Vec<DecorationBoxes> = Vec::with_capacity(nodes.len());
        let mut indices = HashMap::with_capacity(nodes.len());
        let mut decorations = Vec::new();
        let mut anchored = Vec::new();
        for (index, node) in nodes.into_iter().enumerate() {
            let record = &self.ordered_graph.nodes[node];
            let state = &self.node_state[node];
            let Some(body) = self.node_box(node).ok().flatten() else {
                return;
            };
            if self.source_shape_kind(node) != D2ShapeKind::Step
                || record.parent.is_some()
                || state.sequence.is_some()
                || state.invisible
                || body.y != first.y
                || body.height != first.height
                || step_wedge_width(body.width) != step_wedge_width(first.width)
                || previous.is_some_and(|right| body.x <= right)
            {
                return;
            }
            previous = Some(body.right());
            let Some(item) = self.rendered_polish_decorations(node) else {
                return;
            };
            let presentation = StepPresentation::from_layout(record, state);
            let visible = presentation.side_decoration_boxes(node, item.body);
            for (ordinal, (bounds, visible)) in [item.caption, item.icon]
                .into_iter()
                .zip(visible)
                .enumerate()
            {
                let Some(bounds) = bounds else {
                    continue;
                };
                decorations.push(bounds);
                if !fixed(node)[ordinal] {
                    continue;
                }
                if let Some(visible) = visible {
                    anchored.push(RouteDecoration {
                        visible,
                        bounds,
                        full_width: false,
                    });
                } else if ordinal == 0
                    && self
                        .label_position(node)
                        .is_some_and(|code| (4..=9).contains(&code))
                    && record
                        .label
                        .as_ref()
                        .is_some_and(|caption| center_line_text(&caption.text))
                {
                    anchored.push(RouteDecoration {
                        visible: bounds,
                        bounds,
                        full_width: true,
                    });
                }
            }
            indices.insert(node, index);
            items.push(item);
        }
        let mut gaps = vec![None; graph.edges.len()];
        for &edge in &graph.edges {
            let record = &self.ordered_graph.edges[edge];
            let (Some(&from), Some(&to)) = (indices.get(&record.from), indices.get(&record.to))
            else {
                return;
            };
            let Some([start, end]) = self.edge_routes.get(&edge).map(|points| points.as_slice())
            else {
                return;
            };
            if from + 1 != to
                || gaps[from].replace(edge).is_some()
                || record.is_curve
                || start.y != end.y
            {
                return;
            }
        }
        let Some(gaps) = gaps.into_iter().collect::<Option<Vec<_>>>() else {
            return;
        };
        for (index, &edge) in gaps.iter().enumerate() {
            if let Some(points) = slide_route(
                edge,
                items[index].body,
                items[index + 1].body,
                &anchored,
                &decorations,
                &gaps,
                &self.edge_routes,
            ) {
                self.edge_routes.insert(edge, Vec::from(points));
            }
        }
    }
}

fn center_line_text(text: &str) -> bool {
    if text.len() > 1024 || text.contains(['\r', '\t']) {
        return false;
    }
    let count = text.split('\n').count();
    count % 2 == 1
        && text
            .split('\n')
            .nth(count / 2)
            .is_some_and(|line| line.bytes().any(|byte| byte.is_ascii_alphanumeric()))
}

fn slide_route(
    edge: usize,
    from: Box,
    to: Box,
    anchored: &[RouteDecoration],
    decorations: &[Box],
    neighbors: &[usize],
    routes: &crate::layout_graph::source_views::edge_routes::EdgeRoutes,
) -> Option<[Point; 2]> {
    // D2 exports a 10 × 12 triangle at stroke width 2.
    const STROKE: f64 = 2.0;
    const MARKER_LENGTH: f64 = 10.0;
    const CLEARANCE: f64 = 8.0;
    let [a, b] = routes[&edge][..] else {
        return None;
    };
    if b.x - a.x < 2.0 * MARKER_LENGTH {
        return None;
    }
    let envelope = |left: Point, right: Point| Box {
        x: left.x - 1.0,
        y: left.y - CLEARANCE,
        width: right.x - left.x + 2.0,
        height: 2.0 * CLEARANCE,
    };
    let shaft = Box {
        x: a.x,
        y: a.y - STROKE / 2.0,
        width: b.x - a.x,
        height: STROKE,
    };
    let rect = |body: Box| Rectangle {
        x: body.x,
        y: body.y,
        width: body.width,
        height: body.height,
    };
    let mut best_distance = f64::INFINITY;
    let mut best = None;
    for obstacle in anchored {
        if !boxes_overlap(shaft, obstacle.visible, 0.0)
            || (obstacle.full_width
                && (a.x > obstacle.bounds.x
                    || b.x < obstacle.bounds.right()
                    || (a.y - box_center(obstacle.bounds).y).abs() > 1.0))
        {
            continue;
        }
        for y in [
            (obstacle.bounds.y - CLEARANCE).floor(),
            (obstacle.bounds.bottom() + CLEARANCE).ceil(),
        ] {
            let distance = (y - a.y).abs();
            if y < from.y + CLEARANCE || y > from.bottom() - CLEARANCE || distance >= best_distance
            {
                continue;
            }
            let l = Point { x: from.right(), y };
            let r = Point { x: to.x, y };
            let left = trace_d2_shape_border(D2ShapeKind::Step, rect(from), l, r);
            let right = trace_d2_shape_border(D2ShapeKind::Step, rect(to), r, l);
            if right.x <= left.x || right.x - left.x > b.x - a.x {
                continue;
            }
            let ink = envelope(left, right);
            if decorations
                .iter()
                .any(|&obstacle| boxes_overlap(ink, obstacle, 0.0))
                || neighbors.iter().any(|&other| {
                    let route = &routes[&other];
                    other != edge && boxes_overlap(ink, envelope(route[0], route[1]), 0.0)
                })
            {
                continue;
            }
            best_distance = distance;
            best = Some([left, right]);
        }
    }
    best
}
