// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/{codec,representation}.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{GraphArena, ViewId};
use crate::route_output::Anchor;

#[derive(Default)]
pub(super) struct RecordMetadata {
    pub(super) nodes: HashMap<usize, NodeMetadata>,
    pub(super) edges: HashMap<usize, EdgeMetadata>,
    pub(super) tree_orientations: HashMap<usize, i64>,
    pub(super) hierarchy_levels: HashMap<(usize, usize), i64>,
    pub(super) cluster_arrangements: HashMap<usize, [String; 2]>,
    direction_entries: HashMap<usize, HashSet<Option<usize>>>,
}

#[derive(Clone, Default)]
pub(super) struct NodeMetadata {
    pub(super) explicit_empty_d2_id: bool,
    pub(super) raw_font_size: Option<i64>,
    pub(super) raw_columns: Option<i64>,
}

#[derive(Clone, Default)]
pub(super) struct EdgeMetadata {
    pub(super) explicit_empty_d2_id: bool,
    pub(super) style: SourceEdgeStyle,
    pub(super) endpoint_positions: [i8; 2],
    pub(super) unsupported_label_position: i8,
    pub(super) raw_columns: [Option<i64>; 2],
    pub(super) null_route_points: HashSet<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(in crate::layout_graph) struct SourceStyleScalar {
    #[serde(alias = "Value")]
    pub(in crate::layout_graph) value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::layout_graph) struct SourceEdgeStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) opacity: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) fill: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) fill_pattern: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke_width: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) stroke_dash: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) border_radius: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) shadow: Option<SourceStyleScalar>,
    #[serde(rename = "3d", skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) three_dee: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) multiple: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font_size: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) font_color: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) animated: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) bold: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) italic: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) underline: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) filled: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) double_border: Option<SourceStyleScalar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::layout_graph) text_transform: Option<SourceStyleScalar>,
}

impl GraphArena {
    pub(in crate::layout_graph) fn set_source_edge_style(
        &mut self,
        slot: usize,
        style: SourceEdgeStyle,
    ) {
        if let Some(record) = self.graph_json_metadata.edges.get_mut(&slot) {
            record.style = style;
        } else if style != SourceEdgeStyle::default() {
            self.graph_json_metadata.edges.insert(
                slot,
                EdgeMetadata {
                    style,
                    ..EdgeMetadata::default()
                },
            );
        }
    }

    /// Authored styles retain their fill scalar. Prepared graphs may supply
    /// the already resolved paint flag in the route metadata.
    pub(crate) fn source_edge_label_has_fill(&self, slot: usize) -> bool {
        self.graph_json_metadata
            .edges
            .get(&slot)
            .and_then(|record| record.style.fill.as_ref())
            .is_some_and(|fill| !fill.value.is_empty())
            || self
                .edge_route_metadata
                .get(&slot)
                .is_some_and(|metadata| metadata.label_has_fill)
    }

    #[cfg(test)]
    pub(in crate::layout_graph) fn source_edge_style_mut(
        &mut self,
        slot: usize,
    ) -> &mut SourceEdgeStyle {
        &mut self.graph_json_metadata.edges.get_mut(&slot).unwrap().style
    }
}

impl RecordMetadata {
    pub(super) fn set_raw_columns(&mut self, node: usize, value: Option<i64>) {
        if let Some(metadata) = self.nodes.get_mut(&node) {
            metadata.raw_columns = value;
        } else if value.is_some() {
            self.nodes.insert(
                node,
                NodeMetadata {
                    raw_columns: value,
                    ..NodeMetadata::default()
                },
            );
        }
    }

    pub(super) fn copy_node(&mut self, target: usize, source: &Self, slot: usize) {
        copy_metadata(&mut self.nodes, target, &source.nodes, slot);
    }

    pub(super) fn copy_edge(&mut self, target: usize, source: &Self, slot: usize) {
        copy_metadata(&mut self.edges, target, &source.edges, slot);
    }

    pub(super) fn capture_edge(&self, slot: usize) -> Option<EdgeMetadata> {
        self.edges.get(&slot).cloned()
    }

    pub(super) fn restore_edge(&mut self, slot: usize, record: Option<EdgeMetadata>) {
        if let Some(record) = record {
            self.edges.insert(slot, record);
        } else {
            self.edges.remove(&slot);
        }
    }

    pub(super) fn copy_tree(&mut self, target: usize, source: &Self, slot: usize) {
        copy_metadata(
            &mut self.tree_orientations,
            target,
            &source.tree_orientations,
            slot,
        );
    }

    pub(super) fn copy_cluster(&mut self, target: usize, source: &Self, slot: usize) {
        copy_metadata(
            &mut self.cluster_arrangements,
            target,
            &source.cluster_arrangements,
            slot,
        );
    }

    pub(super) fn copy_rank(
        &mut self,
        target: (usize, usize),
        source: &Self,
        slot: (usize, usize),
    ) {
        copy_metadata(
            &mut self.hierarchy_levels,
            target,
            &source.hierarchy_levels,
            slot,
        );
    }

    pub(super) fn has_non_edge_label_position(&self, edge: usize) -> bool {
        self.edges.get(&edge).is_some_and(|record| {
            record.unsupported_label_position != 0
                || record
                    .endpoint_positions
                    .iter()
                    .any(|&position| position != 0 && source_edge_anchor(position).is_none())
        })
    }

    pub(super) fn null_route_points(&self, edge: usize) -> Option<&HashSet<usize>> {
        self.edges
            .get(&edge)
            .map(|record| &record.null_route_points)
            .filter(|points| !points.is_empty())
    }
}

fn copy_metadata<K: Eq + std::hash::Hash, V: Clone>(
    target: &mut HashMap<K, V>,
    new_key: K,
    source: &HashMap<K, V>,
    old_key: K,
) {
    if let Some(record) = source.get(&old_key) {
        target.insert(new_key, record.clone());
    }
}

impl GraphArena {
    /// The Go direction table distinguishes a missing key from an explicit
    /// neutral direction. A shared source view sees the same key set.
    pub(crate) fn source_direction_is_defined(&self, view: ViewId, node: Option<usize>) -> bool {
        self.directions(view).contains_key(&node)
            || self
                .graph_json_metadata
                .direction_entries
                .get(&self.view(view).entities.directions)
                .is_some_and(|entries| entries.contains(&node))
    }

    pub(crate) fn record_unset_source_direction(&mut self, view: ViewId, node: Option<usize>) {
        let table = self.view(view).entities.directions;
        self.graph_json_metadata
            .direction_entries
            .entry(table)
            .or_default()
            .insert(node);
    }

    pub(super) fn unset_source_directions(
        &self,
        view: ViewId,
    ) -> impl Iterator<Item = Option<usize>> + '_ {
        self.graph_json_metadata
            .direction_entries
            .get(&self.view(view).entities.directions)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |node| !self.directions(view).contains_key(node))
    }
}

pub(crate) fn source_edge_anchor(code: i8) -> Option<Anchor> {
    match code {
        1 => Some(Anchor::OutsideTopLeft),
        2 => Some(Anchor::OutsideTopCenter),
        3 => Some(Anchor::OutsideTopRight),
        10 => Some(Anchor::OutsideBottomLeft),
        11 => Some(Anchor::OutsideBottomCenter),
        12 => Some(Anchor::OutsideBottomRight),
        16 => Some(Anchor::InsideMiddleLeft),
        17 => Some(Anchor::InsideMiddleCenter),
        18 => Some(Anchor::InsideMiddleRight),
        34 => Some(Anchor::UnlockedTop),
        35 => Some(Anchor::UnlockedMiddle),
        36 => Some(Anchor::UnlockedBottom),
        _ => None,
    }
}

pub(in crate::layout_graph) fn source_anchor_position(anchor: Anchor) -> i8 {
    match anchor {
        Anchor::OutsideTopLeft => 1,
        Anchor::OutsideTopCenter => 2,
        Anchor::OutsideTopRight => 3,
        Anchor::OutsideBottomLeft => 10,
        Anchor::OutsideBottomCenter => 11,
        Anchor::OutsideBottomRight => 12,
        Anchor::InsideMiddleLeft => 16,
        Anchor::InsideMiddleCenter => 17,
        Anchor::InsideMiddleRight => 18,
        Anchor::UnlockedTop => 34,
        Anchor::UnlockedMiddle => 35,
        Anchor::UnlockedBottom => 36,
    }
}
