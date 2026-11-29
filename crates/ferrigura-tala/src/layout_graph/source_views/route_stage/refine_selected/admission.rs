// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{hierarchy_corridors,hierarchy_fan_clearance,ordinary_detours,ordinary_fan_lanes,selected_label_clearance,shortcut_routes}.go.

use super::{GraphArena, SelectedRefinement, ViewId, check_cancel};
use crate::{
    Error, NodeGeometry, Point,
    layout_graph::source_views::decorations::outside_position,
    limits::Cancellation,
    ovg_seed::{
        D2ShapeKind,
        flat_search::{SourceFanFace, source_shortcut_orthogonal},
    },
};

const MAX_SHORTCUT_INPUT: usize = 256;

impl GraphArena {
    pub(super) fn run_selected_refinement_admission(
        &mut self,
        view: ViewId,
        operation: SelectedRefinement,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let graph = self.view(view);
        let too_large = |nodes, edges, points| {
            graph.nodes.len() > nodes
                || graph.edges.len() > edges
                || graph
                    .edges
                    .iter()
                    .map(|&slot| self.selected_route(slot).len())
                    .sum::<usize>()
                    > points
        };
        let skip_shortcut =
            || too_large(MAX_SHORTCUT_INPUT, MAX_SHORTCUT_INPUT, MAX_SHORTCUT_INPUT);
        let skip = match operation {
            SelectedRefinement::HierarchyCorridors => {
                check_cancel(cancellation)?;
                skip_shortcut()
                    || !graph
                        .edges
                        .iter()
                        .any(|&edge| self.selected_corridor_edge(edge))
            }
            SelectedRefinement::HierarchyFanPorts => {
                check_cancel(cancellation)?;
                if too_large(256, 256, 1024) {
                    return Ok(true);
                }
                if graph.nodes.iter().any(|&node| {
                    self.node_state[node].hierarchy.is_some()
                        && self.ordered_graph.nodes[node].incident_edges.len() >= 2
                }) {
                    return Ok(false);
                }
                // The source creates the stage work guard and snapshot even
                // if no vertex owns a fan eligible for a candidate.
                self.run_source_route_stage(
                    view,
                    &[],
                    "RefineHierarchyFanPorts",
                    cancellation,
                    |_, _| Ok(()),
                )?;
                return Ok(true);
            }
            SelectedRefinement::OrdinaryLabelRoutes => {
                graph.nodes.len() > 32
                    || graph.edges.len() > 32
                    || skip_shortcut()
                    || graph.nodes.iter().any(|&node| {
                        !self.selected_ordinary_rectangle(node)
                            || self.node_state[node].is_container
                            || self.node_state[node].sequence.is_some()
                            || self.icon_position(node).is_some()
                    })
                    || graph.edges.iter().any(|&edge| {
                        let record = &self.ordered_graph.edges[edge];
                        self.selected_edge_invisible(edge)
                            || record.is_curve
                            || self.selected_edge_has_column(edge)
                            || record.border_radius.is_some()
                            || !orthogonal(self.selected_route(edge))
                    })
                    || !(graph
                        .nodes
                        .iter()
                        .any(|&node| self.label_position(node).is_some_and(outside_position))
                        || graph.edges.iter().any(|&edge| {
                            let record = &self.ordered_graph.edges[edge];
                            self.selected_endpoint_captions(edge)
                                .into_iter()
                                .any(|label| label)
                                || record.from == record.to && record.label.is_some()
                        }))
            }
            SelectedRefinement::OrdinaryDetours => {
                skip_shortcut()
                    || !graph
                        .edges
                        .iter()
                        .any(|&edge| self.selected_detour_edge(edge))
            }
            SelectedRefinement::OrdinaryFanLanes => {
                graph.edges.len() < 2 || skip_shortcut() || !self.can_split_arrivals(view)?
            }
            SelectedRefinement::LabeledLanes => unreachable!(),
        };
        if skip {
            check_cancel(cancellation)?;
        }
        Ok(skip)
    }

    pub(super) fn selected_route(&self, edge: usize) -> &[Point] {
        self.edge_routes.get(&edge).map_or(&[], Vec::as_slice)
    }

    pub(super) fn selected_node_geometry(&self, node: usize) -> Result<NodeGeometry, Error> {
        let body = self.node_box(node)?.ok_or(Error::InvalidGraph)?;
        Ok(NodeGeometry {
            x: body.x,
            y: body.y,
            width: body.width,
            height: body.height,
            id: self.ordered_graph.nodes[node].absolute_id.clone(),
        })
    }

    pub(super) fn selected_edge_invisible(&self, edge: usize) -> bool {
        self.sequence_edge_facts
            .get(&edge)
            .is_some_and(|facts| facts.invisible)
    }

    pub(super) fn selected_edge_has_column(&self, edge: usize) -> bool {
        self.edge_columns
            .get(&edge)
            .is_some_and(|columns| columns.iter().any(Option::is_some))
    }

    pub(super) fn selected_endpoint_captions(&self, edge: usize) -> [bool; 2] {
        self.edge_endpoint_labels
            .get(&edge)
            .map_or([false; 2], |facts| facts.size.map(|size| size.is_some()))
    }

    pub(super) fn selected_edge_unlabeled(&self, edge: usize) -> bool {
        self.ordered_graph.edges[edge].label.is_none()
            && !self
                .selected_endpoint_captions(edge)
                .into_iter()
                .any(|label| label)
    }

    pub(super) fn selected_rectangular_kind(&self, node: usize) -> bool {
        matches!(
            self.source_shape_kind(node),
            D2ShapeKind::Square | D2ShapeKind::RealSquare
        ) || self.node_state[node].source_shape_is_unset
    }

    fn selected_ordinary_rectangle(&self, node: usize) -> bool {
        let state = &self.node_state[node];
        let decoration = &self.ordered_graph.nodes[node].packing_decoration;
        state.top_left.is_some()
            && state.hierarchy.is_none()
            && !state.invisible
            && !decoration.is_3d
            && !decoration.is_multiple
            && self.selected_rectangular_kind(node)
    }

    fn selected_corridor_edge(&self, edge: usize) -> bool {
        let record = &self.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let hierarchy = self.node_state[from].hierarchy;
        matches!(self.selected_route(edge).len(), 3 | 4)
            && !record.is_curve
            && from != to
            && !self.selected_edge_invisible(edge)
            && !self.selected_edge_has_column(edge)
            && self.selected_edge_unlabeled(edge)
            && hierarchy.is_some()
            && hierarchy == self.node_state[to].hierarchy
            && self.ordered_graph.nodes[from].parent == self.ordered_graph.nodes[to].parent
    }

    fn selected_detour_edge(&self, edge: usize) -> bool {
        let record = &self.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let length = self.selected_route(edge).len();
        !self.selected_edge_invisible(edge)
            && !record.is_curve
            && from != to
            && self.node_state[from].hierarchy.is_none()
            && self.node_state[to].hierarchy.is_none()
            && !self.selected_edge_has_column(edge)
            && self.selected_edge_unlabeled(edge)
            && (4..=6).contains(&length)
            && ([from, to]
                .iter()
                .any(|&slot| self.ordered_graph.nodes[slot].parent.is_some())
                || length == 4 && !record.source_arrow && !record.target_arrow)
    }

    fn can_split_arrivals(&self, view: ViewId) -> Result<bool, Error> {
        let mut groups: Vec<(Arrival, Vec<[f64; 2]>)> = Vec::new();
        for &edge in &self.view(view).edges {
            let Some((key, span)) = self.selected_arrival(edge)? else {
                continue;
            };
            if let Some((_, spans)) = groups.iter_mut().find(|(other, _)| *other == key) {
                spans.push(span);
            } else {
                groups.push((key, vec![span]));
            }
        }
        Ok(groups.into_iter().any(|(_, spans)| {
            (2..=8).contains(&spans.len()) && {
                let low = spans
                    .iter()
                    .map(|span| span[0])
                    .fold(f64::NEG_INFINITY, f64::max);
                let high = spans
                    .iter()
                    .map(|span| span[1])
                    .fold(f64::INFINITY, f64::min);
                high - low >= 20.0
            }
        }))
    }

    fn selected_arrival(&self, edge: usize) -> Result<Option<(Arrival, [f64; 2])>, Error> {
        let record = &self.ordered_graph.edges[edge];
        let [from, to] = [record.from, record.to];
        let points = self.selected_route(edge);
        let [a, b, c, d] = points else {
            return Ok(None);
        };
        if self.selected_edge_invisible(edge)
            || from == to
            || record.is_curve
            || self.selected_edge_has_column(edge)
            || !self.selected_edge_unlabeled(edge)
            || record.source_arrow
            || !self
                .edge_arrowheads
                .get(&edge)
                .map_or(record.target_arrow, |names| names[1] == "triangle")
            || !orthogonal(points)
            || !self.selected_ordinary_rectangle(from)
            || !self.selected_ordinary_rectangle(to)
        {
            return Ok(None);
        }
        let Some(face) = SourceFanFace::identify(&self.selected_node_geometry(to)?, *d, *c) else {
            return Ok(None);
        };
        if SourceFanFace::identify(&self.selected_node_geometry(from)?, *a, *b)
            != Some(face.opposite())
        {
            return Ok(None);
        }
        let vertical = matches!(face, SourceFanFace::Top | SourceFanFace::Bottom);
        let (start, end, track) = if vertical {
            (b.x, c.x, b.y)
        } else {
            (b.y, c.y, b.x)
        };
        Ok(Some((
            Arrival {
                target: to,
                face,
                track,
                increasing: end > start,
            },
            [start.min(end), start.max(end)],
        )))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Arrival {
    target: usize,
    face: SourceFanFace,
    track: f64,
    increasing: bool,
}

fn orthogonal(points: &[Point]) -> bool {
    points
        .iter()
        .all(|point| point.x.is_finite() && point.y.is_finite())
        && source_shortcut_orthogonal(points)
}
