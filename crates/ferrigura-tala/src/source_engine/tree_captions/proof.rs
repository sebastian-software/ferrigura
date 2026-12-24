// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize, Serializer};

use super::{
    Authored, TreeCaptionSource, competing_captions, refine_competing_captions,
    refine_competing_captions_observed,
};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::Appearance;
use crate::layout_graph::{
    Direction, LayoutGraph,
    source_views::{
        EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, GraphArena, HierarchyId,
        HierarchyView, SequenceEdgeFacts, TreeId, TreeView,
    },
};
use crate::limits::Cancellation;
use crate::node_shape::D2ShapeKind;
use crate::route_output::Anchor;
use crate::{Error, Graph, Point};

#[derive(Deserialize)]
#[serde(tag = "kind", content = "input", rename_all = "camelCase")]
pub enum SourceTreeCaptionScenario {
    Replay(Box<Replay>),
    Measured(Graph),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replay {
    authored: Authored,
    refine_routes: bool,
    root_hierarchy: bool,
    graph: LayoutGraph,
    nodes: Vec<ReplayNode>,
    edges: Vec<ReplayEdge>,
    trees: Vec<ReplayTree>,
    tree_roots: Vec<(usize, Vec<usize>)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayNode {
    point: Point,
    shape: String,
    caption: Option<i8>,
    icon: Option<i8>,
    invisible: bool,
    hierarchy: Option<usize>,
    force_hierarchy: bool,
    nears: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayEdge {
    points: Vec<Point>,
    invisible: bool,
    columns: [Option<usize>; 2],
    arrows: [String; 2],
    stroke: Option<String>,
    label_has_fill: bool,
    endpoint_size: [Option<[f64; 2]>; 2],
    endpoint_text: [Option<String>; 2],
    anchor: Option<Anchor>,
    percentage: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayTree {
    node: usize,
    parent: Option<usize>,
    children: Vec<usize>,
    edge: Option<usize>,
    direction: Option<Direction>,
}

impl Replay {
    pub(super) fn prepare(self) -> Result<(GraphArena, TreeCaptionSource, bool), Error> {
        if self.nodes.len() != self.graph.nodes.len()
            || self.edges.len() != self.graph.edges.len()
            || self.authored.nodes.len() != self.nodes.len()
        {
            return Err(Error::InvalidGraph);
        }
        let mut arena = GraphArena::from_layout_graph(self.graph);
        let root = arena.root();
        arena.view_mut(root).is_root_hierarchy = self.root_hierarchy;
        let mut hierarchy = HierarchyView::default();
        for (slot, record) in self.nodes.into_iter().enumerate() {
            let state = &mut arena.node_state[slot];
            state.top_left = Some(record.point);
            state.source_shape = D2ShapeKind::from_type_name(&record.shape);
            state.source_shape_is_unset = record.shape.is_empty();
            state.invisible = record.invisible;
            state.force_hierarchy = record.force_hierarchy;
            state.nears.extend(record.nears);
            if let Some(level) = record.hierarchy {
                state.hierarchy = Some(HierarchyId(0));
                hierarchy.level_count = hierarchy.level_count.max(level + 1);
                hierarchy.levels.insert(slot, level);
            }
            arena.set_decoration_positions(slot, record.caption, record.icon);
        }
        if hierarchy.level_count > 0 {
            arena.hierarchy_records.push(hierarchy);
        }
        for (slot, record) in self.edges.into_iter().enumerate() {
            arena.edge_routes.insert(slot, record.points);
            arena.edge_arrowheads.insert(slot, record.arrows);
            if record.invisible {
                arena.sequence_edge_facts.insert(
                    slot,
                    SequenceEdgeFacts {
                        invisible: true,
                        ..Default::default()
                    },
                );
            }
            if record.columns.iter().any(Option::is_some) {
                arena.edge_columns.insert(slot, record.columns);
            }
            let endpoint = EdgeEndpointLabels::from_authored(
                record.endpoint_size,
                record.stroke.as_ref().and_then(|width| width.parse().ok()),
                record.endpoint_text.each_ref().map(|text| text.as_deref()),
            );
            if record.endpoint_size.iter().any(Option::is_some) {
                arena.edge_endpoint_labels.insert(slot, endpoint);
            }
            let appearance = Appearance {
                stroke_width: record.stroke,
                ..Default::default()
            };
            arena.edge_route_metadata.insert(
                slot,
                EdgeRouteMetadata {
                    appearance,
                    endpoint_text: record.endpoint_text,
                    label_has_fill: record.label_has_fill,
                },
            );
            if record.anchor.is_some() {
                arena.edge_labels.insert(
                    slot,
                    EdgeLabelState {
                        anchor: record.anchor,
                        percentage: record.percentage,
                        fixed: false,
                    },
                );
            }
        }
        let mut trees = FastHashMap::default();
        for record in self.trees {
            trees.insert(record.node, TreeId(arena.tree_records.len()));
            arena.tree_records.push(TreeView {
                node: record.node,
                parent: record.parent.map(TreeId),
                children: record.children.into_iter().map(TreeId).collect(),
                sentinel_edge: record.edge,
                orientation: record.direction,
            });
        }
        arena.replace_node_to_tree(root, trees);
        arena.replace_trees(
            root,
            self.tree_roots
                .into_iter()
                .map(|(node, children)| (node, children.into_iter().map(TreeId).collect()))
                .collect(),
        );
        let source = TreeCaptionSource {
            node_count: self.authored.nodes.len(),
            authored: Some(self.authored),
        };
        Ok((arena, source, self.refine_routes))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Observation {
    supports: bool,
    competing: bool,
    entry: Drawing,
    face: Drawing,
    tile: Drawing,
}

#[derive(Serialize, PartialEq, Debug)]
struct Drawing {
    nodes: Vec<(i64, Option<FloatPoint>)>,
    edges: Vec<(i64, Vec<FloatPoint>)>,
}

#[derive(Debug, PartialEq)]
struct FloatPoint(Point);

impl Serialize for FloatPoint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        [self.0.x, self.0.y]
            .map(|value| format!("{:016x}", value.to_bits()))
            .serialize(serializer)
    }
}

fn drawing(arena: &GraphArena) -> Drawing {
    let view = arena.view(arena.root());
    Drawing {
        nodes: view
            .nodes
            .iter()
            .map(|&slot| {
                (
                    arena.ordered_graph.nodes[slot].id,
                    arena.node_state[slot].top_left.map(FloatPoint),
                )
            })
            .collect(),
        edges: view
            .edges
            .iter()
            .map(|&slot| {
                (
                    arena.ordered_graph.edges[slot].id,
                    arena
                        .edge_routes
                        .get(&slot)
                        .map_or(&[][..], |points| points.as_slice())
                        .iter()
                        .copied()
                        .map(FloatPoint)
                        .collect(),
                )
            })
            .collect(),
    }
}

pub(super) fn observe(input: SourceTreeCaptionScenario) -> Result<Observation, Error> {
    let (mut arena, source, refine_routes) = match input {
        SourceTreeCaptionScenario::Replay(replay) => replay.prepare()?,
        SourceTreeCaptionScenario::Measured(graph) => {
            let arena = GraphArena::from_layout_graph(LayoutGraph::translate(&graph)?);
            let source = TreeCaptionSource::measured(&arena);
            (arena, source, true)
        }
    };
    let root = arena.root();
    let supports = source.supports_comparison();
    let competing = competing_captions(&arena, root);
    let entry = drawing(&arena);
    let mut face = None;
    if refine_routes && competing && supports {
        refine_competing_captions_observed(&mut arena, &source, Cancellation::None, |arena| {
            face = Some(drawing(arena));
        })?;
    } else if refine_routes {
        refine_competing_captions(&mut arena, &source, Cancellation::None)?;
    }
    let tile = drawing(&arena);
    Ok(Observation {
        supports,
        competing,
        entry,
        face: face.unwrap_or_else(|| drawing(&arena)),
        tile,
    })
}

/// Observes the competing-caption branch on a positioned source graph.
/// # Errors
/// Returns a malformed input or selected route error.
pub fn source_tree_caption_checkpoint(
    input: Vec<SourceTreeCaptionScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}
