// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{packed_tree_tile,packed_tree_labels,decoration_clearance}.go.

use crate::Error;
use crate::Point;
use crate::geometry::Box;
use crate::label_geometry::PADDING;
use crate::layout_graph::{geometry::boxes_overlap, leaf_clusters::NODE_GAP};
use crate::node_shape::D2ShapeKind;
use crate::route_output::{RENDER_STROKE_WIDTH, RoutedLabel};

use super::{GraphArena, ViewId, label_geometry::LabelHost, plain_caption_spacing};

impl GraphArena {
    pub(crate) fn clear_source_packed_tree_tile(
        &mut self,
        view: ViewId,
        authored_nodes: usize,
        authored_locked: bool,
    ) -> Result<bool, Error> {
        let graph = self.view(view);
        if self.containers(view).get(&None).map_or(0, Vec::len) != graph.nodes.len()
            || authored_nodes != graph.nodes.len()
            || authored_locked
        {
            return Ok(false);
        }

        let mut tile = None;
        let mut envelope = Pixels::default();
        let mut siblings = Vec::new();
        let mut blocks = Vec::new();
        for &node in &graph.nodes {
            let kind = self.source_shape_kind(node);
            let state = &self.node_state[node];
            let record = &self.ordered_graph.nodes[node];
            if state.source_shape_is_unset
                || !matches!(
                    kind,
                    D2ShapeKind::Square
                        | D2ShapeKind::Oval
                        | D2ShapeKind::Circle
                        | D2ShapeKind::Document
                )
                || !state.nears.is_empty()
                || state.hierarchy.is_some()
                || state.sequence.is_some()
                || state.invisible
                || state.cluster.is_some()
                || self.icon_position(node).is_some()
                || record.packing_decoration.is_multiple
                || record.packing_decoration.is_3d
            {
                return Ok(false);
            }
            let (body, caption) = self.rendered_tree_decoration(node)?;
            envelope = envelope.union(body);
            if record.incident_edges.is_empty() {
                if tile.is_some()
                    || kind != D2ShapeKind::Square
                    || record.fixed_top_left.is_some()
                    || caption.is_some_and(|caption| !body.contains(Pixels::outside(caption)))
                {
                    return Ok(false);
                }
                tile = Some((node, body));
            } else {
                siblings.push(body);
                blocks.push(body.expand(NODE_GAP as i64));
                if let Some(caption) = caption {
                    blocks.push(Pixels::outside(caption).expand(PADDING as i64));
                }
            }
        }
        let Some((tile, body)) = tile else {
            return Ok(false);
        };
        let Some(TreeCaptionBoxes { endpoints, other }) = self.packed_tree_captions(view)? else {
            return Ok(false);
        };
        if !endpoints
            .iter()
            .any(|&caption| boxes_overlap(body.bounds(), caption, 0.0))
        {
            return Ok(false);
        }
        let text = endpoints
            .into_iter()
            .chain(other)
            .map(|caption| Pixels::outside(caption).expand(PADDING as i64))
            .collect::<Vec<_>>();
        blocks.extend_from_slice(&text);
        let mut segments = 0;
        for &edge in &graph.edges {
            let points = self
                .edge_routes
                .get(&edge)
                .map_or(&[][..], |points| points.as_slice());
            if points.len() < 2
                || segments + points.len() - 1 > 128
                || self.edge_arrowheads.get(&edge).is_some_and(|heads| {
                    heads
                        .iter()
                        .any(|head| !matches!(head.as_str(), "" | "none" | "triangle"))
                })
            {
                return Ok(false);
            }
            segments += points.len() - 1;
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let bounds = Box {
                    x: a.x.min(b.x),
                    y: a.y.min(b.y),
                    width: (a.x - b.x).abs(),
                    height: (a.y - b.y).abs(),
                };
                blocks.push(Pixels::outside(bounds).expand(NODE_GAP as i64));
            }
        }
        let Some(next) = closest_tile_position(body, envelope, &siblings, &blocks, &text) else {
            return Ok(false);
        };
        let state = &mut self.node_state[tile];
        state.top_left = Some(Point {
            x: next.min[0] as f64,
            y: next.min[1] as f64,
        });
        state.position_identity = state.position_identity.wrapping_add(1);
        Ok(true)
    }

    fn rendered_tree_decoration(&self, node: usize) -> Result<(Pixels, Option<Box>), Error> {
        let raw = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        let outer = Box {
            x: raw.x.trunc(),
            y: raw.y.trunc(),
            width: raw.width.trunc(),
            height: raw.height.trunc(),
        };
        let caption = self.ordered_graph.nodes[node]
            .label
            .as_ref()
            .filter(|label| !label.text.is_empty())
            .map(|label| {
                let position = self.label_position(node).unwrap_or_default();
                let host = if (22..=33).contains(&position) {
                    LabelHost {
                        outer,
                        inner: outer,
                    }
                } else {
                    LabelHost::new(self.source_shape_kind(node), outer)
                };
                host.caption_box(position, [label.width.trunc(), label.height.trunc()])
            });
        Ok((Pixels::decoration(outer), caption))
    }

    fn packed_tree_captions(&self, view: ViewId) -> Result<Option<TreeCaptionBoxes>, Error> {
        let graph = self.view(view);
        if graph.is_root_hierarchy
            || graph.nodes.len() > 16
            || !(2..=16).contains(&graph.edges.len())
        {
            return Ok(None);
        }
        let mut endpoints = Vec::new();
        let mut other = Vec::new();
        for &edge in &graph.edges {
            if self
                .sequence_edge_facts
                .get(&edge)
                .is_some_and(|facts| facts.invisible)
            {
                continue;
            }
            let record = &self.ordered_graph.edges[edge];
            let points = self
                .edge_routes
                .get(&edge)
                .map_or(&[][..], |points| points.as_slice());
            let terminal = self
                .edge_endpoint_labels
                .get(&edge)
                .copied()
                .unwrap_or_default();
            if record.is_curve
                || !(2..=128).contains(&points.len())
                || record
                    .label
                    .as_ref()
                    .is_some_and(|label| !valid_packed_caption(&label.text))
                || terminal.text_bytes.into_iter().any(|length| length > 1024)
                || self.edge_route_metadata.get(&edge).is_some_and(|metadata| {
                    metadata
                        .endpoint_text
                        .iter()
                        .flatten()
                        .any(|text| !valid_packed_caption(text))
                })
            {
                return Ok(None);
            }
            if record.label.is_none() && terminal.size.iter().all(Option::is_none) {
                continue;
            }
            let mut route = points
                .iter()
                .enumerate()
                .filter(|&(i, point)| i == 0 || points[i - 1] != *point)
                .map(|(_, point)| Point {
                    x: rendered_coordinate(point.x),
                    y: rendered_coordinate(point.y),
                })
                .collect::<Vec<_>>();
            if route.len() < 2 {
                return Ok(None);
            }
            for (endpoint, size) in terminal.size.iter().enumerate() {
                if let Some([width, height]) = size
                    && *width >= 1.0
                    && *height >= 1.0
                    && let Some(mut caption) =
                        self.source_terminal_caption_box_on(edge, endpoint, &route)?
                {
                    caption.width = width.trunc();
                    caption.height = height.trunc();
                    endpoints.push(caption);
                }
            }
            if let Some(label) = &record.label {
                let state = self.edge_labels.get(&edge).copied().unwrap_or_default();
                let Some(mut anchor) = state.anchor else {
                    return Err(Error::InvalidGraph);
                };
                let mut percentage = state.percentage;
                if record.reversed_for_layout {
                    anchor = anchor.mirrored();
                    percentage = 1.0 - percentage;
                    route.reverse();
                }
                let (width, height) = (label.width.trunc(), label.height.trunc());
                let caption = RoutedLabel {
                    anchor,
                    percentage: f64::from(percentage as f32),
                    width,
                    height,
                };
                let stroke = self
                    .edge_route_metadata
                    .get(&edge)
                    .and_then(|metadata| metadata.appearance.stroke_width.as_deref())
                    .map_or_else(
                        || {
                            self.source_edge_stroke_width(edge)
                                .map_or(RENDER_STROKE_WIDTH, |width| width as f64)
                        },
                        |width| width.parse::<i64>().unwrap_or_default() as f64,
                    );
                let point = caption
                    .source_top_left(&route, stroke)
                    .ok_or(Error::InvalidGraph)?;
                other.push(Box {
                    x: point.x,
                    y: point.y,
                    width,
                    height,
                });
            }
        }
        Ok(Some(TreeCaptionBoxes { endpoints, other }))
    }
}

struct TreeCaptionBoxes {
    endpoints: Vec<Box>,
    other: Vec<Box>,
}

fn valid_packed_caption(text: &str) -> bool {
    text.len() <= 1024 && plain_caption_spacing(text)
}

fn rendered_coordinate(value: f64) -> f64 {
    f64::from((((value * 1000.0) as i64) as f64 / 1000.0) as f32)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Pixels {
    min: [i64; 2],
    max: [i64; 2],
}

impl Pixels {
    fn outside(body: Box) -> Self {
        Self {
            min: [body.x.floor() as i64, body.y.floor() as i64],
            max: [body.right().ceil() as i64, body.bottom().ceil() as i64],
        }
    }

    fn decoration(body: Box) -> Self {
        let min = [body.x as i64, body.y as i64];
        Self {
            min,
            max: [min[0] + body.width as i64, min[1] + body.height as i64],
        }
    }

    fn spans(self) -> [i64; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    fn bounds(self) -> Box {
        let [width, height] = self.spans().map(|span| span as f64);
        Box {
            x: self.min[0] as f64,
            y: self.min[1] as f64,
            width,
            height,
        }
    }

    fn empty(self) -> bool {
        (0..2).any(|i| self.min[i] >= self.max[i])
    }

    fn union(self, other: Self) -> Self {
        if self.empty() {
            return other;
        }
        if other.empty() {
            return self;
        }
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    fn contains(self, other: Self) -> bool {
        other.empty() || (0..2).all(|i| self.min[i] <= other.min[i] && self.max[i] >= other.max[i])
    }

    fn overlaps(self, other: Self) -> bool {
        !self.empty()
            && !other.empty()
            && (0..2).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }

    fn expand(self, margin: i64) -> Self {
        Self {
            min: self.min.map(|value| value - margin),
            max: self.max.map(|value| value + margin),
        }
    }

    fn translate(self, [x, y]: [i64; 2]) -> Self {
        Self {
            min: [self.min[0] + x, self.min[1] + y],
            max: [self.max[0] + x, self.max[1] + y],
        }
    }

    fn alignment(self, other: Self, axis: usize) -> u8 {
        let (a, b, x, y) = (
            self.min[axis],
            self.max[axis],
            other.min[axis],
            other.max[axis],
        );
        if a + b == x + y {
            2
        } else {
            u8::from(a == x || b == y)
        }
    }
}

fn closest_tile_position(
    body: Pixels,
    envelope: Pixels,
    siblings: &[Pixels],
    blocks: &[Pixels],
    text: &[Pixels],
) -> Option<Pixels> {
    let mut best = None;
    let limit = body.spans().into_iter().max().expect("two body spans");
    let mut nearest = i64::MAX;
    let mut consider = |delta: [i64; 2]| {
        let shift = delta[0].abs().max(delta[1].abs());
        if shift == 0 || shift >= nearest || shift > limit {
            return;
        }
        let candidate = body.translate(delta);
        if !envelope.contains(candidate)
            || blocks.iter().any(|block| block.overlaps(candidate))
            || siblings.iter().any(|&sibling| {
                (0..2)
                    .any(|axis| candidate.alignment(sibling, axis) < body.alignment(sibling, axis))
            })
        {
            return;
        }
        best = Some(candidate);
        nearest = shift;
    };
    for caption in text.iter().filter(|&&caption| caption.overlaps(body)) {
        consider([caption.min[0] - body.max[0], 0]);
        consider([caption.max[0] - body.min[0], 0]);
        consider([0, caption.min[1] - body.max[1]]);
        consider([0, caption.max[1] - body.min[1]]);
    }
    for sibling in siblings {
        consider([sibling.min[0] - body.min[0], 0]);
        consider([sibling.max[0] - body.max[0], 0]);
        consider([0, sibling.min[1] - body.min[1]]);
        consider([0, sibling.max[1] - body.max[1]]);
    }
    best
}
