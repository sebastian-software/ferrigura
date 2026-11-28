// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2layouts/d2talalayout/{layout,result}.go,
// internal/engine/pipeline.go, and internal/quality/{labels,scoring}.go.

use std::collections::HashSet;

use crate::compound::EdgeCaptionLocation;
use crate::flat::{FlatSeed, body_box, validate_authored};
use crate::layout_graph::{LayoutGraph, Shape, leaf_clusters::Endpoint};
use crate::limits::Cancellation;
use crate::quality::{Box, EvaluationError, PositionedEdge, PositionedGraph, PositionedNode};
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedEdge, RoutedLabel};
use crate::{Error, Graph, Layout, NodeGeometry};

use super::{
    Placement, balance_initial_routes, dejitter_initial_routes, fix_cluster_route_branches, place,
    prepare_routing, route_initial,
};

pub(crate) struct ClusteredFlat<'a> {
    input: &'a Graph,
    graph: LayoutGraph,
}

impl<'a> ClusteredFlat<'a> {
    pub(crate) fn new(input: &'a Graph, mut graph: LayoutGraph) -> Result<Self, Error> {
        if input.nodes.iter().any(|node| node.is_group)
            || graph.roots.len() != graph.nodes.len()
            || graph.nodes.iter().any(|node| {
                node.shape != Shape::Square
                    || node
                        .label
                        .as_ref()
                        .is_some_and(|label| label.width > 0.0 || label.height > 0.0)
            })
            || graph.edges.iter().any(|edge| edge.from == edge.to)
            || graph.flat_components().len() != 1
        {
            return Err(Error::UnsupportedGraph);
        }
        let mut pairs = HashSet::new();
        if graph
            .edges
            .iter()
            .any(|edge| !pairs.insert((edge.from.min(edge.to), edge.from.max(edge.to))))
        {
            return Err(Error::UnsupportedGraph);
        }
        graph.prescale();
        let trees = graph.tree_preprocess()?;
        let grouped = !graph.leaf_clusters(&trees, &[])?.clusters.is_empty();
        let isolated = trees.nodes.len() == 1 && trees.edges.is_empty();
        // The hierarchy builder rejects a component with an ineligible node.
        // Discovery runs on the active scope after detaching the trees.
        let hierarchy = graph.hierarchy_for(&trees);
        if !trees.tree_roots.iter().any(|roots| !roots.is_empty())
            || !grouped && !isolated
            || grouped && graph.edges.iter().any(|edge| edge.label.is_some())
            || hierarchy.candidates.len() == trees.nodes.len()
        {
            return Err(Error::UnsupportedGraph);
        }
        Ok(Self { input, graph })
    }

    pub(crate) fn layout(&self, seed: i64) -> Result<FlatSeed, Error> {
        let mut placed = place(&self.graph, seed, |_| {})?;
        prepare_routing(&self.graph, &mut placed, |_, _| {}, |_| {})?;
        let mut routes = route_initial(&self.graph, &placed, |_, _, _| {})?;
        if dejitter_initial_routes(&self.graph, &mut placed, &mut routes)? {
            routes = route_initial(&self.graph, &placed, |_, _, _| {})?;
        }
        let mut balanced = balance_initial_routes(&self.graph, &placed, &routes)?;
        fix_cluster_route_branches(&placed, &mut balanced)?;
        let captions = self.edge_captions(&placed, &balanced)?;
        let mut nodes = balanced.nodes;
        let mut edges: Vec<_> = balanced
            .edges
            .into_iter()
            .zip(captions)
            .map(|(route, label)| RoutedEdge {
                id: route.id,
                points: route.points,
                label,
                reversed_for_layout: false,
            })
            .collect();
        crate::normalize::normalize_routed(&mut nodes, &mut edges)?;
        let positioned = self.positioned(&placed, &nodes, &edges)?;
        let evaluation =
            crate::quality::evaluate(&positioned, None).map_err(|error| match error {
                EvaluationError::InvalidGeometry => Error::InvalidGraph,
                EvaluationError::ResourceLimit
                | EvaluationError::WorkLimit
                | EvaluationError::Cancelled => Error::WorkLimit,
            })?;
        let (nodes, edges) = self.authored(placed, nodes, edges)?;
        validate_authored(&self.graph, &nodes, &edges)?;
        Ok(FlatSeed {
            seed,
            score: evaluation.score,
            work: evaluation.work,
            layout: Layout {
                nodes,
                edges: crate::route_output::project(edges)?,
            },
        })
    }

    fn edge_captions(
        &self,
        placed: &Placement,
        layout: &Layout,
    ) -> Result<Vec<Option<RoutedLabel>>, Error> {
        if self.graph.edges.iter().all(|edge| edge.label.is_none()) {
            return Ok(vec![None; layout.edges.len()]);
        }
        let nodes = placed
            .workspace
            .nodes
            .iter()
            .map(|node| match node {
                Endpoint::Node(index) => Ok(*index),
                Endpoint::Vessel(_) => Err(Error::InvalidGraph),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let graph = self.graph.reordered(&nodes, &placed.workspace.edges)?;
        let mut hints = vec![None; self.graph.edges.len()];
        for tree in &placed.attachments {
            hints[tree.edge] = tree.hint.map(|anchor| EdgeCaptionLocation {
                anchor,
                percentage: tree.percentage,
                fixed: false,
            });
        }
        let hints = placed
            .workspace
            .edges
            .iter()
            .map(|&edge| hints[edge])
            .collect::<Vec<_>>();
        let bodies = layout.nodes.iter().map(body_box).collect::<Vec<_>>();
        let paths = layout
            .edges
            .iter()
            .map(|edge| edge.points.clone())
            .collect::<Vec<_>>();
        Ok(crate::labeling::place_compound_with_tree_hints(
            &graph,
            &bodies,
            &paths,
            &[],
            Some(&hints),
            Cancellation::None,
        )?
        .edge_labels)
    }

    fn positioned(
        &self,
        placed: &Placement,
        nodes: &[NodeGeometry],
        edges: &[RoutedEdge],
    ) -> Result<PositionedGraph, Error> {
        let mut clusters = vec![None; self.graph.nodes.len()];
        for (cluster, vessel) in placed.workspace.clusters.iter().enumerate() {
            for &member in &vessel.members {
                clusters[member] = Some(nodes.len() + cluster);
            }
        }
        let mut slots = vec![None; self.graph.nodes.len()];
        let nodes = nodes
            .iter()
            .zip(&placed.workspace.nodes)
            .enumerate()
            .map(|(slot, (node, endpoint))| {
                let Endpoint::Node(index) = *endpoint else {
                    return Err(Error::InvalidGraph);
                };
                slots[index] = Some(slot);
                Ok(PositionedNode {
                    body: body_box(node),
                    container: None,
                    effective_container: None,
                    ancestry_parent: clusters[index],
                    is_container: false,
                    clustered: clusters[index].is_some(),
                    label: Some(Box {
                        x: node.x + node.width / 2.0,
                        y: node.y + node.height / 2.0,
                        width: 0.0,
                        height: 0.0,
                    }),
                    outside_label: false,
                    icon: None,
                    outside_icon_reserve: None,
                    fixed_top_left: None,
                    modifier_extension: None,
                    loop_offsets: [0.0; 4],
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let edges = edges
            .iter()
            .zip(&placed.workspace.edges)
            .map(|(route, &index)| {
                let edge = &self.graph.edges[index];
                Ok(PositionedEdge {
                    source: slots[edge.from].ok_or(Error::InvalidGraph)?,
                    target: slots[edge.to].ok_or(Error::InvalidGraph)?,
                    points: route.points.clone(),
                    label: route.label.and_then(|label| {
                        let top_left = label.top_left(&route.points, LAYOUT_STROKE_WIDTH)?;
                        Some(Box {
                            x: top_left.x,
                            y: top_left.y,
                            width: label.width,
                            height: label.height,
                        })
                    }),
                    label_is_positioned: route.label.is_some(),
                    source_arrowhead_label: None,
                    target_arrowhead_label: None,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PositionedGraph {
            nodes,
            edges,
            detached_ancestry: vec![None; placed.workspace.clusters.len()],
        })
    }

    fn authored(
        &self,
        placed: Placement,
        nodes: Vec<NodeGeometry>,
        edges: Vec<RoutedEdge>,
    ) -> Result<(Vec<NodeGeometry>, Vec<RoutedEdge>), Error> {
        let mut ordered_nodes = vec![None; self.graph.nodes.len()];
        for (mut node, endpoint) in nodes.into_iter().zip(placed.workspace.nodes) {
            let Endpoint::Node(index) = endpoint else {
                return Err(Error::InvalidGraph);
            };
            node.id
                .clone_from(&self.input.nodes[self.graph.nodes[index].input_index].id);
            ordered_nodes[index] = Some(node);
        }
        let mut ordered_edges: Vec<_> = (0..self.graph.edges.len()).map(|_| None).collect();
        for (mut route, index) in edges.into_iter().zip(placed.workspace.edges) {
            route.id.clone_from(&self.input.edges[index].id);
            route.reversed_for_layout = self.graph.edges[index].reversed_for_layout;
            ordered_edges[index] = Some(route);
        }
        Ok((
            ordered_nodes
                .into_iter()
                .collect::<Option<_>>()
                .ok_or(Error::InvalidGraph)?,
            ordered_edges
                .into_iter()
                .collect::<Option<_>>()
                .ok_or(Error::InvalidGraph)?,
        ))
    }
}
