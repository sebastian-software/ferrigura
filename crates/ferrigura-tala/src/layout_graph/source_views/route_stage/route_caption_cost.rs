// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{standalone_route_guard,slingshot}.go.

use std::borrow::Cow;

use super::{Error, GraphArena, SourceRouteWork, ViewId, cost::source_add_product};
use crate::Point;
use crate::geometry::Box;
use crate::label_geometry::route::endpoint_label_top_left;
use crate::layout_graph::geometry::{boxes_overlap, source_box_overlaps_line};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

const LABEL_PADDING: f64 = 5.0;

#[derive(Clone, Debug)]
pub(crate) struct SourceRouteCaption {
    pub(crate) edge: usize,
    pub(crate) end: usize,
    pub(crate) area: Box,
    pub(crate) text: String,
}

impl GraphArena {
    pub(crate) fn source_has_route_captions(&self, edge: usize) -> bool {
        self.edge_endpoint_labels
            .get(&edge)
            .is_some_and(|metadata| {
                metadata.size.iter().any(Option::is_some) || metadata.text_bytes != [0, 0]
            })
            || self
                .edge_route_metadata
                .get(&edge)
                .is_some_and(|metadata| metadata.endpoint_text.iter().any(Option::is_some))
    }

    pub(crate) fn source_route_caption_nodes(
        &self,
        view: ViewId,
        owners: [usize; 2],
        work: &mut impl SourceRouteWork,
    ) -> Result<Vec<usize>, Error> {
        let mut nodes = Vec::new();
        for &node in &self.view(view).nodes {
            work.step()?;
            if !owners.contains(&node)
                && owners
                    .into_iter()
                    .any(|end| self.is_descendant_of(end, node))
            {
                continue;
            }
            nodes.push(node);
        }
        Ok(nodes)
    }

    pub(crate) fn source_position_route_caption(
        &self,
        edge: usize,
        end: usize,
        path: &[Point],
    ) -> Result<Option<SourceRouteCaption>, Error> {
        let decoration = self.edge_endpoint_labels.get(&edge);
        let text = self
            .edge_route_metadata
            .get(&edge)
            .and_then(|metadata| metadata.endpoint_text[end].as_deref());
        let size = decoration.and_then(|labels| labels.size[end]);
        if size.is_none() && text.is_none() {
            return Ok(None);
        }
        let size = size.unwrap_or_default();
        let mut heads = self.source_line_arrowheads(edge);
        let mut authored_end = end;
        let path = if self.ordered_graph.edges[edge].reversed_for_layout {
            heads.swap(0, 1);
            authored_end = 1 - end;
            Cow::Owned(path.iter().rev().copied().collect())
        } else {
            Cow::Borrowed(path)
        };
        let stroke = self.source_edge_stroke_width(edge).unwrap_or(2) as f64;
        let top = endpoint_label_top_left(&path, authored_end, heads, stroke, size)?;
        Ok(Some(SourceRouteCaption {
            edge,
            end,
            area: Box {
                x: top.x,
                y: top.y,
                width: size[0],
                height: size[1],
            },
            text: text.unwrap_or_default().into(),
        }))
    }
}

pub(crate) struct SourceCaptionCost<'a> {
    pub(crate) arena: &'a GraphArena,
    pub(crate) nodes: &'a [usize],
    pub(crate) labels: &'a [SourceRouteCaption],
    pub(crate) turn_cost: f64,
}

impl SourceCaptionCost<'_> {
    /// Scores one endpoint caption against the source-ordered label and route history.
    /// The route slices retain all search points, including entry and exit centers.
    pub(crate) fn score<'a>(
        &self,
        caption: &SourceRouteCaption,
        routes: impl IntoIterator<Item = (usize, &'a [Point])>,
        work: &mut impl SourceRouteWork,
    ) -> Result<f64, Error> {
        if source_caption_veto(caption, self.labels, work)? {
            return Ok(f64::INFINITY);
        }
        let overlaps = self
            .arena
            .source_caption_node_overlaps(caption, self.nodes, work)?;
        let penalty = 4.0 * self.turn_cost * f64::from(overlaps);
        let routes = source_caption_route_overlaps(caption, routes, work)?;
        Ok(source_add_product(
            penalty,
            self.turn_cost,
            f64::from(routes),
        ))
    }
}

pub(super) fn source_caption_veto(
    caption: &SourceRouteCaption,
    labels: &[SourceRouteCaption],
    work: &mut impl SourceRouteWork,
) -> Result<bool, Error> {
    for other in labels {
        work.step()?;
        if caption.edge == other.edge && caption.end == other.end {
            continue;
        }
        if boxes_overlap(caption.area, other.area, 0.0) && caption.text != other.text {
            return Ok(true);
        }
    }
    Ok(false)
}

impl GraphArena {
    pub(super) fn source_caption_node_overlaps(
        &self,
        caption: &SourceRouteCaption,
        nodes: &[usize],
        work: &mut impl SourceRouteWork,
    ) -> Result<i32, Error> {
        let mut overlaps = 0;
        for &node in nodes {
            work.step()?;
            let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
            if boxes_overlap(caption.area, body, LABEL_PADDING) {
                overlaps += 1;
            }
        }
        Ok(overlaps)
    }
}

pub(super) fn source_caption_route_overlaps<'a>(
    caption: &SourceRouteCaption,
    routes: impl IntoIterator<Item = (usize, &'a [Point])>,
    work: &mut impl SourceRouteWork,
) -> Result<i32, Error> {
    let mut overlaps = 0;
    for (edge, path) in routes {
        work.step()?;
        if edge == caption.edge {
            continue;
        }
        for pair in path.windows(2) {
            work.step()?;
            if source_box_overlaps_line(caption.area, pair[0], pair[1], 0.0) {
                overlaps += 1;
                break;
            }
        }
    }
    Ok(overlaps)
}

pub(crate) struct SourceCaptionHistory<'a> {
    pub(crate) arena: &'a GraphArena,
    pub(crate) view: ViewId,
    pub(crate) labels: &'a [SourceRouteCaption],
    pub(crate) turn_cost: f64,
}

impl SourceCaptionHistory<'_> {
    /// Scores a slingshot candidate with the precise interior visibility points.
    pub(crate) fn slingshot<'a, Routes>(
        &self,
        edge: usize,
        interior_points: impl IntoIterator<Item = Point>,
        routes: Routes,
        work: &mut impl SourceRouteWork,
    ) -> Result<f64, Error>
    where
        Routes: IntoIterator<Item = (usize, &'a [Point])> + Clone,
    {
        if !self.arena.source_has_route_captions(edge) {
            return Ok(0.0);
        }
        let mut points = Vec::new();
        for point in interior_points {
            work.step()?;
            points.push(point);
        }

        let record = &self.arena.ordered_graph.edges[edge];
        let owners = [record.from, record.to];
        let nodes = self
            .arena
            .source_route_caption_nodes(self.view, owners, work)?;
        let cost = SourceCaptionCost {
            arena: self.arena,
            nodes: &nodes,
            labels: self.labels,
            turn_cost: self.turn_cost,
        };
        let mut penalty = 0.0;
        for endpoint in 0..2 {
            if let Some(caption) = self
                .arena
                .source_position_route_caption(edge, endpoint, &points)?
            {
                penalty += cost.score(&caption, routes.clone(), work)?;
            }
        }
        Ok(penalty)
    }
}
