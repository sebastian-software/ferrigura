// SPDX-License-Identifier: MPL-2.0
// The native flat component uses D2 TALA's ordinary placement and routing stages.

use std::collections::HashMap;

use serde::Serialize;

use crate::balance::{
    PositionedBalanceEdge, PositionedBalanceNode, balance_positioned_routes_with_clusters,
};
use crate::layout_graph::{LayoutGraph, OrientationTrial};
use crate::ovg_seed::flat_search::{
    Appearance, DetourNode, DetourPolicy, FixedLoop, FlatSearch, OrdinaryEdge, PositionedOutline,
    PositionedText, Rectangle, RouteObstacles, SelectedNodeText, SelectedRouteLabels,
    SelectedRouteText, ShortcutInventory, TextOwner, Weights, can_refine_labeled_lanes,
    nudge_edge_channels_with_obstacles, refine_labeled_lanes, refine_ordinary_detours_with_policy,
    refine_ordinary_fan_lanes, refine_ordinary_label_routes, reorder_duplicate_routes,
    selected_routes_are_safe_with_bodies, shortcut_edge_routes_with_obstacles, swap_ports,
    trace_shape_borders,
};
use crate::ovg_seed::{PortShape, linked_visibility_with_port_shapes_and_ids};
use crate::quality::loop_inspection::{LoopEdge, LoopInspection, LoopNode, inspect_loop_clearance};
use crate::quality::{Box, EvaluationError, PositionedEdge, PositionedGraph, PositionedNode};
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedEdge, RoutedLabel};
use crate::routing::loops_by_host;
use crate::seed_selection::completed::{
    AuthoredEdge, AuthoredTopology, CompletedEdge, CompletedGraph, CompletedNode, Dimensions,
};
use crate::seed_selection::refinement::{TrialFailure, refine_validated_candidate};
use crate::seed_selection::{LayoutRun, LayoutScore, Scored};
use crate::sizeless::dejitter::{DejitterTopology, dejitter_with_topology};
use crate::sizeless::measured::{MeasuredComponent, MeasuredSplit};
use crate::{EdgeGeometry, Error, Graph, Layout, NodeGeometry, Point};

const MAX_ROUTE_WORK: usize = 3 * 120_000_000;
const MAX_ROUTE_STAGE_WORK: usize = 50_000_000;

/// Captures positioned nodes and balanced edges for a prepared flat seed.
///
/// # Errors
/// Rejects invalid graphs, unsupported topology, and exhausted layout work.
pub fn route_for_seed(graph: &Graph, seed: i64) -> Result<Layout, Error> {
    FlatWorkspace::new(graph)?
        .placement
        .route(seed, &mut OrientationTrial::default())
}

/// An evaluated seed and its authored layout.
#[derive(Serialize)]
pub struct FlatSeed {
    pub seed: i64,
    pub score: LayoutScore,
    pub work: u64,
    pub layout: Layout,
}

/// Runs one native seed through placement, routing, caption placement and scoring.
/// # Errors
/// Rejects invalid graphs, unsupported flat topology and exhausted layout work.
pub fn layout_for_seed(graph: &Graph, seed: i64) -> Result<FlatSeed, Error> {
    match FlatWorkspace::new(graph) {
        Ok(workspace) => workspace.candidate(seed)?.finish(&workspace.translated),
        Err(Error::UnsupportedGraph) => {
            crate::layout_graph::ordinary_placement::ClusteredFlat::new(
                graph,
                LayoutGraph::translate(graph)?,
            )?
            .layout(seed)
        }
        Err(error) => Err(error),
    }
}

/// Evaluates the default seeds and returns the selected candidate.
/// # Errors
/// Returns an input error or the failure reported by the unsuccessful seed attempts.
pub fn default_layout(graph: &Graph) -> Result<FlatSeed, Error> {
    select_layout(
        graph,
        LayoutGraph::translate(graph)?,
        &LayoutRun::with_defaults(),
    )
}

pub(crate) fn production_layout(
    graph: &Graph,
    translated: LayoutGraph,
    run: &LayoutRun<'_>,
) -> Result<Layout, Error> {
    select_layout(graph, translated, run).map(|seed| seed.layout)
}

fn select_layout(
    graph: &Graph,
    translated: LayoutGraph,
    run: &LayoutRun<'_>,
) -> Result<FlatSeed, Error> {
    match FlatWorkspace::from_translated(graph, translated.clone()) {
        Ok(workspace) => {
            let candidate = run.coordinate(|seed| {
                let candidate = workspace.candidate(seed)?;
                Ok(Scored {
                    score: candidate.score,
                    candidate,
                })
            })?;
            let oriented = workspace.selected_orientation(candidate);
            workspace
                .selected_loop_clearance(oriented)
                .finish(&workspace.translated)
        }
        Err(Error::UnsupportedGraph) => {
            let workspace =
                crate::layout_graph::ordinary_placement::ClusteredFlat::new(graph, translated)?;
            run.coordinate(|seed| {
                let candidate = workspace.layout(seed)?;
                Ok(Scored {
                    score: candidate.score,
                    candidate,
                })
            })
        }
        Err(error) => Err(error),
    }
}

enum FlatPlacement {
    Connected(MeasuredComponent),
    Split(MeasuredSplit),
}

impl FlatPlacement {
    fn master(&self) -> &MeasuredComponent {
        match self {
            Self::Connected(component) => component,
            Self::Split(placement) => &placement.master,
        }
    }

    fn route(&self, seed: i64, orientation: &mut OrientationTrial) -> Result<Layout, Error> {
        match self {
            Self::Connected(component) => {
                let nodes = component.place_for_trial(seed, orientation)?;
                let separate = orientation.separate_loop_corners;
                route_positioned(component, nodes, separate, |nodes, _| {
                    route_initial(component, nodes, &[], separate)
                })
            }
            Self::Split(placement) => {
                let nodes = placement.place_for_trial(seed, orientation)?;
                route_positioned(&placement.master, nodes, false, |nodes, previous| {
                    route_split(placement, nodes, previous)
                })
            }
        }
    }
}

struct FlatWorkspace {
    placement: FlatPlacement,
    translated: LayoutGraph,
    authored_node_order: Vec<usize>,
    authored_edge_order: Vec<usize>,
    can_separate_loop_corners: bool,
}

impl FlatWorkspace {
    fn new(graph: &Graph) -> Result<Self, Error> {
        Self::from_translated(graph, LayoutGraph::translate(graph)?)
    }

    fn from_translated(graph: &Graph, translated: LayoutGraph) -> Result<Self, Error> {
        let placement = match MeasuredComponent::new(graph, translated.clone()) {
            Ok(component) => FlatPlacement::Connected(component),
            Err(Error::UnsupportedGraph) => {
                FlatPlacement::Split(MeasuredSplit::new(graph, translated.clone())?)
            }
            Err(error) => return Err(error),
        };
        let master = placement.master();
        let connected_rectangles = matches!(placement, FlatPlacement::Connected(_))
            && master
                .port_shapes
                .iter()
                .all(|&shape| shape == PortShape::Square);
        let groups = loops_by_host(&master.graph);
        if !connected_rectangles && groups.values().any(|group| group.is_multi()) {
            return Err(Error::UnsupportedGraph);
        }
        let can_separate_loop_corners =
            connected_rectangles && groups.values().any(|group| group.can_separate_corners());
        let nodes: HashMap<_, _> = master
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let edges: HashMap<_, _> = master
            .graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| (edge.id.as_str(), index))
            .collect();
        let authored_node_order = translated
            .nodes
            .iter()
            .map(|node| {
                nodes
                    .get(graph.nodes[node.input_index].id.as_str())
                    .copied()
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let authored_edge_order = graph
            .edges
            .iter()
            .map(|edge| {
                edges
                    .get(edge.id.as_str())
                    .copied()
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            placement,
            translated,
            authored_node_order,
            authored_edge_order,
            can_separate_loop_corners,
        })
    }

    fn selected_orientation(&self, incumbent: FlatCandidate) -> FlatCandidate {
        if !incumbent.direction_eligible {
            return incumbent;
        }
        refine_validated_candidate(
            Scored {
                score: incumbent.score,
                candidate: incumbent,
            },
            || None,
            |before| {
                let candidate = self
                    .candidate_for_trial(
                        before.candidate.seed,
                        OrientationTrial {
                            distinct_directions: true,
                            ..OrientationTrial::default()
                        },
                    )
                    .map_err(|_| TrialFailure::Rejected)?;
                if candidate.score.area > before.score.area {
                    return Err(TrialFailure::Rejected);
                }
                crate::placement_axes::preserves_geometry(
                    (&self.translated, &before.candidate.positioned),
                    (&self.translated, &candidate.positioned),
                    true,
                )?;
                Ok(Scored {
                    score: candidate.score,
                    candidate,
                })
            },
        )
        .selected
        .candidate
    }

    fn selected_loop_clearance(&self, incumbent: FlatCandidate) -> FlatCandidate {
        if !self.can_separate_loop_corners {
            return incumbent;
        }
        refine_validated_candidate(
            Scored {
                score: incumbent.score,
                candidate: incumbent,
            },
            || None,
            |selected| {
                let before = self
                    .inspect_loops(&selected.candidate.positioned)
                    .filter(|inspection| inspection.conflicts() != 0)
                    .ok_or(TrialFailure::Rejected)?;
                let candidate = self
                    .candidate_for_trial(
                        selected.candidate.seed,
                        OrientationTrial {
                            separate_loop_corners: true,
                            ..OrientationTrial::default()
                        },
                    )
                    .map_err(|_| TrialFailure::Rejected)?;
                let after = self
                    .inspect_loops(&candidate.positioned)
                    .ok_or(TrialFailure::Rejected)?;
                if !after.improves(&before) {
                    return Err(TrialFailure::Rejected);
                }
                Ok(Scored {
                    score: candidate.score,
                    candidate,
                })
            },
        )
        .selected
        .candidate
    }

    fn inspect_loops(&self, positioned: &PositionedGraph) -> Option<LoopInspection> {
        let nodes: Vec<_> = self
            .translated
            .nodes
            .iter()
            .zip(&positioned.nodes)
            .map(|(node, placed)| LoopNode {
                id: node.id,
                rectangular: true,
                invisible: false,
                has_loop_offsets: placed.loop_offsets.iter().any(|offset| *offset != 0.0),
            })
            .collect();
        let edges: Vec<_> = self
            .translated
            .edges
            .iter()
            .map(|edge| LoopEdge {
                id: edge.id,
                invisible: false,
                curved: edge.is_curve,
            })
            .collect();
        inspect_loop_clearance(positioned, &nodes, &edges, None).ok()
    }

    fn candidate(&self, seed: i64) -> Result<FlatCandidate, Error> {
        self.candidate_for_trial(seed, OrientationTrial::default())
    }

    fn candidate_for_trial(
        &self,
        seed: i64,
        mut orientation: OrientationTrial,
    ) -> Result<FlatCandidate, Error> {
        let component = self.placement.master();
        let mut routed = self.placement.route(seed, &mut orientation)?;
        reorder_measured_duplicate_routes(component, &mut routed)?;
        crate::sizeless::repack_flat_routes(
            &component.graph,
            &mut routed,
            &component.obstacle_order,
        )?;
        let mut nodes: Vec<_> = self
            .authored_node_order
            .iter()
            .map(|&index| routed.nodes[index].clone())
            .collect();
        let bodies: Vec<_> = nodes.iter().map(body_box).collect();
        let mut paths: Vec<_> = self
            .authored_edge_order
            .iter()
            .map(|&index| std::mem::take(&mut routed.edges[index].points))
            .collect();
        let node_labels: Vec<_> = self
            .translated
            .nodes
            .iter()
            .map(|node| node.label.as_ref())
            .collect();
        let edge_labels: Vec<_> = self
            .translated
            .edges
            .iter()
            .map(|edge| edge.label.as_ref())
            .collect();
        let fixed_labels: Vec<_> = self
            .authored_edge_order
            .iter()
            .map(|&index| {
                let edge = &component.graph.edges[index];
                (edge.source == edge.target)
                    .then(|| crate::routing::rectangle_loop_label(edge))
                    .flatten()
            })
            .collect();
        let shapes: Vec<_> = self
            .translated
            .nodes
            .iter()
            .map(|node| node.shape.into())
            .collect();
        let captions = crate::labeling::place_shaped_ordinary(
            &bodies,
            &shapes,
            &node_labels,
            &paths,
            &edge_labels,
            &fixed_labels,
        )?;
        let connectors: Vec<_> = self
            .translated
            .edges
            .iter()
            .map(|edge| ordinary_edge([edge.from, edge.to], [edge.source_arrow, edge.target_arrow]))
            .collect();
        let labeled: Vec<_> = edge_labels.iter().map(Option::is_some).collect();
        let curved: Vec<_> = self
            .translated
            .edges
            .iter()
            .map(|edge| edge.is_curve)
            .collect();
        finish_positioned_routes(
            RouteObstacles {
                nodes: &nodes,
                edges: &connectors,
                shapes: Some(&shapes),
                parents: &[],
            },
            &mut paths,
            &labeled,
            &curved,
            &captions.node_boxes,
            &captions.edge_labels,
        )?;
        let mut edges: Vec<_> = paths
            .into_iter()
            .zip(captions.edge_labels.iter().copied())
            .enumerate()
            .map(|(index, (points, label))| RoutedEdge {
                id: component.graph.edges[self.authored_edge_order[index]]
                    .id
                    .clone(),
                points,
                label,
                reversed_for_layout: self.translated.edges[index].reversed_for_layout,
            })
            .collect();
        crate::normalize::normalize_routed(&mut nodes, &mut edges)?;
        self.validate(&nodes, &edges)?;
        let node_boxes = captions.node_boxes_for(nodes.iter().map(body_box));
        let positioned = self.positioned_graph(
            &nodes,
            &edges,
            &node_boxes,
            &captions.node_label_outside,
            &captions.edge_boxes,
            orientation.separate_loop_corners,
        );
        let evaluation =
            crate::quality::evaluate(&positioned, None).map_err(|error| match error {
                EvaluationError::InvalidGeometry => Error::InvalidGraph,
                EvaluationError::ResourceLimit
                | EvaluationError::WorkLimit
                | EvaluationError::Cancelled => Error::WorkLimit,
            })?;
        let node_text = node_boxes
            .into_iter()
            .zip(captions.node_label_outside)
            .map(|(area, outside)| {
                area.map(|area| SelectedNodeText {
                    area: caption_rectangle(area),
                    outside,
                })
            })
            .collect();
        Ok(FlatCandidate {
            seed,
            score: evaluation.score,
            work: evaluation.work,
            nodes,
            edges,
            node_text,
            positioned,
            direction_eligible: orientation.direction_eligible,
        })
    }

    fn validate(&self, nodes: &[NodeGeometry], edges: &[RoutedEdge]) -> Result<(), Error> {
        let component = self.placement.master();
        if nodes.len() != self.translated.nodes.len()
            || edges.len() != self.translated.edges.len()
            || nodes
                .iter()
                .zip(&self.authored_node_order)
                .any(|(body, &index)| body.id != component.graph.nodes[index].id)
            || edges
                .iter()
                .zip(&self.authored_edge_order)
                .any(|(route, &index)| route.id != component.graph.edges[index].id)
        {
            return Err(Error::InvalidGraph);
        }

        validate_authored(&self.translated, nodes, edges)
    }

    fn positioned_graph(
        &self,
        nodes: &[NodeGeometry],
        edges: &[RoutedEdge],
        node_boxes: &[Option<Box>],
        node_label_outside: &[bool],
        edge_boxes: &[Option<Box>],
        separate_loop_corners: bool,
    ) -> PositionedGraph {
        let loops = loops_by_host(&self.placement.master().graph);
        let nodes = nodes
            .iter()
            .zip(node_boxes)
            .zip(node_label_outside)
            .map(|((body, caption), outside)| PositionedNode {
                body: body_box(body),
                container: None,
                effective_container: None,
                ancestry_parent: None,
                is_container: false,
                clustered: false,
                label: *caption,
                outside_label: *outside,
                icon: None,
                outside_icon_reserve: None,
                fixed_top_left: None,
                modifier_extension: None,
                loop_offsets: loops.get(body.id.as_str()).map_or([0.0; 4], |edge| {
                    let reserve = edge.extents_with_corners(body, separate_loop_corners);
                    [reserve.left, reserve.top, reserve.right, reserve.bottom]
                }),
            })
            .collect();
        let edges = edges
            .iter()
            .zip(&self.translated.edges)
            .zip(edge_boxes)
            .map(|((route, edge), caption)| PositionedEdge {
                source: edge.from,
                target: edge.to,
                points: route.points.clone(),
                label: route.label.and_then(|anchor| {
                    anchor
                        .top_left(&route.points, LAYOUT_STROKE_WIDTH)
                        .map(|point| Box {
                            x: point.x,
                            y: point.y,
                            width: anchor.width,
                            height: anchor.height,
                        })
                }),
                label_is_positioned: caption.is_some(),
                source_arrowhead_label: None,
                target_arrowhead_label: None,
            })
            .collect();
        PositionedGraph {
            nodes,
            edges,
            detached_ancestry: Vec::new(),
        }
    }
}

pub(crate) fn validate_authored(
    translated: &LayoutGraph,
    nodes: &[NodeGeometry],
    edges: &[RoutedEdge],
) -> Result<(), Error> {
    if nodes.len() != translated.nodes.len() || edges.len() != translated.edges.len() {
        return Err(Error::InvalidGraph);
    }
    let node_ids: Vec<_> = translated.nodes.iter().map(|node| node.id).collect();
    let completed_nodes: Vec<_> = nodes
        .iter()
        .zip(&translated.nodes)
        .map(|(body, source)| CompletedNode {
            id: source.id,
            top_left: Some(Point {
                x: body.x,
                y: body.y,
            }),
            size: Dimensions {
                width: body.width,
                height: body.height,
            },
            label_size: source.label.as_ref().map(|caption| Dimensions {
                width: caption.width,
                height: caption.height,
            }),
        })
        .collect();
    let completed_edges: Vec<_> = edges
        .iter()
        .zip(&translated.edges)
        .map(|(route, source)| CompletedEdge {
            id: source.id,
            source: Some(source.from),
            target: Some(source.to),
            points: &route.points,
            label_percentage: route.label.map_or(0.0, |label| label.percentage),
            label_size: route.label.map(|label| Dimensions {
                width: label.width,
                height: label.height,
            }),
            source_arrowhead_label_size: None,
            target_arrowhead_label_size: None,
        })
        .collect();
    let expected_edges: Vec<_> = translated
        .edges
        .iter()
        .map(|edge| AuthoredEdge {
            id: edge.id,
            source: node_ids[edge.from],
            target: node_ids[edge.to],
        })
        .collect();
    CompletedGraph {
        nodes: &completed_nodes,
        edges: &completed_edges,
    }
    .validate_topology(
        &AuthoredTopology {
            node_ids: &node_ids,
            edges: &expected_edges,
        },
        Default::default(),
        &|| false,
    )
    .map(|_| ())
    .map_err(|_| Error::InvalidGraph)
}

struct FlatCandidate {
    seed: i64,
    score: LayoutScore,
    work: u64,
    nodes: Vec<NodeGeometry>,
    edges: Vec<RoutedEdge>,
    node_text: Vec<Option<SelectedNodeText>>,
    positioned: PositionedGraph,
    direction_eligible: bool,
}

impl FlatCandidate {
    fn finish(mut self, translated: &LayoutGraph) -> Result<FlatSeed, Error> {
        if let Ok(Some(selected)) = self.refine_routes(translated) {
            for (edge, path) in self.edges.iter_mut().zip(selected) {
                edge.points = path;
            }
        }
        Ok(FlatSeed {
            seed: self.seed,
            score: self.score,
            work: self.work,
            layout: Layout {
                nodes: self.nodes,
                edges: crate::route_output::project(self.edges)?,
            },
        })
    }

    fn refine_routes(&self, translated: &LayoutGraph) -> Result<Option<Vec<Vec<Point>>>, Error> {
        let connectors = translated
            .edges
            .iter()
            .map(|edge| ordinary_edge([edge.from, edge.to], [edge.source_arrow, edge.target_arrow]))
            .collect::<Vec<_>>();
        let authored = translated
            .edges
            .iter()
            .map(|edge| SelectedRouteLabels {
                main: edge.label.is_some(),
                endpoints: [false; 2],
            })
            .collect::<Vec<_>>();
        let baseline = self
            .edges
            .iter()
            .map(|edge| edge.points.clone())
            .collect::<Vec<_>>();
        let rectangular: Vec<_> = translated
            .nodes
            .iter()
            .map(|node| node.shape == crate::layout_graph::Shape::Square)
            .collect();
        let all_rectangular = rectangular.iter().all(|&is_rect| is_rect);
        let refine_pair = all_rectangular
            && can_refine_labeled_lanes(
                &self.nodes,
                &connectors,
                &baseline,
                &self.node_text,
                &authored,
            );
        let mut paths = baseline.clone();
        if all_rectangular {
            let mut work = MAX_ROUTE_STAGE_WORK;
            refine_ordinary_label_routes(
                &self.nodes,
                &connectors,
                &mut paths,
                &self.node_text,
                &authored,
                |edge, path, _| Ok(self.route_text(edge, path, true)),
                &mut work,
            )?;
        }
        let labels = authored.iter().map(|label| label.main).collect::<Vec<_>>();
        let mut painted_obstacles = self
            .node_text
            .iter()
            .flatten()
            .map(|text| text.area)
            .collect::<Vec<_>>();
        painted_obstacles.extend(
            paths
                .iter()
                .enumerate()
                .filter_map(|(edge, path)| self.route_text(edge, path, true).main),
        );
        let mut work = MAX_ROUTE_STAGE_WORK;
        let detour_nodes: Vec<_> = rectangular
            .iter()
            .map(|&rectangular| DetourNode {
                parent: None,
                container: false,
                rectangular,
                visible: true,
                ranked: false,
            })
            .collect();
        let fixed_edges = vec![false; paths.len()];
        refine_ordinary_detours_with_policy(
            &self.nodes,
            &connectors,
            &mut paths,
            &labels,
            &painted_obstacles,
            DetourPolicy {
                nodes: &detour_nodes,
                fixed_edges: &fixed_edges,
            },
            &mut work,
        )?;

        let mut work = MAX_ROUTE_STAGE_WORK;
        let selected: Vec<_> = connectors
            .iter()
            .enumerate()
            .filter_map(|(index, edge)| {
                edge.owners
                    .iter()
                    .all(|&owner| rectangular[owner])
                    .then_some(index)
            })
            .collect();
        refine_ordinary_fan_lanes(
            &self.nodes,
            &connectors,
            &mut paths,
            &labels,
            &painted_obstacles,
            &selected,
            &mut work,
        )?;

        if refine_pair {
            let mut work = MAX_ROUTE_STAGE_WORK;
            refine_labeled_lanes(
                &self.nodes,
                &connectors,
                &mut paths,
                &self.node_text,
                &authored,
                |edge, path, _| Ok(self.route_text(edge, path, true)),
                &mut work,
            )?;
        }

        let mut work = MAX_ROUTE_STAGE_WORK;
        let safe = selected_routes_are_safe_with_bodies(
            &self.nodes,
            &connectors,
            &baseline,
            &paths,
            (&self.node_text, |node| rectangular[node]),
            |edge, path, _| Ok(self.route_text(edge, path, false)),
            &mut work,
        )?;
        Ok(safe.then_some(paths))
    }

    fn route_text(&self, index: usize, points: &[Point], paint: bool) -> SelectedRouteText {
        SelectedRouteText {
            main: self.edges[index].label.and_then(|label| {
                let top_left = label.top_left(points, LAYOUT_STROKE_WIDTH)?;
                let mask = if paint { 2.0 } else { 0.0 };
                Some(Rectangle {
                    x: top_left.x - mask,
                    y: top_left.y,
                    width: label.width + 2.0 * mask,
                    height: label.height,
                })
            }),
            endpoints: [None; 2],
        }
    }
}

fn caption_rectangle(area: Box) -> Rectangle {
    Rectangle {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height,
    }
}

pub(crate) fn ordinary_edge(owners: [usize; 2], arrows: [bool; 2]) -> OrdinaryEdge {
    OrdinaryEdge {
        owners,
        arrowheads: arrows.map(|present| if present { "triangle" } else { "none" }.into()),
        appearance: Appearance::default(),
        invisible: false,
    }
}

pub(crate) fn finish_positioned_routes(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    curved: &[bool],
    node_labels: &[Option<Box>],
    edge_labels: &[Option<RoutedLabel>],
) -> Result<(), Error> {
    let positioned_nodes: Vec<_> = node_labels
        .iter()
        .enumerate()
        .filter_map(|(index, label)| {
            label.map(|area| PositionedText {
                owner: TextOwner::Node(index),
                area: Rectangle {
                    x: area.x,
                    y: area.y,
                    width: area.width,
                    height: area.height,
                },
            })
        })
        .collect();
    let positioned_text = |candidate: &[Vec<Point>]| {
        positioned_nodes
            .iter()
            .copied()
            .chain(edge_labels.iter().zip(candidate).enumerate().filter_map(
                |(index, (label, path))| {
                    let label = (*label)?;
                    let position = label.top_left(path, LAYOUT_STROKE_WIDTH)?;
                    Some(PositionedText {
                        owner: TextOwner::Edge(index),
                        area: Rectangle {
                            x: position.x,
                            y: position.y,
                            width: label.width,
                            height: label.height,
                        },
                    })
                },
            ))
            .collect::<Vec<_>>()
    };
    let inventory = ShortcutInventory {
        curved_edges: curved,
        ..ShortcutInventory::default()
    };
    let mut nudge_work = MAX_ROUTE_STAGE_WORK;
    nudge_edge_channels_with_obstacles(
        obstacles,
        paths,
        inventory,
        &mut nudge_work,
        |proposed, work| {
            obstacles.count_text_occlusions(proposed, &positioned_text(proposed), work)
        },
    )?;
    let texts = positioned_text(paths);
    let mut shortcut_work = MAX_ROUTE_STAGE_WORK;
    shortcut_edge_routes_with_obstacles(
        obstacles,
        paths,
        labeled,
        &texts,
        inventory,
        &mut shortcut_work,
    )
}

pub(crate) fn body_box(body: &NodeGeometry) -> Box {
    Box {
        x: body.x,
        y: body.y,
        width: body.width,
        height: body.height,
    }
}

fn route_positioned(
    component: &MeasuredComponent,
    mut nodes: Vec<NodeGeometry>,
    separate_loop_corners: bool,
    route: impl Fn(&[NodeGeometry], Option<&[Vec<Point>]>) -> Result<Vec<Vec<Point>>, Error>,
) -> Result<Layout, Error> {
    let edges: Vec<_> = component
        .graph
        .edges
        .iter()
        .zip(&component.edge_owners)
        .map(|(edge, &owners)| ordinary_edge(owners, [edge.source_arrow, edge.target_arrow]))
        .collect();
    let mut paths = route(&nodes, None)?;
    if dejitter_with_topology(
        &component.graph,
        &component.edge_owners,
        &component.obstacle_order,
        &mut nodes,
        &mut paths,
        DejitterTopology {
            separate_loop_corners,
            ..DejitterTopology::default()
        },
    )? {
        paths = route(&nodes, Some(&paths))?;
    }
    let mut layout = Layout {
        nodes,
        edges: component
            .graph
            .edges
            .iter()
            .zip(paths)
            .map(|(edge, points)| EdgeGeometry {
                id: edge.id.clone(),
                points,
                label: None,
            })
            .collect(),
    };
    crate::simplify::simplify_routes(&component.graph, &mut layout)?;
    let mut paths: Vec<_> = layout
        .edges
        .iter_mut()
        .map(|edge| std::mem::take(&mut edge.points))
        .collect();

    let mut work = MAX_ROUTE_WORK;
    let parents = vec![None; layout.nodes.len()];
    swap_ports(&layout.nodes, &parents, &edges, &mut paths, &mut work)?;
    let visibility = linked_visibility_with_port_shapes_and_ids(
        &layout.nodes,
        &component.edge_owners,
        0,
        &component.port_shapes,
        Some(&component.node_ids),
    )?;
    let weights = Weights::from_graph(&layout.nodes, &component.edge_owners)?;
    let labels = vec![None; layout.nodes.len()];
    let search = FlatSearch::new_with_port_shapes(
        &visibility,
        &layout.nodes,
        0,
        &labels,
        weights,
        &component.port_shapes,
    )?;
    search.straight_edges_fallback(&edges, &mut paths, &mut work)?;
    for (edge, path) in layout.edges.iter_mut().zip(paths) {
        edge.points = path;
    }
    if component
        .port_shapes
        .iter()
        .all(|&shape| shape == PortShape::Square)
    {
        crate::balance::balance_routes(&component.graph, &mut layout)?;
    } else {
        balance_shaped_routes(component, &edges, &mut layout)?;
    }
    Ok(layout)
}

fn balance_shaped_routes(
    component: &MeasuredComponent,
    edges: &[OrdinaryEdge],
    layout: &mut Layout,
) -> Result<(), Error> {
    let texts: Vec<_> = initialized_node_labels(component, &layout.nodes)
        .into_iter()
        .enumerate()
        .filter_map(|(index, area)| {
            area.map(|area| PositionedText {
                owner: TextOwner::Node(index),
                area,
            })
        })
        .collect();
    balance_shape_ports(
        RouteObstacles {
            nodes: &layout.nodes,
            edges,
            shapes: Some(&component.port_shapes),
            parents: &[],
        },
        &mut layout.edges,
        &texts,
        (&[], &[]),
    )?;

    let mut paths: Vec<_> = layout
        .edges
        .iter_mut()
        .map(|edge| std::mem::take(&mut edge.points))
        .collect();
    trace_shape_ports(
        &layout.nodes,
        &component.port_shapes,
        &component.edge_owners,
        &mut paths,
    )?;
    for (edge, points) in layout.edges.iter_mut().zip(paths) {
        edge.points = points;
    }
    Ok(())
}

pub(crate) fn balance_shape_ports(
    obstacles: RouteObstacles<'_>,
    edges: &mut [EdgeGeometry],
    texts: &[PositionedText],
    clusters: (
        &[Option<usize>],
        &[Option<crate::layout_graph::leaf_clusters::Arrangement>],
    ),
) -> Result<(), Error> {
    let mut containers = vec![false; obstacles.nodes.len()];
    for &parent in obstacles.parents.iter().flatten() {
        *containers.get_mut(parent).ok_or(Error::InvalidGraph)? = true;
    }
    let node_policy: Vec<_> = containers
        .into_iter()
        .enumerate()
        .map(|(index, container)| PositionedBalanceNode {
            parent: obstacles.parents.get(index).copied().flatten(),
            container,
            rectangular: obstacles.port_shape(index) == PortShape::Square,
            visible: true,
        })
        .collect();
    let edge_policy: Vec<_> = obstacles
        .edges
        .iter()
        .map(|edge| PositionedBalanceEdge {
            owners: edge.owners,
            fixed_port: edge
                .owners
                .iter()
                .any(|&owner| obstacles.port_shape(owner) == PortShape::Diamond),
            tree: false,
            curve: false,
            visible: true,
        })
        .collect();
    let mut work = MAX_ROUTE_STAGE_WORK;
    balance_positioned_routes_with_clusters(
        obstacles.nodes,
        edges,
        &node_policy,
        &edge_policy,
        clusters,
        &mut work,
        |candidate, work| {
            let paths: Vec<_> = candidate.iter().map(|edge| edge.points.clone()).collect();
            obstacles.count_text_occlusions(&paths, texts, work)
        },
    )
}

pub(crate) fn trace_shape_ports(
    nodes: &[NodeGeometry],
    shapes: &[PortShape],
    owners: &[[usize; 2]],
    paths: &mut [Vec<Point>],
) -> Result<(), Error> {
    let outlines: Vec<_> = nodes
        .iter()
        .zip(shapes)
        .map(|(body, &shape)| PositionedOutline {
            area: Rectangle::from(body),
            shape: shape.into(),
        })
        .collect();
    let mut work = MAX_ROUTE_STAGE_WORK;
    trace_shape_borders(&outlines, owners, paths, &mut work)
}

fn reorder_measured_duplicate_routes(
    component: &MeasuredComponent,
    layout: &mut Layout,
) -> Result<(), Error> {
    let mut paths: Vec<_> = layout
        .edges
        .iter_mut()
        .map(|edge| std::mem::take(&mut edge.points))
        .collect();
    let edges: Vec<_> = component
        .graph
        .edges
        .iter()
        .zip(&component.edge_owners)
        .map(|(edge, &owners)| ordinary_edge(owners, [edge.source_arrow, edge.target_arrow]))
        .collect();
    let labeled: Vec<_> = component
        .graph
        .edges
        .iter()
        .map(|edge| !edge.label.is_empty())
        .collect();
    let mut work = MAX_ROUTE_STAGE_WORK;
    reorder_duplicate_routes(&edges, &mut paths, &labeled, &mut work)?;
    for (edge, points) in layout.edges.iter_mut().zip(paths) {
        edge.points = points;
    }
    Ok(())
}

fn route_split(
    placement: &MeasuredSplit,
    nodes: &[NodeGeometry],
    previous: Option<&[Vec<Point>]>,
) -> Result<Vec<Vec<Point>>, Error> {
    let node_by_id: HashMap<_, _> = nodes.iter().map(|body| (body.id.as_str(), body)).collect();
    let edge_slots: HashMap<_, _> = placement
        .master
        .graph
        .edges
        .iter()
        .enumerate()
        .map(|(index, edge)| (edge.id.as_str(), index))
        .collect();
    let mut paths = vec![Vec::new(); edge_slots.len()];
    for (index, component) in placement.components.iter().enumerate() {
        if component.graph.edges.is_empty() {
            continue;
        }
        let active: Vec<_> = component
            .graph
            .nodes
            .iter()
            .map(|node| node_by_id[node.id.as_str()].clone())
            .collect();
        let mut bounds = component_bounds(&active);
        if let Some(previous) = previous {
            for edge in &component.graph.edges {
                let path = &previous[edge_slots[edge.id.as_str()]];
                for &point in path {
                    extend_bounds(&mut bounds, point);
                }
                if edge.source == edge.target
                    && let Some(label) = crate::routing::rectangle_loop_label(edge)
                    && let Some(position) = label.top_left(path, LAYOUT_STROKE_WIDTH)
                {
                    extend_bounds(&mut bounds, position);
                    extend_bounds(
                        &mut bounds,
                        Point {
                            x: position.x + label.width,
                            y: position.y + label.height,
                        },
                    );
                }
            }
        }
        let nearby = placement
            .components
            .iter()
            .enumerate()
            .filter(|(other, _)| index != *other)
            .flat_map(|(_, other)| other.graph.nodes.iter().zip(&other.port_shapes))
            .map(|(node, &shape)| (node_by_id[node.id.as_str()], shape))
            .filter(|(body, _)| nearby_obstacle(bounds.map(f64::round), &active, body))
            .map(|(body, shape)| (body.clone(), shape))
            .collect::<Vec<_>>();
        for (edge, path) in component
            .graph
            .edges
            .iter()
            .zip(route_initial(component, &active, &nearby, false)?)
        {
            paths[edge_slots[edge.id.as_str()]] = path;
        }
    }
    Ok(paths)
}

pub(crate) fn component_bounds(active: &[NodeGeometry]) -> [f64; 4] {
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for body in active {
        extend_bounds(
            &mut bounds,
            Point {
                x: body.x,
                y: body.y,
            },
        );
        extend_bounds(
            &mut bounds,
            Point {
                x: body.x + body.width,
                y: body.y + body.height,
            },
        );
    }
    bounds
}

fn extend_bounds([left, top, right, bottom]: &mut [f64; 4], point: Point) {
    *left = left.min(point.x);
    *top = top.min(point.y);
    *right = right.max(point.x);
    *bottom = bottom.max(point.y);
}

pub(crate) fn nearby_obstacle(
    bounds: [f64; 4],
    active: &[NodeGeometry],
    other: &NodeGeometry,
) -> bool {
    let [left, top, right, bottom] = bounds;
    const OVERSHOOT: f64 = 100.0;
    other.x <= right + OVERSHOOT
        && other.y <= bottom + OVERSHOOT
        && other.x + other.width >= left - OVERSHOOT
        && other.y + other.height >= top - OVERSHOOT
        && active.iter().all(|body| !overlapping_bodies(body, other))
}

fn overlapping_bodies(first: &NodeGeometry, second: &NodeGeometry) -> bool {
    first.x < second.x + second.width
        && second.x < first.x + first.width
        && first.y < second.y + second.height
        && second.y < first.y + first.height
}

fn initialized_node_labels(
    component: &MeasuredComponent,
    active: &[NodeGeometry],
) -> Vec<Option<Rectangle>> {
    component
        .node_labels
        .iter()
        .zip(&component.port_shapes)
        .zip(active)
        .map(|((label, &shape), node)| {
            label.as_ref().map(|label| {
                caption_rectangle(crate::labeling::initialized_caption(
                    body_box(node),
                    shape,
                    label,
                    false,
                ))
            })
        })
        .collect()
}

fn route_initial(
    component: &MeasuredComponent,
    active: &[NodeGeometry],
    nearby: &[(NodeGeometry, PortShape)],
    separate_loop_corners: bool,
) -> Result<Vec<Vec<Point>>, Error> {
    let offset = nearby.len();
    let inventory: Vec<_> = nearby
        .iter()
        .map(|(body, _)| body)
        .chain(active)
        .cloned()
        .collect();
    let weights = Weights::from_graph(active, &component.edge_owners)?;
    let pairs: Vec<_> = component
        .edge_owners
        .iter()
        .map(|pair| pair.map(|owner| owner + offset))
        .collect();
    let mut shapes: Vec<_> = nearby.iter().map(|&(_, shape)| shape).collect();
    shapes.extend_from_slice(&component.port_shapes);
    let mut node_ids = vec![0; offset];
    node_ids.extend_from_slice(&component.node_ids);
    let visibility = linked_visibility_with_port_shapes_and_ids(
        &inventory,
        &pairs,
        offset,
        &shapes,
        Some(&node_ids),
    )?;
    let mut labels = vec![None; offset];
    if component
        .port_shapes
        .iter()
        .all(|&shape| shape == PortShape::Square)
    {
        labels.resize(inventory.len(), None);
    } else {
        labels.extend(initialized_node_labels(component, active));
    }

    let search = FlatSearch::new_with_port_shapes(
        &visibility,
        &inventory,
        offset,
        &labels,
        weights,
        &shapes,
    )?;
    let edges: Vec<_> = component
        .graph
        .edges
        .iter()
        .zip(pairs)
        .map(|(edge, owners)| ordinary_edge(owners, [edge.source_arrow, edge.target_arrow]))
        .collect();
    let groups = loops_by_host(&component.graph);
    // The engine seeds fixed loops in positioned host order and then loop routing order.
    let fixed_paths: Vec<_> = active
        .iter()
        .filter_map(|body| groups.get(body.id.as_str()).map(|group| (body, group)))
        .flat_map(|(body, group)| group.routes(body, separate_loop_corners))
        .collect();
    let fixed: Vec<_> = fixed_paths
        .iter()
        .map(|(edge, points)| FixedLoop {
            edge: *edge,
            points,
        })
        .collect();
    let mut work = MAX_ROUTE_WORK;
    let selection = search
        .select_flavor_with_fixed_loops(&node_ids, &edges, &fixed, &mut work)?
        .ok_or(Error::UnsupportedGraph)?;
    let mut paths = vec![Vec::new(); edges.len()];
    for route in search.materialize_selected_routes(&selection, &edges, &mut work)? {
        paths[route.edge] = route.points;
    }
    Ok(paths)
}

#[cfg(test)]
#[path = "flat/shaped_tests.rs"]
mod shaped_tests;

#[cfg(test)]
mod orientation_tests {
    use super::*;
    use crate::placement_axes::cases::fixtures;

    #[test]
    fn optional_distinct_directions_apply_to_the_flat_seed_winner() {
        for fixture in fixtures()
            .into_iter()
            .filter(|fixture| !fixture.is_compound())
        {
            let graph = fixture.graph();
            let workspace = FlatWorkspace::new(&graph).unwrap();
            let ordinary = workspace.candidate(fixture.seed).unwrap();
            assert!(ordinary.direction_eligible, "{}", fixture.name);
            let ordinary = ordinary.finish(&workspace.translated).unwrap();
            let selected = default_layout(&graph).unwrap();
            assert_eq!(selected.seed, fixture.seed, "{}", fixture.name);
            assert_eq!(
                selected.layout == ordinary.layout,
                fixture.outcome != "accepted",
                "{}",
                fixture.name
            );
            assert_eq!(
                selected.layout,
                crate::layout(&graph).unwrap(),
                "{}",
                fixture.name
            );
        }
    }
}
