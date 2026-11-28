// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/engine/pipeline.go and internal/routing/graph_stage.go.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::flat::{
    balance_shape_ports, body_box, component_bounds, finish_positioned_routes, nearby_obstacle,
    ordinary_edge, trace_shape_ports,
};
use crate::labeling::{
    OrdinaryLabels, place_compound, place_compound_with_tree_hints, place_new_edges,
};
use crate::layout_graph::{
    Component, CompoundRoutingOrder, LayoutGraph, OrientationTrial, Shape,
    compound_routing_bodies_for_trial, grouped_compound_routing_geometry,
    tree_preprocess::TreePreprocess,
};
use crate::limits::Cancellation;
use crate::ovg_seed::flat_search::{
    BranchTopology, DetourNode, DetourPolicy, FixedPath, FlatSearch, Flavor, HierarchyRouteNode,
    HierarchyRoutes, OrdinaryEdge, PositionedText, Rectangle, RouteObstacles, RoutingCluster,
    ShortcutInventory, TextOwner, Weights, fix_cluster_edge_branching,
    refine_fan_lanes_with_obstacles, refine_hierarchy_corridors, refine_hierarchy_fan_ports,
    refine_ordinary_detours_with_policy, reorder_duplicate_routes_with_cancellation, swap_ports,
};
use crate::ovg_seed::{
    CompoundOvg, PortShape, RankedVisibility, compound_linked_visibility,
    compound_linked_visibility_with_clusters, compound_linked_visibility_with_trees,
    rectangular_ranked_clustered_linked_visibility, tree_routes,
};
use crate::quality::{
    Box, Evaluation, EvaluationError, PositionedEdge, PositionedGraph, PositionedNode,
    inspection::inspect_rectangular,
};
use crate::route_output::{Anchor, LAYOUT_STROKE_WIDTH, RoutedEdge, RoutedLabel};
use crate::seed_selection::refinement::{TrialFailure, refine_validated_candidate};
use crate::seed_selection::{LayoutRun, Scored};
use crate::{EdgeGeometry, Error, Graph, Layout, NodeGeometry, Point};

mod crosshatch;
mod rigid;
pub use rigid::{RigidCapture, RigidRank, rigid_compound_checkpoint};

const MAX_ROUTE_WORK: usize = 3 * 120_000_000;
const MAX_SELECTED_ROUTE_WORK: usize = 50_000_000;

#[derive(Serialize)]
pub struct PositionedCompound {
    pub layout: Layout,
    pub evaluation: Evaluation,
}

/// A complete seed generated through native compound placement and routing.
#[derive(Serialize)]
pub struct CompoundSeed {
    pub seed: i64,
    pub layout: Layout,
    pub evaluation: Evaluation,
}

/// Runs one ordinary rectangular compound seed from measured input.
///
/// # Errors
/// Rejects invalid input, currently unsupported preparation or route modes,
/// and excessive work in the native pipeline.
pub fn layout_for_seed(graph: &Graph, seed: i64) -> Result<CompoundSeed, Error> {
    Ok(
        CompoundWorkspace::new(graph, LayoutGraph::translate(graph)?)?
            .seed(seed, OrientationTrial::default())?
            .candidate
            .output,
    )
}

/// Runs one configured seed and applies the same winning-layout refinements as default selection.
///
/// # Errors
/// Returns an error if input preparation or the seed fails.
pub fn selected_layout_for_seed(graph: &Graph, seed: i64) -> Result<CompoundSeed, Error> {
    let workspace = CompoundWorkspace::new(graph, LayoutGraph::translate(graph)?)?;
    let candidate = workspace.seed(seed, OrientationTrial::default())?;
    Ok(workspace.refine_selected(candidate))
}

/// Picks the winning seed using the default ordered D2 TALA seed list.
///
/// # Errors
/// Returns an error if input preparation or every seed fails.
pub fn default_layout(graph: &Graph) -> Result<CompoundSeed, Error> {
    CompoundWorkspace::new(graph, LayoutGraph::translate(graph)?)?
        .select(&LayoutRun::with_defaults())
}

pub(crate) fn production_layout(
    graph: &Graph,
    translated: LayoutGraph,
    run: &LayoutRun<'_>,
) -> Result<Layout, Error> {
    Ok(CompoundWorkspace::new(graph, translated)?
        .select(run)?
        .layout)
}

/// Routes prepared compound bodies with any restored leaf clusters.
/// Cluster member slots use the depth-first authored layout graph order.
/// # Errors
/// Rejects missing or duplicate bodies, incompatible topology, and exhausted routing work.
pub fn route_positioned(
    graph: &Graph,
    nodes: Vec<NodeGeometry>,
    clusters: &[RoutingCluster],
) -> Result<Vec<EdgeGeometry>, Error> {
    route_positioned_with_seed(graph, nodes, clusters, None)
}

/// Routes captured bodies using the actual restored topology for the given seed.
///
/// # Errors
/// Rejects missing bodies, unsupported topology and exhausted routing work.
#[doc(hidden)]
pub fn route_positioned_with_seed(
    graph: &Graph,
    nodes: Vec<NodeGeometry>,
    clusters: &[RoutingCluster],
    seed: Option<i64>,
) -> Result<Vec<EdgeGeometry>, Error> {
    let workspace = CompoundWorkspace::new(graph, LayoutGraph::translate(graph)?)?;
    if nodes.len() != graph.nodes.len() {
        return Err(Error::InvalidGraph);
    }
    let mut bodies: std::collections::HashMap<_, _> = nodes
        .into_iter()
        .map(|body| (body.id.clone(), body))
        .collect();
    let nodes = workspace
        .translated
        .nodes
        .iter()
        .map(|node| {
            bodies
                .remove(&graph.nodes[node.input_index].id)
                .ok_or(Error::InvalidGraph)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut work = MAX_ROUTE_WORK;
    let grouped;
    let (order, trees) = match (&workspace.shared_routing, seed) {
        (Some(routing), _) => (&routing.order, &[][..]),
        (None, Some(seed)) => {
            grouped = grouped_compound_routing_geometry(
                graph,
                &workspace.translated,
                seed,
                &mut OrientationTrial::default(),
            )?;
            (&grouped.order, grouped.trees.as_slice())
        }
        (None, None) => (&CompoundRoutingOrder::new(&workspace.translated)?, &[][..]),
    };
    let paths = workspace.route(
        order,
        &nodes,
        RouteSubjects {
            clusters,
            trees,
            ..RouteSubjects::default()
        },
        &mut work,
    )?;
    Ok(materialized_edges(graph, paths))
}

/// Routes the actual native seed through the grouped tree visibility search.
///
/// # Errors
/// Rejects inputs without a grouped tree and exhausted or invalid routing.
#[doc(hidden)]
pub fn grouped_compound_tree_routes_checkpoint(
    graph: &Graph,
    seed: i64,
) -> Result<Vec<EdgeGeometry>, Error> {
    let workspace = CompoundWorkspace::new(graph, LayoutGraph::translate(graph)?)?;
    let placed = grouped_compound_routing_geometry(
        graph,
        &workspace.translated,
        seed,
        &mut OrientationTrial::default(),
    )?;
    if placed.trees.is_empty() {
        return Err(Error::UnsupportedGraph);
    }
    let mut work = MAX_ROUTE_WORK;
    let paths = workspace.route(
        &placed.order,
        &placed.nodes,
        RouteSubjects {
            clusters: &placed.clusters,
            trees: &placed.trees,
            ..RouteSubjects::default()
        },
        &mut work,
    )?;
    Ok(materialized_edges(graph, paths))
}

fn materialized_edges(graph: &Graph, paths: Vec<Vec<Point>>) -> Vec<EdgeGeometry> {
    graph
        .edges
        .iter()
        .zip(paths)
        .map(|(edge, points)| EdgeGeometry {
            id: edge.id.clone(),
            points,
            label: None,
        })
        .collect()
}

/// Straightens eligible shared cluster-port routes before the Dejitter pass.
/// Nodes and cluster members use the depth-first authored graph order.
/// # Errors
/// Rejects invalid positioned geometry or a routing work limit violation.
pub fn crosshatch_positioned(
    input: &Graph,
    nodes: &[NodeGeometry],
    paths: &mut [Vec<Point>],
    clusters: &[RoutingCluster],
) -> Result<(), Error> {
    let graph = LayoutGraph::translate(input)?;
    if graph.nodes.len() != nodes.len()
        || graph
            .nodes
            .iter()
            .zip(nodes)
            .any(|(node, body)| input.nodes[node.input_index].id != body.id)
    {
        return Err(Error::InvalidGraph);
    }
    crosshatch::apply(&graph, nodes, paths, clusters)
}

struct FinishedSeed {
    output: CompoundSeed,
    positioned: PositionedGraph,
    orientation: OrientationTrial,
    ranks: Option<Vec<Option<usize>>>,
    clusters: Vec<RoutingCluster>,
    routing: Arc<RoutingInventory>,
}

struct RoutingInventory {
    order: CompoundRoutingOrder,
    global: LayoutGraph,
    trees: RouteTrees,
}

#[derive(Default)]
struct RouteTrees {
    connectors: Vec<tree_routes::Connector>,
    /// Canonical graph node slots for route construction and Dejitter.
    members: Vec<bool>,
    solver_members: Vec<bool>,
    /// Solver edge slots once routing has finished.
    locked: Vec<bool>,
    fixed: Vec<bool>,
    hints: Vec<Option<EdgeCaptionLocation>>,
}

impl RoutingInventory {
    fn new(graph: &LayoutGraph, order: CompoundRoutingOrder, grouped: bool) -> Result<Self, Error> {
        let global = if grouped {
            restored_graph(graph, &order, &order.nodes, &order.edges)?
        } else {
            graph.reordered(&order.nodes, &order.edges)?
        };
        Ok(Self {
            order,
            global,
            trees: RouteTrees::default(),
        })
    }

    fn install_trees(
        &mut self,
        connectors: Vec<tree_routes::Connector>,
        labels: &[(usize, Anchor, f64)],
    ) -> Result<(), Error> {
        if connectors.is_empty() {
            return Ok(());
        }
        let edges = indexed_slots(self.global.edges.len(), &self.order.edges);
        let mut members = vec![false; self.global.nodes.len()];
        let mut locked = vec![false; self.global.edges.len()];
        let mut fixed = locked.clone();
        let mut hints = vec![None; self.global.edges.len()];
        for tree in &connectors {
            let slot = edges[tree.edge].ok_or(Error::InvalidGraph)?;
            members[tree.child] = true;
            locked[slot] = true;
            fixed[slot] = tree.fixed;
        }
        for &(edge, hint, percentage) in labels {
            hints[edges[edge].ok_or(Error::InvalidGraph)?] = Some(EdgeCaptionLocation {
                anchor: hint,
                percentage,
                fixed: false,
            });
        }
        let solver_members = self.order.nodes.iter().map(|&node| members[node]).collect();
        self.trees = RouteTrees {
            connectors,
            members,
            solver_members,
            locked,
            fixed,
            hints,
        };
        Ok(())
    }

    fn solver_clusters(&self, clusters: &[RoutingCluster]) -> Result<Vec<RoutingCluster>, Error> {
        if clusters.is_empty() {
            return Ok(Vec::new());
        }
        remap_clusters(
            clusters,
            &indexed_slots(self.global.nodes.len(), &self.order.nodes),
        )
    }
}

struct CompoundWorkspace<'a> {
    input: &'a Graph,
    translated: LayoutGraph,
    shared_routing: Option<Arc<RoutingInventory>>,
}

#[derive(Clone, Copy, Default)]
struct RouteSubjects<'a> {
    ranks: Option<&'a [Option<usize>]>,
    clusters: &'a [RoutingCluster],
    trees: &'a [tree_routes::Connector],
}

impl<'a> CompoundWorkspace<'a> {
    fn new(input: &'a Graph, mut translated: LayoutGraph) -> Result<Self, Error> {
        if translated.edges.is_empty()
            || translated.nodes.iter().all(|node| node.children.is_empty())
        {
            return Err(Error::UnsupportedGraph);
        }
        translated.prescale();
        let topology = translated.tree_preprocess()?;
        let grouped = !translated
            .leaf_clusters(&topology, &[])?
            .clusters
            .is_empty();
        let shared_routing = if grouped || topology.nodes.len() != translated.nodes.len() {
            None
        } else {
            let order = CompoundRoutingOrder::new(&translated)?;
            Some(Arc::new(RoutingInventory::new(&translated, order, false)?))
        };
        Ok(Self {
            input,
            translated,
            shared_routing,
        })
    }

    fn select(&self, run: &LayoutRun<'_>) -> Result<CompoundSeed, Error> {
        let selected = run.coordinate(|seed| {
            let candidate = self.seed(seed, OrientationTrial::default())?;
            Ok(Scored {
                score: candidate.score,
                candidate,
            })
        })?;
        Ok(self.refine_selected(selected))
    }

    fn refine_selected(&self, selected: Scored<FinishedSeed>) -> CompoundSeed {
        let orientation = &selected.candidate.orientation;
        let selected = if orientation.source_eligible || orientation.direction_eligible {
            let trial = OrientationTrial {
                turn_horizontal_sources: orientation.source_eligible,
                distinct_directions: !orientation.source_eligible && orientation.direction_eligible,
                ..OrientationTrial::default()
            };
            refine_validated_candidate(
                selected,
                || None,
                |before| self.consider_orientation(before, trial),
            )
            .selected
        } else {
            selected
        };
        let selected =
            refine_validated_candidate(selected, || None, |before| self.consider_rigid(before));
        self.finish_selected(selected.selected.candidate)
    }

    fn finish_selected(&self, mut candidate: FinishedSeed) -> CompoundSeed {
        if let Ok(replacements) = self.refine_selected_routes(&mut candidate) {
            for (slot, geometry) in replacements {
                candidate.output.layout.edges[slot] = geometry;
            }
        }
        candidate.output
    }

    fn refine_selected_routes(
        &self,
        candidate: &mut FinishedSeed,
    ) -> Result<Vec<(usize, EdgeGeometry)>, Error> {
        let routing = &candidate.routing;
        let nodes: Vec<_> = routing
            .global
            .nodes
            .iter()
            .map(|node| candidate.output.layout.nodes[node.input_index].clone())
            .collect();
        let trees = self.translated.tree_preprocess()?;
        let detour_nodes: Vec<_> = routing
            .global
            .nodes
            .iter()
            .zip(&routing.order.nodes)
            .map(|(node, authored)| DetourNode {
                parent: node.parent,
                container: !node.children.is_empty(),
                rectangular: node.shape == Shape::Square,
                visible: true,
                ranked: !trees.nodes.contains(authored),
            })
            .collect();
        let labeled: Vec<_> = routing
            .global
            .edges
            .iter()
            .map(|edge| edge.label.is_some())
            .collect();
        let geometry = &mut candidate.positioned;
        let labels: Vec<_> = geometry
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                node.label.map(|label| PositionedText {
                    owner: TextOwner::Node(index),
                    area: painted_label(label, 0.0),
                })
            })
            .chain(
                geometry
                    .edges
                    .iter()
                    .enumerate()
                    .filter_map(|(index, edge)| {
                        edge.label.map(|label| PositionedText {
                            owner: TextOwner::Edge(index),
                            area: painted_label(label, 2.0),
                        })
                    }),
            )
            .collect();
        let mut paths: Vec<_> = geometry
            .edges
            .iter()
            .map(|edge| edge.points.clone())
            .collect();
        let mut work = MAX_SELECTED_ROUTE_WORK;
        let edges = ordinary_edges(&routing.global);
        let label_boxes: Vec<_> = labels.iter().map(|text| text.area).collect();
        if let Some(ranks) = &candidate.ranks {
            let topology = PositionedTopology::new(&routing.global);
            let ranked_nodes: Vec<_> = ranks
                .iter()
                .zip(&detour_nodes)
                .map(|(rank, node)| HierarchyRouteNode {
                    group: rank.map(|_| 0),
                    tree: node.ranked,
                    automatic_port: rank.is_some()
                        && !node.container
                        && node.rectangular
                        && node.visible,
                })
                .collect();
            let input = HierarchyRoutes {
                obstacles: topology.obstacles(&nodes, &edges),
                labeled_edges: &labeled,
                nodes: &ranked_nodes,
                incident: &topology.incident,
            };
            refine_hierarchy_corridors(input, &mut paths, &labels, &mut work)?;
            let mut fan_work = MAX_SELECTED_ROUTE_WORK;
            refine_hierarchy_fan_ports(input, &mut paths, &label_boxes, &mut fan_work)?;
        } else {
            let unlocked;
            let fixed_edges = if routing.trees.locked.is_empty() {
                unlocked = vec![false; edges.len()];
                &unlocked
            } else {
                &routing.trees.locked
            };
            refine_ordinary_detours_with_policy(
                &nodes,
                &edges,
                &mut paths,
                &labeled,
                &label_boxes,
                DetourPolicy {
                    nodes: &detour_nodes,
                    fixed_edges,
                },
                &mut work,
            )?;
            let topology = PositionedTopology::new(&routing.global);
            let selected = (0..edges.len()).collect::<Vec<_>>();
            let mut fan_work = MAX_SELECTED_ROUTE_WORK;
            refine_fan_lanes_with_obstacles(
                topology.obstacles(&nodes, &edges),
                &mut paths,
                &labeled,
                &label_boxes,
                &selected,
                &mut fan_work,
            )?;
        }
        let changed = geometry
            .edges
            .iter()
            .zip(&paths)
            .enumerate()
            .filter(|(_, (prior, path))| prior.points != **path)
            .map(|(slot, (_, path))| {
                let authored = routing.order.edges[slot];
                let route = RoutedEdge {
                    id: self.input.edges[authored].id.clone(),
                    points: path.clone(),
                    label: None,
                    reversed_for_layout: routing.global.edges[slot].reversed_for_layout,
                };
                route.into_geometry().map(|edge| (authored, edge))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if changed.is_empty() {
            return Ok(changed);
        }
        let before = inspect_rectangular(geometry).map_err(evaluation_error)?;
        for (edge, points) in geometry.edges.iter_mut().zip(paths) {
            edge.points = points;
        }
        let after = inspect_rectangular(geometry).map_err(evaluation_error)?;
        if after.preserves(&before) {
            Ok(changed)
        } else {
            Ok(Vec::new())
        }
    }

    fn consider_orientation(
        &self,
        before: &Scored<FinishedSeed>,
        trial: OrientationTrial,
    ) -> Result<Scored<FinishedSeed>, TrialFailure> {
        let turn_sources = trial.turn_horizontal_sources;
        let distinct_directions = trial.distinct_directions;
        let candidate = self
            .seed(before.candidate.output.seed, trial)
            .map_err(|_| TrialFailure::Rejected)?;
        if candidate.score.area > before.score.area
            || turn_sources && !candidate.candidate.orientation.source_eligible
        {
            return Err(TrialFailure::Rejected);
        }
        crate::placement_axes::preserves_geometry(
            (
                &before.candidate.routing.global,
                &before.candidate.positioned,
            ),
            (
                &candidate.candidate.routing.global,
                &candidate.candidate.positioned,
            ),
            distinct_directions,
        )?;
        Ok(candidate)
    }

    fn consider_rigid(
        &self,
        before: &Scored<FinishedSeed>,
    ) -> Result<Scored<FinishedSeed>, TrialFailure> {
        let candidate = &before.candidate;
        let proposal = self.reroute_rigid(
            candidate.output.seed,
            &candidate.output.layout,
            &candidate.routing,
            &candidate.clusters,
        )?;
        if !proposal.score.compare(before.score).is_lt() {
            return Err(TrialFailure::Rejected);
        }
        let preserved = refine_validated_candidate(
            proposal,
            || None,
            |proposed| self.preserve_interior_routes(before, proposed),
        );
        Ok(preserved.selected)
    }

    fn reroute_rigid(
        &self,
        seed: i64,
        incumbent: &Layout,
        routing: &Arc<RoutingInventory>,
        clusters: &[RoutingCluster],
    ) -> Result<Scored<FinishedSeed>, TrialFailure> {
        let plan = rigid::proposal(self.input, &self.translated, incumbent, &routing.order)
            .map_err(|_| TrialFailure::Rejected)?
            .ok_or(TrialFailure::Rejected)?;
        let mut work = MAX_ROUTE_WORK;
        let paths = self
            .route(
                &routing.order,
                &plan.nodes,
                RouteSubjects {
                    ranks: Some(&plan.levels),
                    clusters,
                    trees: &routing.trees.connectors,
                },
                &mut work,
            )
            .map_err(|_| TrialFailure::Rejected)?;
        let position = self.positioned_layout(&routing.order, &plan.nodes, paths);
        let ranks: Vec<_> = routing
            .order
            .nodes
            .iter()
            .map(|&slot| plan.levels[slot])
            .collect();
        let remapped = routing
            .solver_clusters(clusters)
            .map_err(|_| TrialFailure::Rejected)?;
        let completion = complete(
            &routing.global,
            position,
            Some(&ranks),
            &remapped,
            &routing.trees,
        )
        .map_err(|_| TrialFailure::Rejected)?;
        Self::attempt_result(
            Arc::clone(routing),
            seed,
            completion,
            OrientationTrial::default(),
            Some(&ranks),
            clusters.to_vec(),
        )
        .map_err(|_| TrialFailure::Rejected)
    }

    fn preserve_interior_routes(
        &self,
        before: &Scored<FinishedSeed>,
        proposal: &Scored<FinishedSeed>,
    ) -> Result<Scored<FinishedSeed>, TrialFailure> {
        let incumbent = &before.candidate.positioned;
        let selected = &proposal.candidate.positioned;
        let routing = &proposal.candidate.routing;
        let mut paths = selected
            .edges
            .iter()
            .map(|edge| edge.points.clone())
            .collect::<Vec<_>>();
        rigid::copy_enclosed_routes(&routing.global, incumbent, selected, &mut paths);
        let authored = &proposal.candidate.output.layout;
        let nodes = routing
            .global
            .nodes
            .iter()
            .map(|node| authored.nodes[node.input_index].clone())
            .collect();
        let edges = routing
            .order
            .edges
            .iter()
            .map(|&slot| EdgeGeometry {
                id: self.input.edges[slot].id.clone(),
                points: Vec::new(),
                label: None,
            })
            .collect();
        let clusters = &proposal.candidate.clusters;
        let remapped = routing
            .solver_clusters(clusters)
            .map_err(|_| TrialFailure::Rejected)?;
        let complete = finish(
            &routing.global,
            Layout { nodes, edges },
            paths,
            false,
            &remapped,
            &routing.trees,
        )
        .map_err(|_| TrialFailure::Rejected)?;
        Self::attempt_result(
            Arc::clone(routing),
            proposal.candidate.output.seed,
            complete,
            OrientationTrial::default(),
            proposal.candidate.ranks.as_deref(),
            clusters.to_vec(),
        )
        .map_err(|_| TrialFailure::Rejected)
    }

    fn seed(
        &self,
        seed: i64,
        mut orientation: OrientationTrial,
    ) -> Result<Scored<FinishedSeed>, Error> {
        let (mut nodes, clusters, routing) = if let Some(shared) = &self.shared_routing {
            (
                compound_routing_bodies_for_trial(self.input, seed, &mut orientation)?,
                Vec::new(),
                Arc::clone(shared),
            )
        } else {
            let placed = grouped_compound_routing_geometry(
                self.input,
                &self.translated,
                seed,
                &mut orientation,
            )?;
            if !self.admits_tree_completion(&placed.trees, !placed.clusters.is_empty()) {
                return Err(Error::UnsupportedGraph);
            }
            let mut routing = RoutingInventory::new(&self.translated, placed.order, true)?;
            routing.install_trees(placed.trees, &placed.tree_labels)?;
            (placed.nodes, placed.clusters, Arc::new(routing))
        };
        let mut work = MAX_ROUTE_WORK;
        let subjects = RouteSubjects {
            clusters: &clusters,
            trees: &routing.trees.connectors,
            ..RouteSubjects::default()
        };
        let mut paths = self.route(&routing.order, &nodes, subjects, &mut work)?;
        crosshatch::apply(&self.translated, &nodes, &mut paths, &clusters)?;
        let cluster_nodes: Vec<_> = cluster_membership(nodes.len(), &clusters)?
            .iter()
            .map(Option::is_some)
            .collect();
        if crate::sizeless::dejitter_compound_routes_in_order(
            self.input,
            &self.translated,
            &routing.order,
            &mut nodes,
            &mut paths,
            crate::sizeless::dejitter::DejitterTopology {
                cluster_nodes: &cluster_nodes,
                tree_nodes: &routing.trees.members,
                incident_order: None,
                separate_loop_corners: false,
            },
        )? {
            paths = self.route(&routing.order, &nodes, subjects, &mut work)?;
        }
        let layout = self.positioned_layout(&routing.order, &nodes, paths);
        let remapped = routing.solver_clusters(&clusters)?;
        let completion = complete(&routing.global, layout, None, &remapped, &routing.trees)?;
        Self::attempt_result(routing, seed, completion, orientation, None, clusters)
    }

    fn admits_tree_completion(&self, trees: &[tree_routes::Connector], has_clusters: bool) -> bool {
        if trees.is_empty() {
            return true;
        }
        // Post-gap alignment for ungrouped trees attached to a connected core
        // still differs when a tree has a movable root connector.
        if !has_clusters && trees.iter().any(|tree| !tree.fixed) {
            return false;
        }
        // Frame-edge abductions still diverge before routing with restored trees.
        let graph = &self.translated;
        !graph.edges.iter().any(|edge| {
            let from = &graph.nodes[edge.from];
            let to = &graph.nodes[edge.to];
            from.parent != to.parent || !from.children.is_empty() || !to.children.is_empty()
        })
    }

    fn positioned_layout(
        &self,
        order: &CompoundRoutingOrder,
        nodes: &[NodeGeometry],
        mut paths: Vec<Vec<Point>>,
    ) -> Layout {
        Layout {
            nodes: order
                .nodes
                .iter()
                .map(|&node| nodes[node].clone())
                .collect(),
            edges: order
                .edges
                .iter()
                .map(|&edge| EdgeGeometry {
                    id: self.input.edges[edge].id.clone(),
                    points: std::mem::take(&mut paths[edge]),
                    label: None,
                })
                .collect(),
        }
    }

    fn attempt_result(
        routing: Arc<RoutingInventory>,
        seed: i64,
        completion: Completion,
        orientation: OrientationTrial,
        ranks: Option<&[Option<usize>]>,
        clusters: Vec<RoutingCluster>,
    ) -> Result<Scored<FinishedSeed>, Error> {
        let Completion {
            nodes,
            edges,
            positioned,
            evaluation,
        } = completion;
        let mut nodes: Vec<_> = nodes.into_iter().zip(&routing.global.nodes).collect();
        nodes.sort_unstable_by_key(|(_, node)| node.input_index);
        let mut edges: Vec<_> = crate::route_output::project(edges)?
            .into_iter()
            .zip(&routing.order.edges)
            .collect();
        edges.sort_unstable_by_key(|(_, index)| *index);
        let score = evaluation.score;
        let output = CompoundSeed {
            seed,
            layout: Layout {
                nodes: nodes.into_iter().map(|(body, _)| body).collect(),
                edges: edges.into_iter().map(|(route, _)| route).collect(),
            },
            evaluation,
        };
        Ok(Scored {
            score,
            candidate: FinishedSeed {
                output,
                positioned,
                orientation,
                ranks: ranks.map(<[_]>::to_vec),
                clusters,
                routing,
            },
        })
    }

    fn route(
        &self,
        order: &CompoundRoutingOrder,
        nodes: &[NodeGeometry],
        subjects: RouteSubjects<'_>,
        work: &mut usize,
    ) -> Result<Vec<Vec<Point>>, Error> {
        let mut routes = vec![Vec::new(); self.translated.edges.len()];
        for (index, scope) in order.subgraphs.iter().enumerate() {
            if scope.edges.is_empty() {
                continue;
            }
            let nearby = nearby_compound_nodes(&order.subgraphs, index, nodes, work)?;
            self.route_scope(order, (scope, &nearby), nodes, subjects, &mut routes, work)?;
        }
        if routes.iter().any(|path| path.len() < 2) {
            return Err(Error::InvalidGraph);
        }
        Ok(routes)
    }

    fn route_scope(
        &self,
        order: &CompoundRoutingOrder,
        (scope, nearby): (&Component, &[usize]),
        nodes: &[NodeGeometry],
        subjects: RouteSubjects<'_>,
        routes: &mut [Vec<Point>],
        work: &mut usize,
    ) -> Result<(), Error> {
        let scoped_nodes: Vec<_> = nearby.iter().chain(&scope.nodes).copied().collect();
        let bodies: Vec<_> = scoped_nodes
            .iter()
            .map(|&slot| nodes[slot].clone())
            .collect();
        let ids: Vec<_> = scoped_nodes
            .iter()
            .map(|&slot| self.translated.nodes[slot].id)
            .collect();
        let node_slots = indexed_slots(nodes.len(), &scoped_nodes);
        let edge_slots = indexed_slots(routes.len(), &scope.edges);
        // Attached members are restored into the active routing graph. The
        // same group's geometry in another component is only a nearby obstacle.
        let active_clusters = subjects.clusters.iter().filter(|cluster| {
            cluster.members.iter().any(|&member| {
                node_slots
                    .get(member)
                    .copied()
                    .flatten()
                    .is_some_and(|slot| slot >= nearby.len())
            })
        });
        let clusters = remap_clusters(active_clusters, &node_slots)?;
        let mut trees = subjects
            .trees
            .iter()
            .filter_map(|tree| edge_slots[tree.edge].map(|edge| (tree, edge)))
            .map(|(tree, edge)| {
                Ok(tree_routes::Connector {
                    edge,
                    parent: node_slots[tree.parent].ok_or(Error::InvalidGraph)?,
                    child: node_slots[tree.child].ok_or(Error::InvalidGraph)?,
                    ..*tree
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        trees.sort_unstable_by_key(|tree| tree.child);
        let topology = PositionedTopology {
            shapes: scoped_nodes
                .iter()
                .map(|&slot| self.translated.nodes[slot].shape.into())
                .collect(),
            parents: scoped_nodes
                .iter()
                .map(|&slot| order.parents[slot].and_then(|parent| node_slots[parent]))
                .collect(),
            containers: scoped_nodes
                .iter()
                .map(|&slot| !order.children[slot + 1].is_empty())
                .collect(),
            order: order
                .containers
                .iter()
                .filter_map(|&slot| node_slots[slot])
                .collect(),
            incident: scoped_nodes
                .iter()
                .map(|&slot| {
                    order.incident[slot]
                        .iter()
                        .filter_map(|&edge| edge_slots[edge])
                        .collect()
                })
                .collect(),
            pairs: scope
                .edges
                .iter()
                .map(|&edge| {
                    let edge = &self.translated.edges[edge];
                    Ok([
                        node_slots[edge.from].ok_or(Error::InvalidGraph)?,
                        node_slots[edge.to].ok_or(Error::InvalidGraph)?,
                    ])
                })
                .collect::<Result<_, Error>>()?,
        };
        let edges: Vec<_> = scope
            .edges
            .iter()
            .zip(&topology.pairs)
            .map(|(&slot, &owners)| {
                let source = &self.translated.edges[slot];
                ordinary_edge(owners, [source.source_arrow, source.target_arrow])
            })
            .collect();
        let ranks = subjects.ranks.map(|ranks| {
            scoped_nodes
                .iter()
                .map(|&slot| ranks[slot])
                .collect::<Vec<_>>()
        });
        let (visibility, tree_paths) = if let Some(levels) = &ranks {
            if !trees.is_empty() {
                return Err(Error::UnsupportedGraph);
            }
            (
                rectangular_ranked_clustered_linked_visibility(
                    &bodies,
                    &topology.parents,
                    &topology.incident,
                    RankedVisibility {
                        ids: &ids,
                        levels,
                        direction: self.input.direction.as_deref(),
                        containers: &topology.containers,
                        edges: &topology.pairs,
                    },
                    &clusters,
                )?,
                Vec::new(),
            )
        } else if order.subgraphs.len() == 1 && trees.is_empty() {
            (
                topology.clustered_visibility(&bodies, &clusters)?,
                Vec::new(),
            )
        } else {
            let ports: Vec<_> = scoped_nodes
                .iter()
                .map(|&slot| {
                    let group = order.parents[slot].map_or(0, |parent| parent + 1);
                    order.children[group]
                        .iter()
                        .any(|&node| !order.incident[node].is_empty())
                })
                .collect();
            compound_linked_visibility_with_trees(
                &bodies,
                &topology.parents,
                &topology.containers,
                &topology.pairs,
                &topology.incident,
                CompoundOvg {
                    shapes: topology.shape_ports(),
                    clusters: &clusters,
                    nearby: nearby.len(),
                    ports: (order.subgraphs.len() > 1).then_some(ports.as_slice()),
                    trees: &trees,
                },
            )?
        };
        let labels = vec![None; bodies.len()];
        let mut search =
            topology.search_with_nearby(&visibility, &bodies, &labels, nearby.len())?;
        let cluster_nodes = if tree_paths.is_empty() {
            HashSet::new()
        } else {
            clusters
                .iter()
                .flat_map(|group| &group.members)
                .copied()
                .collect()
        };
        search.set_clusters(clusters)?;
        let is_top_down = ranks
            .as_ref()
            .is_some_and(|levels| levels.first().is_some_and(Option::is_some));
        let selected = if is_top_down {
            search.route_flavor(Flavor::TopDownLeftRight, &ids, &edges, work)?
        } else if !tree_paths.is_empty() {
            let fixed = tree_routes::trace_fixed(&visibility, &tree_paths, &topology.pairs);
            let fixed = fixed
                .iter()
                .map(|(edge, vertices)| FixedPath::Tree {
                    edge: *edge,
                    vertices,
                })
                .collect::<Vec<_>>();
            search.select_flavor_with_topology(&ids, &edges, &fixed, &cluster_nodes, work)?
        } else {
            search.select_flavor(&ids, &edges, work)?
        }
        .ok_or(Error::UnsupportedGraph)?;
        for route in search.materialize_selected_routes(&selected, &edges, work)? {
            routes[scope.edges[route.edge]] = route.points;
        }
        Ok(())
    }
}

fn nearby_compound_nodes(
    scopes: &[Component],
    index: usize,
    nodes: &[NodeGeometry],
    work: &mut usize,
) -> Result<Vec<usize>, Error> {
    if scopes.len() <= 1 {
        return Ok(Vec::new());
    }
    let active: Vec<_> = scopes[index]
        .nodes
        .iter()
        .map(|&slot| nodes[slot].clone())
        .collect();
    let bounds = component_bounds(&active).map(f64::round);
    let mut nearby = Vec::new();
    for (other, scope) in scopes.iter().enumerate() {
        if other == index {
            continue;
        }
        for &slot in &scope.nodes {
            *work = work.checked_sub(active.len() + 1).ok_or(Error::WorkLimit)?;
            if nearby_obstacle(bounds, &active, &nodes[slot]) {
                nearby.push(slot);
            }
        }
    }
    Ok(nearby)
}

fn indexed_slots(size: usize, order: &[usize]) -> Vec<Option<usize>> {
    let mut slots = vec![None; size];
    for (slot, &index) in order.iter().enumerate() {
        slots[index] = Some(slot);
    }
    slots
}

fn remap_clusters<'a>(
    clusters: impl IntoIterator<Item = &'a RoutingCluster>,
    slots: &[Option<usize>],
) -> Result<Vec<RoutingCluster>, Error> {
    clusters
        .into_iter()
        .map(|cluster| {
            Ok(RoutingCluster {
                members: cluster
                    .members
                    .iter()
                    .map(|&member| {
                        slots
                            .get(member)
                            .copied()
                            .flatten()
                            .ok_or(Error::InvalidGraph)
                    })
                    .collect::<Result<_, _>>()?,
                arrangement: cluster.arrangement,
                desired: cluster.desired,
            })
        })
        .collect()
}

pub(crate) fn cluster_membership(
    nodes: usize,
    clusters: &[RoutingCluster],
) -> Result<Vec<Option<usize>>, Error> {
    if clusters.is_empty() {
        return Ok(Vec::new());
    }
    let mut membership = vec![None; nodes];
    for (index, cluster) in clusters.iter().enumerate() {
        if cluster.members.len() < 2 {
            return Err(Error::InvalidGraph);
        }
        for &node in &cluster.members {
            if membership
                .get_mut(node)
                .ok_or(Error::InvalidGraph)?
                .replace(index)
                .is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
    }
    Ok(membership)
}

/// Replays the route tail for a positioned rectangle compound in solver order.
/// Routes use layout-time orientation after source-only arrows are reversed.
///
/// # Errors
/// Rejects inconsistent or unsupported topology and exhausted route or label work.
pub fn complete_positioned(input: &Graph, layout: Layout) -> Result<PositionedCompound, Error> {
    complete_positioned_with_clusters(input, layout, &[])
}

/// Replays the positioned compound route tail with restored cluster members.
/// Cluster member slots use the depth-first authored layout graph order.
/// # Errors
/// Rejects inconsistent ownership, missing paths and exhausted route work.
pub fn complete_positioned_with_clusters(
    input: &Graph,
    layout: Layout,
    clusters: &[RoutingCluster],
) -> Result<PositionedCompound, Error> {
    let (graph, remapped) = replay_positioned_topology(input, &layout, clusters)?;
    let Completion {
        nodes,
        edges,
        evaluation,
        ..
    } = complete(&graph, layout, None, &remapped, &RouteTrees::default())?;
    Ok(PositionedCompound {
        layout: Layout {
            nodes,
            edges: crate::route_output::project(edges)?,
        },
        evaluation,
    })
}

fn restored_graph(
    graph: &LayoutGraph,
    routing: &CompoundRoutingOrder,
    nodes: &[usize],
    edges: &[usize],
) -> Result<LayoutGraph, Error> {
    let node_slots = indexed_slots(graph.nodes.len(), nodes);
    let edge_slots = indexed_slots(graph.edges.len(), edges);
    let mut restored = graph.reordered(nodes, edges)?;
    let translate = |members: &[usize]| {
        members
            .iter()
            .map(|&member| node_slots[member].ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()
    };
    restored.roots = translate(&routing.children[0])?;
    for (node, &slot) in restored.nodes.iter_mut().zip(nodes) {
        node.children = translate(&routing.children[slot + 1])?;
        node.incident_edges = routing.incident[slot]
            .iter()
            .map(|&edge| edge_slots[edge].ok_or(Error::InvalidGraph))
            .collect::<Result<_, _>>()?;
    }
    Ok(restored)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedCaptions {
    pub node_boxes: Vec<Option<Box>>,
    pub edge_labels: Vec<Option<RoutedLabel>>,
    pub edge_boxes: Vec<Option<Box>>,
}

/// Replays label placement for a positioned compound in solver order.
/// Cluster member slots use the depth-first authored graph order.
///
/// # Errors
/// Rejects missing bodies, malformed paths, incorrect cluster membership or loops.
pub fn place_positioned_captions(
    input: &Graph,
    layout: Layout,
    clusters: &[RoutingCluster],
) -> Result<PositionedCaptions, Error> {
    place_positioned_captions_with_cancellation(input, layout, clusters, Cancellation::None)
}

/// Replays the production compound label stage with cooperative cancellation.
///
/// # Errors
/// Returns an input, work-limit or cancellation error before publishing captions.
pub fn place_positioned_captions_with_cancellation(
    input: &Graph,
    mut layout: Layout,
    clusters: &[RoutingCluster],
    cancellation: Cancellation<'_>,
) -> Result<PositionedCaptions, Error> {
    let (graph, clusters) = replay_positioned_topology(input, &layout, clusters)?;
    let bodies: Vec<_> = layout.nodes.iter().map(body_box).collect();
    let paths = take_paths(&mut layout.edges);
    let captions = place_compound(&graph, &bodies, &paths, &clusters, cancellation)?;
    Ok(PositionedCaptions {
        node_boxes: captions.node_boxes,
        edge_labels: captions.edge_labels,
        edge_boxes: captions.edge_boxes,
    })
}

/// A previously measured edge caption. The route retains the supplied location
/// if it is fixed or omitted from the requested connector list.
#[derive(Clone, Copy, Deserialize)]
pub struct EdgeCaptionLocation {
    pub anchor: Anchor,
    pub percentage: f64,
    pub fixed: bool,
}

/// A previously positioned node caption in the current body coordinates.
#[derive(Clone, Copy, Deserialize)]
pub struct PositionedNodeCaption {
    pub bounds: Box,
    pub outside: bool,
}

/// A caller-owned snapshot of captions before relabeling selected routes.
/// All slots index the supplied positioned layout in its current order.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeCaptionSelection {
    pub requested: Vec<usize>,
    pub edge_locations: Vec<Option<EdgeCaptionLocation>>,
    pub node_captions: Vec<Option<PositionedNodeCaption>>,
    #[serde(default)]
    pub node_icons: Vec<Option<Box>>,
    #[serde(default)]
    pub arrowhead_boxes: Vec<[Option<Box>; 2]>,
}

/// All edge captions after a successful selected placement, in layout order.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedEdgeCaptions {
    pub edge_labels: Vec<Option<RoutedLabel>>,
    pub edge_boxes: Vec<Option<Box>>,
    pub work: i64,
}

/// Places new captions on selected already-routed connectors. Existing captions
/// and node bodies remain reserved throughout the search. Paths use layout-time
/// orientation after source-only edges have been reversed.
///
/// # Errors
/// Rejects inconsistent caption state, duplicate selection, invalid routes,
/// exhausted label work or cancellation without publishing any caption changes.
pub fn place_positioned_edge_captions(
    input: &Graph,
    mut layout: Layout,
    clusters: &[RoutingCluster],
    captions: &EdgeCaptionSelection,
    cancellation: Cancellation<'_>,
) -> Result<PositionedEdgeCaptions, Error> {
    let (graph, clusters) = replay_positioned_topology(input, &layout, clusters)?;
    let bodies: Vec<_> = layout.nodes.iter().map(body_box).collect();
    let paths = take_paths(&mut layout.edges);
    place_new_edges(&graph, &bodies, &paths, &clusters, captions, cancellation)
}

/// A positioned layout after lane reassignment, with the charged work.
#[derive(Serialize)]
pub struct PositionedRouteOrdering {
    pub layout: Layout,
    pub work: usize,
}

/// Reassigns labeled straight duplicates to free outside lanes in the supplied
/// positioned route order. Paths use layout-time orientation and selected
/// cluster members use the depth-first authored graph slots.
///
/// # Errors
/// Rejects inconsistent route ownership, excessive work or cancellation.
pub fn reorder_positioned_duplicate_routes(
    input: &Graph,
    mut layout: Layout,
    clusters: &[RoutingCluster],
    cancellation: Cancellation<'_>,
) -> Result<PositionedRouteOrdering, Error> {
    // An unlabeled inventory never consults restored endpoint incidences.
    let clusters = if input.edges.iter().any(|edge| !edge.label.is_empty()) {
        clusters
    } else {
        &[]
    };
    let (graph, _) = replay_positioned_topology(input, &layout, clusters)?;
    let topology = PositionedTopology::new(&graph);
    let connectors = ordinary_edges(&graph);
    let mut paths = take_paths(&mut layout.edges);
    let work = reorder_compound_duplicates(
        &graph,
        &connectors,
        &topology.incident,
        &mut paths,
        cancellation,
    )?;
    for (edge, path) in layout.edges.iter_mut().zip(paths) {
        edge.points = path;
    }
    Ok(PositionedRouteOrdering { layout, work })
}

fn replay_positioned_topology(
    input: &Graph,
    layout: &Layout,
    clusters: &[RoutingCluster],
) -> Result<(LayoutGraph, Vec<RoutingCluster>), Error> {
    if layout.nodes.len() != input.nodes.len() || layout.edges.len() != input.edges.len() {
        return Err(Error::InvalidGraph);
    }
    let graph = LayoutGraph::translate(input)?;
    let (nodes, edges) = graph.order_for_layout(input, layout)?;
    let remapped = remap_clusters(clusters, &indexed_slots(graph.nodes.len(), &nodes))?;
    let graph = if clusters.is_empty() {
        graph.reordered(&nodes, &edges)?
    } else {
        let mut measured = graph.clone();
        measured.prescale();
        let routing = CompoundRoutingOrder::new(&measured)?;
        restored_graph(&graph, &routing, &nodes, &edges)?
    };
    Ok((graph, remapped))
}

struct Completion {
    nodes: Vec<NodeGeometry>,
    edges: Vec<RoutedEdge>,
    positioned: PositionedGraph,
    evaluation: Evaluation,
}

fn complete(
    graph: &LayoutGraph,
    mut layout: Layout,
    ranks: Option<&[Option<usize>]>,
    clusters: &[RoutingCluster],
    trees: &RouteTrees,
) -> Result<Completion, Error> {
    crate::simplify::simplify_translated(graph, &mut layout)?;
    let mut paths = take_paths(&mut layout.edges);
    let connectors = ordinary_edges(graph);
    let topology = PositionedTopology::new(graph);
    let mut work = MAX_ROUTE_WORK;
    swap_ports(
        &layout.nodes,
        &topology.parents,
        &connectors,
        &mut paths,
        &mut work,
    )?;
    let membership = cluster_membership(layout.nodes.len(), clusters)?;
    topology.straight_fallback(
        &layout.nodes,
        &connectors,
        &mut paths,
        ranks.unwrap_or(&[]),
        (&membership, &trees.fixed),
        &mut work,
    )?;
    for (edge, path) in layout.edges.iter_mut().zip(paths) {
        edge.points = path;
    }
    let shapes = topology.shape_ports();
    let arrangements: Vec<_> = clusters
        .iter()
        .map(|cluster| (cluster.arrangement == cluster.desired).then_some(cluster.arrangement))
        .collect();
    if shapes.is_some() {
        let texts = topology.initialized_node_labels(graph, &layout.nodes);
        balance_shape_ports(
            topology.obstacles(&layout.nodes, &connectors),
            &mut layout.edges,
            &texts,
            (&membership, &arrangements),
            &trees.locked,
        )?;
    } else {
        crate::balance::balance_translated(
            graph,
            &mut layout,
            &membership,
            &arrangements,
            &trees.locked,
        )?;
    }
    let mut paths = take_paths(&mut layout.edges);
    if !clusters.is_empty() {
        let mut branch_work = MAX_SELECTED_ROUTE_WORK;
        fix_cluster_edge_branching(
            &layout.nodes,
            BranchTopology {
                edge_owners: &topology.pairs,
                incident: &topology.incident,
                member_clusters: &membership,
                arrangements: &arrangements,
            },
            &mut paths,
            &mut branch_work,
        )?;
    }
    if let Some(shapes) = shapes {
        trace_shape_ports(&layout.nodes, shapes, &topology.pairs, &mut paths)?;
    }
    reorder_compound_duplicates(
        graph,
        &connectors,
        &topology.incident,
        &mut paths,
        Cancellation::None,
    )?;
    for (edge, path) in layout.edges.iter_mut().zip(paths) {
        edge.points = path;
    }
    if ranks.is_none() {
        crate::placement::pack_compounds(graph, &mut layout)?;
    } else {
        let mut work = crate::limits::WorkGuard::new(
            crate::limits::Cancellation::None,
            "ranked routed inventory",
            crate::limits::MAX_BIN_PACK_WORK_UNITS,
        )
        .map_err(crate::limits::WorkError::into_layout_error)?;
        crate::placement::routed_inventory::validate(graph, &layout.edges, &mut work)?;
    }
    let paths = take_paths(&mut layout.edges);
    finish(graph, layout, paths, ranks.is_none(), clusters, trees)
}

fn reorder_compound_duplicates(
    graph: &LayoutGraph,
    connectors: &[OrdinaryEdge],
    incidence: &[Vec<usize>],
    paths: &mut [Vec<Point>],
    cancellation: Cancellation<'_>,
) -> Result<usize, Error> {
    let labeled: Vec<_> = graph
        .edges
        .iter()
        .map(|edge| edge.label.is_some())
        .collect();
    let mut remaining = MAX_SELECTED_ROUTE_WORK;
    reorder_duplicate_routes_with_cancellation(
        connectors,
        paths,
        &labeled,
        Some(incidence),
        &mut remaining,
        cancellation,
    )?;
    Ok(MAX_SELECTED_ROUTE_WORK - remaining)
}

fn finish(
    graph: &LayoutGraph,
    mut layout: Layout,
    mut paths: Vec<Vec<Point>>,
    finish_channels: bool,
    clusters: &[RoutingCluster],
    trees: &RouteTrees,
) -> Result<Completion, Error> {
    let bodies: Vec<_> = layout.nodes.iter().map(body_box).collect();
    let captions = place_compound_with_tree_hints(
        graph,
        &bodies,
        &paths,
        clusters,
        (!trees.hints.is_empty()).then_some(trees.hints.as_slice()),
        Cancellation::None,
    )?;
    if finish_channels {
        let topology = PositionedTopology::new(graph);
        let connectors = ordinary_edges(graph);
        let labeled: Vec<_> = graph
            .edges
            .iter()
            .map(|edge| edge.label.is_some())
            .collect();
        let curved: Vec<_> = graph.edges.iter().map(|edge| edge.is_curve).collect();
        finish_positioned_routes(
            topology.obstacles(&layout.nodes, &connectors),
            &mut paths,
            &labeled,
            ShortcutInventory {
                curved_edges: &curved,
                tree_nodes: &trees.solver_members,
                ..ShortcutInventory::default()
            },
            &captions.node_boxes,
            &captions.edge_labels,
        )?;
    }
    let mut edges = layout
        .edges
        .into_iter()
        .zip(
            graph
                .edges
                .iter()
                .zip(paths)
                .zip(captions.edge_labels.iter().copied()),
        )
        .map(|(edge, ((source, points), label))| RoutedEdge {
            id: edge.id,
            points,
            label,
            reversed_for_layout: source.reversed_for_layout,
        })
        .collect::<Vec<_>>();
    crate::normalize::normalize_routed(&mut layout.nodes, &mut edges)?;
    crate::flat::validate_authored(graph, &layout.nodes, &edges)?;
    let positioned = positioned_graph(graph, &layout.nodes, &edges, &captions, clusters)?;
    let evaluation = crate::quality::evaluate(&positioned, None).map_err(evaluation_error)?;
    Ok(Completion {
        nodes: layout.nodes,
        edges,
        positioned,
        evaluation,
    })
}

struct PositionedTopology {
    shapes: Vec<PortShape>,
    parents: Vec<Option<usize>>,
    containers: Vec<bool>,
    order: Vec<usize>,
    incident: Vec<Vec<usize>>,
    pairs: Vec<[usize; 2]>,
}

impl PositionedTopology {
    fn new(graph: &LayoutGraph) -> Self {
        let tree = TreePreprocess::from_authored(graph);
        Self {
            shapes: graph.nodes.iter().map(|node| node.shape.into()).collect(),
            parents: graph.nodes.iter().map(|node| node.parent).collect(),
            containers: graph
                .nodes
                .iter()
                .map(|node| !node.children.is_empty())
                .collect(),
            order: tree
                .container_order()
                .into_iter()
                .filter_map(|node| node.checked_sub(1))
                .collect(),
            incident: tree.incident,
            pairs: graph
                .edges
                .iter()
                .map(|edge| [edge.from, edge.to])
                .collect(),
        }
    }

    fn visibility(
        &self,
        nodes: &[NodeGeometry],
    ) -> Result<crate::ovg_seed::LinkedVisibility, Error> {
        compound_linked_visibility(
            nodes,
            &self.parents,
            &self.containers,
            &self.pairs,
            &self.incident,
            self.shape_ports(),
        )
    }

    fn clustered_visibility(
        &self,
        nodes: &[NodeGeometry],
        clusters: &[RoutingCluster],
    ) -> Result<crate::ovg_seed::LinkedVisibility, Error> {
        if clusters.is_empty() {
            return self.visibility(nodes);
        }
        compound_linked_visibility_with_clusters(
            nodes,
            &self.parents,
            &self.containers,
            &self.pairs,
            &self.incident,
            self.shape_ports(),
            clusters,
        )
    }

    fn search<'a>(
        &'a self,
        visibility: &'a crate::ovg_seed::LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<crate::ovg_seed::flat_search::Rectangle>],
    ) -> Result<FlatSearch<'a>, Error> {
        self.search_with_nearby(visibility, nodes, labels, 0)
    }

    fn search_with_nearby<'a>(
        &'a self,
        visibility: &'a crate::ovg_seed::LinkedVisibility,
        nodes: &'a [NodeGeometry],
        labels: &'a [Option<crate::ovg_seed::flat_search::Rectangle>],
        nearby: usize,
    ) -> Result<FlatSearch<'a>, Error> {
        let weights = Weights::for_active_rectangles(nodes, &self.pairs, &self.containers, nearby)?;
        FlatSearch::with_nearby_container_shapes(
            visibility,
            nodes,
            labels,
            weights,
            (&self.parents, &self.containers, &self.order),
            self.shape_ports(),
            nearby,
        )
    }

    fn shape_ports(&self) -> Option<&[PortShape]> {
        self.shapes
            .iter()
            .any(|&shape| shape != PortShape::Square)
            .then_some(&self.shapes)
    }

    fn obstacles<'a>(
        &'a self,
        nodes: &'a [NodeGeometry],
        edges: &'a [OrdinaryEdge],
    ) -> RouteObstacles<'a> {
        RouteObstacles {
            nodes,
            edges,
            shapes: self.shape_ports(),
            parents: &self.parents,
        }
    }

    fn initialized_node_labels(
        &self,
        graph: &LayoutGraph,
        bodies: &[NodeGeometry],
    ) -> Vec<PositionedText> {
        graph
            .nodes
            .iter()
            .zip(bodies)
            .enumerate()
            .filter_map(|(index, (node, body))| {
                let caption = crate::labeling::initialized_caption(
                    body_box(body),
                    self.shapes[index],
                    node.label.as_ref()?,
                    self.containers[index],
                );
                Some(PositionedText {
                    owner: TextOwner::Node(index),
                    area: Rectangle {
                        x: caption.x,
                        y: caption.y,
                        width: caption.width,
                        height: caption.height,
                    },
                })
            })
            .collect()
    }

    fn straight_fallback(
        &self,
        nodes: &[NodeGeometry],
        edges: &[OrdinaryEdge],
        paths: &mut [Vec<Point>],
        ranks: &[Option<usize>],
        (clustered, fixed): (&[Option<usize>], &[bool]),
        work: &mut usize,
    ) -> Result<(), Error> {
        let visibility = self.visibility(nodes)?;
        self.search(&visibility, nodes, &vec![None; nodes.len()])?
            .straight_edges_fallback_except(edges, paths, ranks, clustered, fixed, work)
    }
}

fn take_paths(edges: &mut [EdgeGeometry]) -> Vec<Vec<Point>> {
    edges
        .iter_mut()
        .map(|edge| std::mem::take(&mut edge.points))
        .collect()
}

fn ordinary_edges(graph: &LayoutGraph) -> Vec<OrdinaryEdge> {
    graph
        .edges
        .iter()
        .map(|edge| ordinary_edge([edge.from, edge.to], [edge.source_arrow, edge.target_arrow]))
        .collect()
}

fn painted_label(label: Box, horizontal_mask: f64) -> Rectangle {
    Rectangle {
        x: label.x - horizontal_mask,
        y: label.y,
        width: label.width + 2.0 * horizontal_mask,
        height: label.height,
    }
}

fn evaluation_error(error: EvaluationError) -> Error {
    match error {
        EvaluationError::InvalidGeometry => Error::InvalidGraph,
        EvaluationError::Cancelled
        | EvaluationError::ResourceLimit
        | EvaluationError::WorkLimit => Error::WorkLimit,
    }
}

fn positioned_graph(
    graph: &LayoutGraph,
    bodies: &[NodeGeometry],
    routes: &[RoutedEdge],
    captions: &OrdinaryLabels,
    clusters: &[RoutingCluster],
) -> Result<PositionedGraph, Error> {
    let membership = cluster_membership(graph.nodes.len(), clusters)?;
    let boxes = captions.node_boxes_for(bodies.iter().map(body_box));
    let nodes = bodies
        .iter()
        .zip(&graph.nodes)
        .zip(boxes.iter().zip(&captions.node_label_outside))
        .enumerate()
        .map(
            |(index, ((body, node), (&label, &outside_label)))| PositionedNode {
                body: body_box(body),
                container: node.parent,
                effective_container: node.parent,
                ancestry_parent: membership
                    .get(index)
                    .copied()
                    .flatten()
                    .map(|cluster| graph.nodes.len() + cluster)
                    .or(node.parent),
                is_container: !node.children.is_empty(),
                clustered: membership.get(index).is_some_and(Option::is_some),
                label,
                outside_label,
                icon: None,
                outside_icon_reserve: None,
                fixed_top_left: None,
                modifier_extension: None,
                loop_offsets: [0.0; 4],
            },
        )
        .collect();
    let edges = routes
        .iter()
        .zip(&graph.edges)
        .map(|(route, edge)| PositionedEdge {
            source: edge.from,
            target: edge.to,
            points: route.points.clone(),
            label: route.label.and_then(|caption| {
                let origin = caption.top_left(&route.points, LAYOUT_STROKE_WIDTH)?;
                Some(Box {
                    x: origin.x,
                    y: origin.y,
                    width: caption.width,
                    height: caption.height,
                })
            }),
            label_is_positioned: route.label.is_some(),
            source_arrowhead_label: None,
            target_arrowhead_label: None,
        })
        .collect();
    Ok(PositionedGraph {
        nodes,
        edges,
        detached_ancestry: clusters
            .iter()
            .map(|group| graph.nodes[group.members[0]].parent)
            .collect(),
    })
}

#[cfg(test)]
mod tests;
