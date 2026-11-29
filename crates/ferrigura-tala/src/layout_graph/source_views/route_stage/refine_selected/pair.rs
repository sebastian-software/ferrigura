// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{labeled_lanes,reciprocal_lanes}.go.

use super::{GraphArena, ViewId};
use crate::{
    Error, Point,
    layout_graph::source_views::decorations::outside_position,
    ovg_seed::flat_search::{
        OrdinaryEdge, Rectangle, SelectedRouteLabels, SelectedRouteText, refine_labeled_lanes,
    },
    route_output::{LAYOUT_STROKE_WIDTH, RoutedLabel},
};

impl GraphArena {
    pub(super) fn can_refine_source_labeled_lanes(&self, view: ViewId) -> bool {
        let graph = self.view(view);
        if graph.nodes.len() != 2 || !(2..=16).contains(&graph.edges.len()) {
            return false;
        }
        if graph.nodes.iter().any(|&node| {
            let state = &self.node_state[node];
            let decorated = &self.ordered_graph.nodes[node].packing_decoration;
            state.is_container
                || state.invisible
                || decorated.is_3d
                || decorated.is_multiple
                || self.icon_position(node).is_some()
                || state.sequence.is_some()
                || self.label_position(node).is_some_and(outside_position)
                || !self.selected_rectangular_kind(node)
        }) {
            return false;
        }
        let reciprocal = if let [first, second] = graph.edges.as_slice() {
            let first = &self.ordered_graph.edges[*first];
            let second = &self.ordered_graph.edges[*second];
            first.from == second.to && first.to == second.from
        } else {
            false
        };
        graph.edges.iter().all(|&edge| {
            let record = &self.ordered_graph.edges[edge];
            let point_count = self.selected_route(edge).len();
            record.from != record.to
                && !record.is_curve
                && !self.selected_edge_invisible(edge)
                && !self.selected_edge_has_column(edge)
                && (point_count == 2 || reciprocal && point_count == 4)
                && record.border_radius.is_none()
                && !self
                    .edge_route_metadata
                    .get(&edge)
                    .is_some_and(|metadata| metadata.appearance.stroke_width.is_some())
                && self.source_edge_stroke_width(edge).is_none()
        }) && graph
            .edges
            .iter()
            .any(|&edge| !self.selected_edge_unlabeled(edge))
    }

    pub(super) fn refine_source_labeled_lanes(&mut self, view: ViewId) -> Result<(), Error> {
        // The source reevaluates admission after the earlier stages have
        // changed the selected paths.
        if !self.can_refine_source_labeled_lanes(view) {
            return Ok(());
        }
        let graph = self.view(view);
        let bodies = graph
            .nodes
            .iter()
            .map(|&slot| self.selected_node_geometry(slot))
            .collect::<Result<Vec<_>, _>>()?;
        let slots = graph.edges.clone();
        let mut edges = Vec::new();
        let mut paths = Vec::new();
        let mut labels = Vec::new();
        for &slot in &slots {
            let edge = &self.ordered_graph.edges[slot];
            let dense = |node| {
                graph
                    .nodes
                    .iter()
                    .position(|&slot| slot == node)
                    .ok_or(Error::InvalidGraph)
            };
            let arrow = |present| {
                if present {
                    "triangle".to_owned()
                } else {
                    "none".to_owned()
                }
            };
            edges.push(OrdinaryEdge {
                owners: [dense(edge.from)?, dense(edge.to)?],
                arrowheads: self
                    .edge_arrowheads
                    .get(&slot)
                    .cloned()
                    .unwrap_or_else(|| [arrow(edge.source_arrow), arrow(edge.target_arrow)]),
                appearance: self
                    .edge_route_metadata
                    .get(&slot)
                    .map_or_else(Default::default, |metadata| metadata.appearance.clone()),
                invisible: false,
            });
            paths.push(self.selected_route(slot).to_vec());
            labels.push(SelectedRouteLabels {
                main: edge.label.is_some(),
                endpoints: self.selected_endpoint_captions(slot),
            });
        }
        // LabeledLanes is an unguarded bounded kernel in Go.
        let mut work = usize::MAX;
        refine_labeled_lanes(
            &bodies,
            &edges,
            &mut paths,
            &[None, None],
            &labels,
            |index, path, _| self.selected_lane_text(slots[index], path),
            &mut work,
        )?;
        for (slot, path) in slots.into_iter().zip(paths) {
            if self.selected_route(slot) != path {
                self.edge_routes.insert(slot, path);
            }
        }
        Ok(())
    }

    pub(super) fn selected_lane_text(
        &self,
        edge: usize,
        route: &[Point],
    ) -> Result<SelectedRouteText, Error> {
        let record = &self.ordered_graph.edges[edge];
        let main = record
            .label
            .as_ref()
            .zip(self.edge_labels.get(&edge))
            .and_then(|(label, state)| {
                state.anchor.map(|anchor| RoutedLabel {
                    anchor,
                    percentage: state.percentage,
                    width: label.width,
                    height: label.height,
                })
            })
            .map(|label| {
                let top_left = label
                    .source_top_left(route, LAYOUT_STROKE_WIDTH)
                    .ok_or(Error::InvalidGraph)?;
                let [x, y] = self.source_route_label_paint_padding(edge);
                Ok::<_, Error>(Rectangle {
                    x: top_left.x - x,
                    y: top_left.y - y,
                    width: label.width + 2.0 * x,
                    height: label.height + 2.0 * y,
                })
            })
            .transpose()?;
        let terminal = |endpoint| {
            self.source_terminal_caption_box_on(edge, endpoint, route)
                .map(|label| {
                    label.map(|label| Rectangle {
                        x: label.x,
                        y: label.y,
                        width: label.width,
                        height: label.height,
                    })
                })
        };
        Ok(SelectedRouteText {
            main,
            endpoints: [terminal(0)?, terminal(1)?],
        })
    }
}
