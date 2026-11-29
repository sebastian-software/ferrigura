// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/codec.go.

use std::{
    collections::{HashMap, HashSet},
    fmt,
};

use super::{GraphArena, ViewId, preflight::PreflightError};
use crate::limits::{Cancellation, WorkError};

mod decode;
mod encode;
mod format;
mod preflight;
pub(super) mod proof;
mod wire;
pub(crate) use wire::edge_anchor as source_edge_anchor;
pub(in crate::layout_graph) use wire::{
    Scalar as SourceStyleScalar, Style as SourceEdgeStyle,
    anchor_position as source_anchor_position,
};

#[derive(Default)]
pub(super) struct RecordMetadata {
    nodes: HashMap<usize, NodeMetadata>,
    edges: HashMap<usize, EdgeMetadata>,
    tree_orientations: HashMap<usize, i64>,
    hierarchy_levels: HashMap<(usize, usize), i64>,
    cluster_arrangements: HashMap<usize, [String; 2]>,
    direction_entries: HashMap<usize, HashSet<Option<usize>>>,
}

#[derive(Clone, Default)]
struct NodeMetadata {
    explicit_empty_d2_id: bool,
    raw_font_size: Option<i64>,
    raw_columns: Option<i64>,
}

#[derive(Clone, Default)]
pub(super) struct EdgeMetadata {
    explicit_empty_d2_id: bool,
    style: wire::Style,
    endpoint_positions: [i8; 2],
    unsupported_label_position: i8,
    raw_columns: [Option<i64>; 2],
    null_route_points: HashSet<usize>,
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
                    .any(|&position| position != 0 && wire::edge_anchor(position).is_none())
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

#[derive(Debug)]
pub(crate) enum GraphJsonError {
    Invalid(String),
    Preflight(PreflightError),
    Work(WorkError),
    Json(serde_json::Error),
}

impl GraphJsonError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

impl From<WorkError> for GraphJsonError {
    fn from(error: WorkError) -> Self {
        Self::Work(error)
    }
}

impl fmt::Display for GraphJsonError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => out.write_str(error),
            Self::Preflight(PreflightError::MissingRecord(kind)) => {
                write!(out, "TALA engine topology contains nil {kind}")
            }
            Self::Preflight(PreflightError::Cycle(kind)) => write!(out, "TALA engine {kind} cycle"),
            Self::Preflight(PreflightError::Depth("tree child" | "tree parent")) => {
                write!(
                    out,
                    "TALA engine tree depth exceeds limit {}",
                    crate::limits::MAX_TOPOLOGY_DEPTH
                )
            }
            Self::Preflight(PreflightError::TreeNode(id)) => {
                write!(out, "TALA engine node {id} is owned by multiple trees")
            }
            Self::Preflight(
                PreflightError::TreeOwnership(message) | PreflightError::TreeIndex(message),
            ) => {
                write!(out, "TALA engine {message}")
            }
            Self::Preflight(error) => write!(out, "{error:?}"),
            Self::Work(error) => error.fmt(out),
            Self::Json(error) => {
                let message = error.to_string();
                if let Some(field) = message
                    .strip_prefix("unknown field `")
                    .and_then(|rest| rest.split('`').next())
                {
                    write!(out, "json: unknown field {field:?}")
                } else {
                    out.write_str(&message)
                }
            }
        }
    }
}

impl std::error::Error for GraphJsonError {}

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

impl GraphArena {
    /// Encodes a source view using pinned Go's graph ownership and wire references.
    pub(crate) fn marshal_source_graph(
        source: Option<(&Self, ViewId)>,
        cancellation: Option<Cancellation<'_>>,
    ) -> Result<Vec<u8>, GraphJsonError> {
        let graph = encode::serialize(source, cancellation)?;
        format::marshal(&graph)
    }
}

impl GraphArena {
    /// Decodes the pinned Go graph wire format, publishing only on success.
    pub(crate) fn unmarshal_source_graph(
        data: &[u8],
        destination: Option<&mut Self>,
        cancellation: Option<Cancellation<'_>>,
    ) -> Result<(), GraphJsonError> {
        use serde::{Deserialize, de::IgnoredAny};
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut parser = serde_json::Deserializer::from_slice(data);
            let graph =
                Option::<wire::Graph>::deserialize(&mut parser).map_err(GraphJsonError::Json)?;
            if parser.end().is_err() {
                IgnoredAny::deserialize(&mut parser).map_err(GraphJsonError::Json)?;
                return Err(GraphJsonError::invalid("graph JSON contains trailing data"));
            }
            decode::deserialize(graph.as_ref(), destination, cancellation)
        }))
        .unwrap_or_else(|_| {
            Err(GraphJsonError::invalid(
                "deserialize graph failed due to an internal invariant",
            ))
        })
    }
}

#[cfg(test)]
mod tests;
