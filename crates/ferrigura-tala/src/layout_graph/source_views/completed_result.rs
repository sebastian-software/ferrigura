// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{result,result_validate}.go.

use std::collections::{HashMap, HashSet};

use super::{GraphArena, ViewId};
use crate::Error;
use crate::layout_graph::{Label, source_sequences::sequence_defining_edges};
use crate::limits::Cancellation;
use crate::quality::{EVALUATION_LIMIT, LayoutScore};
use crate::seed_selection::completed::{
    AuthoredEdge, AuthoredTopology, CompletedEdge, CompletedGraph, CompletedNode, Dimensions,
    ValidationError,
    metadata::{
        self, EdgeMetadata, EdgeStyle, GraphMetadata, LabelMetadata, NodeMetadata, StepPaint,
    },
};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
mod scoring;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct SourceSeedResult {
    pub(crate) score: LayoutScore,
    pub(crate) consumed_sequence_edges: HashSet<i64>,
}

impl GraphArena {
    pub(crate) fn evaluate_source_seed_result(
        &self,
        original: &Self,
        cancellation: Cancellation<'_>,
    ) -> Result<SourceSeedResult, Error> {
        self.evaluate_source_seed_result_with_limit(
            original,
            cancellation,
            EVALUATION_LIMIT,
            |_| {},
        )
    }

    fn evaluate_source_seed_result_with_limit(
        &self,
        original: &Self,
        cancellation: Cancellation<'_>,
        limit: u64,
        observe: impl FnOnce(u64),
    ) -> Result<SourceSeedResult, Error> {
        let cancelled = || cancellation.reason().is_some();
        if cancelled() {
            return Err(Error::Cancelled);
        }

        let view = self.root();
        let (nodes, edges) = self.completed_records(view)?;
        let completed = CompletedGraph {
            nodes: &nodes,
            edges: &edges,
        };
        completed
            .validate_geometry(&cancelled)
            .map_err(validation_error)?;

        let possible_sequence_edges = sequence_defining_edges(original, self, cancellation)?;
        let original_view = original.root();
        let (node_ids, edges) = original.authored_topology(original_view);
        let expected = AuthoredTopology {
            node_ids: &node_ids,
            edges: &edges,
        };
        let consumed_sequence_edges = completed
            .validate_expected_topology(&expected, possible_sequence_edges, &cancelled)
            .map_err(validation_error)?;

        let original_metadata = original.metadata_records(original_view);
        let result_metadata = self.metadata_records(view);
        metadata::validate(
            &original_metadata.view(original.view(original_view).is_root_hierarchy),
            &result_metadata.view(self.view(view).is_root_hierarchy),
            &consumed_sequence_edges,
            &cancelled,
        )
        .map_err(validation_error)?;

        let score = self.score_source_result(view, cancellation, limit, observe)?;
        if !score.penalty.is_finite() {
            return Err(Error::InvalidGraph);
        }
        Ok(SourceSeedResult {
            score,
            consumed_sequence_edges,
        })
    }

    fn completed_records(
        &self,
        view: ViewId,
    ) -> Result<(Vec<CompletedNode>, Vec<CompletedEdge<'_>>), Error> {
        let graph = self.view(view);
        let mut indices = HashMap::with_capacity(graph.nodes.len());
        let nodes = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, &slot)| {
                let node = self
                    .ordered_graph
                    .nodes
                    .get(slot)
                    .ok_or(Error::InvalidGraph)?;
                indices.insert(slot, index);
                Ok(CompletedNode {
                    id: node.id,
                    top_left: self.node_state[slot].top_left,
                    size: dimensions(node.width, node.height),
                    label_size: node.label.as_ref().map(label_dimensions),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let edges = graph
            .edges
            .iter()
            .map(|&slot| {
                let edge = self
                    .ordered_graph
                    .edges
                    .get(slot)
                    .ok_or(Error::InvalidGraph)?;
                let terminal_sizes = self
                    .edge_endpoint_labels
                    .get(&slot)
                    .map_or([None; 2], |facts| facts.size);
                Ok(CompletedEdge {
                    id: edge.id,
                    source: indices.get(&edge.from).copied(),
                    target: indices.get(&edge.to).copied(),
                    points: self
                        .edge_routes
                        .get(&slot)
                        .map_or(&[][..], |points| points.as_slice()),
                    label_percentage: self
                        .edge_labels
                        .get(&slot)
                        .map_or(0.0, |state| state.percentage),
                    label_size: edge.label.as_ref().map(label_dimensions),
                    source_arrowhead_label_size: terminal_sizes[0].map(|[w, h]| dimensions(w, h)),
                    target_arrowhead_label_size: terminal_sizes[1].map(|[w, h]| dimensions(w, h)),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok((nodes, edges))
    }

    fn authored_topology(&self, view: ViewId) -> (Vec<i64>, Vec<AuthoredEdge>) {
        let graph = self.view(view);
        let node_ids = graph
            .nodes
            .iter()
            .map(|&node| self.ordered_graph.nodes[node].id)
            .collect();
        let edges = graph
            .edges
            .iter()
            .map(|&edge| {
                let record = &self.ordered_graph.edges[edge];
                AuthoredEdge {
                    id: record.id,
                    source: self.ordered_graph.nodes[record.from].id,
                    target: self.ordered_graph.nodes[record.to].id,
                }
            })
            .collect();
        (node_ids, edges)
    }

    fn metadata_records(&self, view: ViewId) -> MetadataRecords<'_> {
        let graph = self.view(view);
        MetadataRecords {
            directions: self
                .directions(view)
                .iter()
                .map(|(&slot, &direction)| {
                    (
                        slot.map(|node| self.ordered_graph.nodes[node].id),
                        direction as i64,
                    )
                })
                .collect(),
            nodes: graph
                .nodes
                .iter()
                .map(|&node| self.node_metadata(node))
                .collect(),
            edges: graph
                .edges
                .iter()
                .map(|&edge| self.edge_metadata(edge))
                .collect(),
        }
    }

    fn node_metadata(&self, slot: usize) -> NodeMetadata<'_> {
        let node = &self.ordered_graph.nodes[slot];
        let state = &self.node_state[slot];
        let decorations = node.packing_decoration;
        NodeMetadata {
            id: node.id,
            shape: if state.source_shape_is_unset {
                ""
            } else {
                self.source_shape_kind(slot).type_name()
            },
            container_id: node
                .parent
                .map(|parent| self.ordered_graph.nodes[parent].id),
            table_columns: state.table_columns,
            is_3d: decorations.is_3d,
            is_multiple: decorations.is_multiple,
            step_paint: state.step_paint.map(|paint| StepPaint {
                order: paint.order,
                z_index: paint.z_index,
                opaque: paint.opaque,
            }),
            is_invisible: state.invisible,
            fixed_top_left: node.fixed_top_left,
            desired_width: node.desired_width,
            desired_height: node.desired_height,
            force_hierarchy: state.force_hierarchy,
            label: node.label.as_ref().map(|label| LabelMetadata {
                text: &label.text,
                position: self.label_position(slot).unwrap_or(0),
                size: label_dimensions(label),
            }),
            icon_position: self.icon_position(slot),
            font_size: state.font_size.map(i64::from),
        }
    }

    fn edge_metadata(&self, slot: usize) -> EdgeMetadata<'_> {
        let edge = &self.ordered_graph.edges[slot];
        let routing = self.edge_route_metadata.get(&slot);
        let appearance = routing.map(|routing| &routing.appearance);
        let heads = self.edge_arrowheads.get(&slot);
        let arrowhead = |index: usize, present: bool| {
            heads.map_or(if present { "triangle" } else { "none" }, |heads| {
                heads[index].as_str()
            })
        };
        let endpoint_sizes = self
            .edge_endpoint_labels
            .get(&slot)
            .map_or([None; 2], |labels| labels.size);
        let terminal_caption = |index: usize| {
            endpoint_sizes[index].map(|[width, height]| LabelMetadata {
                text: routing
                    .and_then(|meta| meta.endpoint_text[index].as_deref())
                    .unwrap_or(""),
                position: 0,
                size: dimensions(width, height),
            })
        };
        let columns = self.edge_columns.get(&slot).copied().unwrap_or_default();
        let facts = self
            .sequence_edge_facts
            .get(&slot)
            .copied()
            .unwrap_or_default();
        EdgeMetadata {
            id: edge.id,
            reversed_for_layout: edge.reversed_for_layout,
            source_arrowhead: arrowhead(0, edge.source_arrow),
            target_arrowhead: arrowhead(1, edge.target_arrow),
            source_arrowhead_label: terminal_caption(0),
            target_arrowhead_label: terminal_caption(1),
            minimum_size: dimensions(edge.min_width, edge.min_height),
            from_table_column: columns[0].map(|column| column as i64),
            to_table_column: columns[1].map(|column| column as i64),
            keep_explicit: facts.keep_explicit,
            is_invisible: facts.invisible,
            style: EdgeStyle {
                opacity: appearance.and_then(|value| value.opacity.as_deref()),
                stroke: appearance.and_then(|value| value.stroke.as_deref()),
                stroke_width: appearance.and_then(|value| value.stroke_width.as_deref()),
                stroke_dash: appearance.and_then(|value| value.stroke_dash.as_deref()),
                animated: appearance.and_then(|value| value.animated.as_deref()),
                border_radius: edge.border_radius.as_deref(),
                ..EdgeStyle::default()
            },
            label: edge.label.as_ref().map(|label| LabelMetadata {
                text: &label.text,
                position: 0,
                size: label_dimensions(label),
            }),
        }
    }
}

struct MetadataRecords<'a> {
    directions: Vec<(Option<i64>, i64)>,
    nodes: Vec<NodeMetadata<'a>>,
    edges: Vec<EdgeMetadata<'a>>,
}

impl MetadataRecords<'_> {
    fn view(&self, root_hierarchy: bool) -> GraphMetadata<'_> {
        GraphMetadata {
            root_hierarchy,
            directions: &self.directions,
            nodes: &self.nodes,
            edges: &self.edges,
        }
    }
}

fn validation_error(error: ValidationError) -> Error {
    match error {
        ValidationError::Cancelled => Error::Cancelled,
        _ => Error::InvalidGraph,
    }
}

fn dimensions(width: f64, height: f64) -> Dimensions {
    Dimensions { width, height }
}

fn label_dimensions(label: &Label) -> Dimensions {
    dimensions(label.width, label.height)
}
