// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

use std::collections::HashMap;

use serde::Serialize;

mod clusters;
mod frames;
mod initialize;
pub use initialize::{InitialScopeScenario, initial_scope_checkpoints};

use super::placement_hierarchy::{PlacementStep, VisitError, visit_child_views};
use crate::initialize::{Cell, Grid};
use crate::layout_graph::{
    Direction, HerdSide, LayoutGraph, Shape,
    leaf_clusters::Arrangement,
    source_views::{
        CloneError, CompactionAxis, CompactionCost, CompactionScoreRequest, GraphArena,
        RegularCompaction, SourceEdgeLengthOptions, SplitError, SplitOptions, ViewId,
    },
};
use crate::limits::{
    Cancellation, MAX_OPTIMIZATION_WORK_UNITS, WorkError, WorkGuard, scoring::ScoringPoll,
};
use crate::quality::Box;
use crate::sizeless::{
    ClusterLink, CommonUncle, GridPlacementLimit, PlacementOrder,
    source::{LocalOperation, OrthogonalScope},
};
use crate::{Edge, Error, Graph, Node, NodeGeometry, Point};

/// Local kernel bindings derived from the source arena's current graph view.
/// The view owns traversal order; the enclosing container owns sibling order.
pub(crate) struct PreparedPlacementScope {
    graph: Graph,
    entity_ids: Vec<i64>,
    by_slot: Vec<Option<usize>>,
    frames: Option<frames::FrameGeometry>,
    clusters: Vec<Option<ClusterLink>>,
    vessel_arrangements: Vec<Option<Arrangement>>,
    entity_order: Vec<usize>,
    obstacle_order: Vec<usize>,
    nears: Vec<Vec<usize>>,
    herds: Vec<Option<HerdSide>>,
    common_uncles: Vec<Vec<CommonUncle>>,
    placement_limits: Vec<GridPlacementLimit>,
    fixed_anchor: Option<usize>,
    scoped_container: bool,
}

impl PreparedPlacementScope {
    pub(crate) fn from_view(
        arena: &GraphArena,
        view: ViewId,
        container: Option<usize>,
        authored_measurements: Option<&Graph>,
    ) -> Result<Self, Error> {
        let active = arena.view(view);
        let mut by_slot = vec![None; arena.ordered_graph.nodes.len()];
        for (index, &slot) in active.nodes.iter().enumerate() {
            if by_slot
                .get_mut(slot)
                .ok_or(Error::InvalidGraph)?
                .replace(index)
                .is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
        let local = |slot: usize| {
            by_slot
                .get(slot)
                .copied()
                .flatten()
                .ok_or(Error::InvalidGraph)
        };

        let mut entity_ids = Vec::with_capacity(active.nodes.len());
        let mut nodes = Vec::with_capacity(active.nodes.len());
        for &slot in &active.nodes {
            let node = &arena.ordered_graph.nodes[slot];
            let id = authored_measurements
                .and_then(|input| input.nodes.get(node.input_index))
                .map_or_else(|| node.id.to_string(), |node| node.id.clone());
            entity_ids.push(node.id);
            nodes.push(Node {
                id,
                parent_id: None,
                direction: None,
                is_group: false,
                shape: kernel_shape(node.shape).to_owned(),
                width: node.width,
                height: node.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            });
        }
        let edges = active
            .edges
            .iter()
            .map(|&slot| {
                let edge = arena
                    .ordered_graph
                    .edges
                    .get(slot)
                    .ok_or(Error::InvalidGraph)?;
                let from = local(edge.from)?;
                let to = local(edge.to)?;
                let (label, label_width, label_height) =
                    edge.label.as_ref().map_or_else(Default::default, |label| {
                        (label.text.clone(), label.width, label.height)
                    });
                Ok(Edge {
                    id: edge.id.to_string(),
                    source: nodes[from].id.clone(),
                    target: nodes[to].id.clone(),
                    source_arrow: edge.source_arrow,
                    target_arrow: edge.target_arrow,
                    label,
                    label_width,
                    label_height,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let obstacle_order = arena
            .containers(view)
            .get(&container)
            .into_iter()
            .flatten()
            .filter_map(|&slot| local(slot).ok())
            .collect();
        let mut entity_order = (0..entity_ids.len()).collect::<Vec<_>>();
        entity_order.sort_unstable_by_key(|&slot| entity_ids[slot]);
        let nears = active
            .nodes
            .iter()
            .map(|&slot| {
                arena.node_state[slot]
                    .nears
                    .iter()
                    .copied()
                    .map(local)
                    .collect()
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let herds = active
            .nodes
            .iter()
            .map(|&slot| {
                arena
                    .herd_assignment(slot)
                    .and_then(|herd| herd.orientation.side())
            })
            .collect::<Vec<_>>();
        let herds = if herds.iter().any(Option::is_some) {
            herds
        } else {
            Vec::new()
        };
        let common_uncles = if active
            .nodes
            .iter()
            .any(|&node| arena.common_uncle_siblings(view, node).is_some())
        {
            active
                .nodes
                .iter()
                .map(|&node| {
                    arena
                        .common_uncle_siblings(view, node)
                        .unwrap_or_default()
                        .iter()
                        .copied()
                        .map(|slot| match by_slot[slot] {
                            Some(index) => CommonUncle::Local(index),
                            None => {
                                let node = &arena.ordered_graph.nodes[slot];
                                CommonUncle::Outside {
                                    origin: arena.node_state[slot].top_left,
                                    size: [node.width, node.height],
                                }
                            }
                        })
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut vessel_arrangements: Vec<_> = active
            .nodes
            .iter()
            .map(|slot| {
                arena
                    .clusters(view)
                    .get(slot)
                    .and_then(|cluster| arena.cluster_records[cluster.0].arrangement)
            })
            .collect();
        if vessel_arrangements.iter().all(Option::is_none) {
            vessel_arrangements.clear();
        }
        let direction = arena.direction(view, container).map(|value| {
            match value {
                Direction::Top => "BT",
                Direction::Right => "LR",
                Direction::Bottom => "TB",
                Direction::Left => "RL",
            }
            .to_owned()
        });
        let mut anchors = HashMap::new();
        for (local, &node) in active.nodes.iter().enumerate() {
            if arena.ordered_graph.nodes[node].fixed_top_left.is_some() {
                anchors.entry(arena.owning_container(node)).or_insert(local);
            }
        }
        let trees = arena.node_to_tree(view);
        let placement_limits = active
            .nodes
            .iter()
            .map(|&node| GridPlacementLimit {
                fixed: arena.ordered_graph.nodes[node].fixed_top_left,
                anchor: anchors.get(&arena.owning_container(node)).copied(),
                in_tree: trees.is_some_and(|trees| trees.contains_key(&node)),
            })
            .collect();

        Ok(Self {
            graph: Graph {
                direction,
                nodes,
                edges,
            },
            entity_ids,
            by_slot,
            frames: None,
            clusters: Vec::new(),
            vessel_arrangements,
            entity_order,
            obstacle_order,
            nears,
            herds,
            common_uncles,
            placement_limits,
            fixed_anchor: anchors.get(&container).copied(),
            scoped_container: container.is_some(),
        })
    }

    pub(crate) fn orthogonal<'a>(&'a self, ancestor_obstacles: &'a [Box]) -> OrthogonalScope<'a> {
        OrthogonalScope {
            graph: &self.graph,
            order: PlacementOrder {
                obstacles: &self.obstacle_order,
                entities: &self.entity_order,
            },
            entity_ids: &self.entity_ids,
            nears: &self.nears,
            herds: &self.herds,
            common_uncles: &self.common_uncles,
            placement_limits: &self.placement_limits,
            fixed_anchor: self.fixed_anchor,
            ancestor_obstacles,
            clusters: &self.clusters,
            vessel_arrangements: &self.vessel_arrangements,
            frames: self
                .frames
                .as_ref()
                .map(|frames| frames.scoring(&self.entity_ids)),
            scoped_container: self.scoped_container,
            separate_loop_corners: false,
        }
    }
}

pub(crate) struct MeasuredLocalComponent {
    pub(crate) view: ViewId,
    pub(crate) prepared: PreparedPlacementScope,
    pub(crate) initialized: (Grid, bool),
}

pub(crate) fn install_sized_positions(
    arena: &mut GraphArena,
    view: ViewId,
    bodies: &[NodeGeometry],
) -> Result<(), Error> {
    if arena.view(view).nodes.len() != bodies.len() {
        return Err(Error::InvalidGraph);
    }
    for (index, body) in bodies.iter().enumerate() {
        let slot = arena.view(view).nodes[index];
        arena.move_node_to(
            slot,
            Point {
                x: body.x,
                y: body.y,
            },
        )?;
    }
    Ok(())
}

pub(crate) fn join_sized_positions(
    arena: &mut GraphArena,
    view: ViewId,
    bodies: &mut [NodeGeometry],
    cancellation: Cancellation<'_>,
    transactions: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    install_sized_positions(arena, view, bodies)?;
    arena.join_source_distanced_islands(view, cancellation, Some(transactions))?;
    read_sized_positions(arena, view, bodies)
}

pub(crate) fn apply_local_operation(
    arena: &mut GraphArena,
    view: ViewId,
    operation: LocalOperation<'_>,
    cancellation: Cancellation<'_>,
    transactions: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    match operation {
        LocalOperation::GridCompaction(axis, positions) => {
            compact_grid_positions(arena, view, axis, positions, cancellation)
        }
        LocalOperation::SizedTransition(bodies) => {
            install_sized_positions(arena, view, bodies)?;
            for axis in [CompactionAxis::Horizontal, CompactionAxis::Vertical] {
                arena.compact_source_transition(view, axis, true, 3.0, cancellation)?;
            }
            align_transition_to_source_grid(arena, view)?;
            read_sized_positions(arena, view, bodies)
        }
        LocalOperation::JoinSized(bodies) => {
            join_sized_positions(arena, view, bodies, cancellation, transactions)
        }
    }
}

fn compact_grid_positions(
    arena: &mut GraphArena,
    view: ViewId,
    axis: CompactionAxis,
    positions: &mut [Cell],
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    if arena.view(view).nodes.len() != positions.len() {
        return Err(Error::InvalidGraph);
    }
    for (index, &(x, y)) in positions.iter().enumerate() {
        let node = arena.view(view).nodes[index];
        arena.move_node_to(
            node,
            Point {
                x: f64::from(x),
                y: f64::from(y),
            },
        )?;
    }
    arena.compact_source_layout_axis(
        view,
        RegularCompaction {
            axis,
            include_sizes: false,
            factor: 3.0,
            edge_abductions: None,
            move_work_limit: MAX_OPTIMIZATION_WORK_UNITS,
        },
        cancellation,
        &mut score_grid_compaction,
    )?;
    for (&node, position) in arena.view(view).nodes.iter().zip(positions) {
        *position =
            initialize::point_to_cell(arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?)?;
    }
    Ok(())
}

fn score_grid_compaction(
    arena: &mut GraphArena,
    request: CompactionScoreRequest<'_>,
    cancellation: Cancellation<'_>,
) -> Result<f64, Error> {
    let options = SourceEdgeLengthOptions::SIZELESS;
    match request.cost {
        CompactionCost::EdgeLength {
            include_sizes: false,
        } => arena.source_sizeless_nodes_edge_length(request.nodes, options, cancellation),
        CompactionCost::NodeEdgeLength {
            include_sizes: false,
        } => {
            let [node] = request.nodes else {
                return Err(Error::InvalidGraph);
            };
            let poll = ScoringPoll::new(cancellation).map_err(WorkError::into_layout_error)?;
            arena.source_sizeless_node_edge_length(*node, options, &poll)
        }
        _ => return Err(Error::InvalidGraph),
    }
    .map_err(WorkError::into_layout_error)
}

fn align_transition_to_source_grid(arena: &mut GraphArena, view: ViewId) -> Result<(), Error> {
    shift_to_fixed_origin(arena, view)?;

    let cell = arena.view(view).cell_size;
    if cell < 1.0 || !cell.is_finite() || cell.fract() != 0.0 {
        return Err(Error::InvalidGraph);
    }
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        let position = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let aligned = arena.ordered_graph.nodes[node]
            .fixed_top_left
            .unwrap_or_else(|| {
                let align = |coordinate: f64| {
                    if coordinate % cell == 0.0 {
                        coordinate
                    } else {
                        (coordinate / cell).floor() * cell
                    }
                };
                Point {
                    x: align(position.x),
                    y: align(position.y),
                }
            });
        arena.move_node_to(node, aligned)?;
    }
    Ok(())
}

pub(crate) fn finish_sized_positions(
    arena: &mut GraphArena,
    view: ViewId,
    bodies: &[NodeGeometry],
) -> Result<(), Error> {
    install_sized_positions(arena, view, bodies)?;
    shift_to_fixed_origin(arena, view)?;
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        if let Some(fixed) = arena.ordered_graph.nodes[node].fixed_top_left {
            arena.node_state[node].top_left = Some(fixed);
        }
    }
    Ok(())
}

fn shift_to_fixed_origin(arena: &mut GraphArena, view: ViewId) -> Result<(), Error> {
    let Some((node, fixed)) = arena.view(view).nodes.iter().find_map(|&node| {
        arena.ordered_graph.nodes[node]
            .fixed_top_left
            .map(|fixed| (node, fixed))
    }) else {
        return Ok(());
    };
    let current = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    let delta = Point {
        x: fixed.x - current.x,
        y: fixed.y - current.y,
    };
    for index in 0..arena.view(view).nodes.len() {
        let node = arena.view(view).nodes[index];
        arena.move_node_with_children(node, delta)?;
    }
    Ok(())
}

fn read_sized_positions(
    arena: &GraphArena,
    view: ViewId,
    bodies: &mut [NodeGeometry],
) -> Result<(), Error> {
    for (&slot, body) in arena.view(view).nodes.iter().zip(bodies) {
        let position = arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)?;
        body.x = position.x;
        body.y = position.y;
    }
    Ok(())
}

/// Public diagnostic preparation for root-level placement before the source
/// pipeline has supplied container-specific processing. Views are split using
/// the same arena operation as the eventual placement stage.
pub(crate) fn measured_root_scopes(
    input: &Graph,
    seed: i64,
) -> Result<(GraphArena, Vec<MeasuredLocalComponent>, WorkGuard<'static>), Error> {
    let authored = GraphArena::from_layout_graph(LayoutGraph::translate(input)?);
    let arena = authored
        .clone_source_view(authored.root(), Some(Cancellation::None))
        .map_err(CloneError::into_layout_error)?;
    let mut pipeline = super::SourceStartup::new(arena, seed);
    pipeline.run_through(super::pipeline::Stage::PreprocessTrees)?;
    let mut arena = pipeline.arena;
    let root = arena.root();
    let mut guard = WorkGuard::new(
        Cancellation::None,
        "PlaceNodes",
        super::pipeline::MAX_TRANSACTION_WORK,
    )
    .map_err(WorkError::into_layout_error)?;
    let (views, _) = arena
        .split_subgraphs_tracked(
            root,
            SplitOptions {
                include_containers: false,
                include_nears: true,
                traverse_trees: true,
            },
            &mut guard,
        )
        .map_err(SplitError::into_layout_error)?;
    let scopes = views
        .into_iter()
        .map(|view| {
            arena.compute_cell_size(view);
            arena.set_node_owners(view, view);
            let scope = PreparedPlacementScope::from_view(&arena, view, None, Some(input))?;
            let (grid, by_graph_distance) =
                scope.initialize_arena(&mut arena, view, seed, Cancellation::None)?;
            let scope = PreparedPlacementScope::from_view(&arena, view, None, Some(input))?;
            Ok(MeasuredLocalComponent {
                view,
                prepared: scope,
                initialized: (grid, by_graph_distance),
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok((arena, scopes, guard))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CommonUncleScope {
    container: Option<i64>,
    groups: Vec<(i64, Vec<i64>)>,
}

/// Captures ordered common-uncle groups as supplied to local orthogonal placement.
///
/// # Errors
/// Returns invalid measurements or incompatible source scope ownership.
pub fn common_uncle_scope_checkpoints(input: &Graph) -> Result<impl Serialize, Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(input)?);
    let root = arena.root();
    let mut scopes = Vec::new();
    visit_child_views(
        &mut arena,
        root,
        Cancellation::None,
        |_, _, _| {},
        |arena, scope, step| {
            if let PlacementStep::Local {
                view,
                place_orthogonally: true,
                ..
            } = step
            {
                let id = |slot: usize| arena.ordered_graph.nodes[slot].id;
                let mut groups: Vec<_> = arena
                    .view(view)
                    .nodes
                    .iter()
                    .filter_map(|&node| {
                        let members = arena.common_uncle_siblings(view, node)?;
                        Some((id(node), members.iter().copied().map(id).collect()))
                    })
                    .collect();
                groups.sort_unstable_by_key(|(node, _)| *node);
                scopes.push(CommonUncleScope {
                    container: scope.root.map(id),
                    groups,
                });
            }
            Ok(())
        },
    )
    .map_err(VisitError::into_layout_error)?;
    scopes.retain(|scope| !scope.groups.is_empty());
    scopes.sort_unstable_by_key(|scope| scope.container);
    Ok(scopes)
}

fn kernel_shape(shape: Shape) -> &'static str {
    match shape {
        Shape::Square => "rect",
        Shape::Diamond => "diamond",
        Shape::Circle => "circle",
        Shape::Oval => "oval",
        Shape::Cylinder => "cylinder",
        Shape::Hexagon => "hexagon",
        Shape::Table => "sql_table",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_bindings_follow_view_order_but_obstacles_follow_owned_siblings() {
        let input = Graph {
            direction: Some("TB".to_owned()),
            nodes: [("A", 10.0, 12.0), ("B", 20.0, 22.0), ("C", 30.0, 32.0)]
                .into_iter()
                .map(|(id, width, height)| Node {
                    id: id.to_owned(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".to_owned(),
                    width,
                    height,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: vec![Edge {
                id: "CA".to_owned(),
                source: "C".to_owned(),
                target: "A".to_owned(),
                source_arrow: false,
                target_arrow: true,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            }],
        };
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
        let root = arena.root();
        let slot = |arena: &GraphArena, input_index| {
            arena
                .ordered_graph
                .nodes
                .iter()
                .position(|node| node.input_index == input_index)
                .unwrap()
        };
        let [a, b, c] = [0, 1, 2].map(|index| slot(&arena, index));
        let view = arena.new_view();
        arena.copy_entities_from(view, root);
        arena.view_mut(view).nodes = vec![c, a];
        arena.view_mut(view).edges = vec![0];
        arena.node_state[c].nears.insert(a);
        let generated = arena.ordered_graph.nodes[c].id.to_string();
        arena.ordered_graph.nodes[c].input_index = usize::MAX;

        let projection =
            PreparedPlacementScope::from_view(&arena, view, None, Some(&input)).unwrap();
        let scope = projection.orthogonal(&[]);
        assert_eq!(
            scope
                .graph
                .nodes
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>(),
            [generated.as_str(), "A"]
        );
        assert_eq!(scope.order.obstacles, [1, 0]);
        assert_eq!(scope.graph.direction.as_deref(), Some("TB"));
        assert_eq!(scope.nears, [vec![1], vec![]]);
        assert_eq!(
            scope.entity_ids,
            [
                arena.ordered_graph.nodes[c].id,
                arena.ordered_graph.nodes[a].id
            ]
        );
        assert_eq!(scope.graph.edges[0].source, generated);
        assert_eq!(scope.graph.edges[0].target, "A");
        let numeric = PreparedPlacementScope::from_view(&arena, view, None, None).unwrap();
        assert_eq!(
            numeric.graph.nodes[1].id,
            arena.ordered_graph.nodes[a].id.to_string()
        );
        assert_eq!(arena.view(root).nodes, [a, b, c]);
        assert_eq!(arena.view(view).nodes, [c, a]);
    }
}
