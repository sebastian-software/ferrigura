// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde:
// internal/layoutgraph/{graph,node}.go and internal/placement/node_placement.go.

use std::collections::HashMap;

use crate::layout_graph::{Component, Direction, LayoutGraph, OrientationTrial, Shape};

use super::PlacementOrder;
use crate::{Edge, Error, Graph, Node, NodeGeometry};

/// Runs translation, prescale and seeded placement on the measured input of a
/// flat rectangular component whose topology is unchanged by preprocessing.
///
/// # Errors
/// Rejects invalid measurements, nested or nonrectangular input, or topology
/// outside the flat placement stages.
pub fn sized_transition_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<NodeGeometry>, Error> {
    let component = measured_component(input)?;
    super::transition_to_sized(&component.graph, seed, &component.entity_order)
}

/// Runs the first complete sized-search pass from Ferrigura's measured input.
///
/// # Errors
/// Returns an error for invalid measurements, unsupported topology, or placement work limits.
pub fn first_sized_pass_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<NodeGeometry>, Error> {
    let component = measured_component(input)?;
    super::first_sized_pass(&component.graph, seed, component.order())
}

/// Runs the complete size-aware annealing phase for a flat measured component.
///
/// # Errors
/// Rejects invalid preprocessed topology, measurements, or exhausted placement work.
pub fn sized_phase_from_measurements(input: &Graph, seed: i64) -> Result<Vec<NodeGeometry>, Error> {
    let component = measured_component(input)?;
    super::optimize_sized_phase(&component.graph, seed, component.order())
}

/// Runs placement and local packing for a flat measured component.
///
/// # Errors
/// Rejects invalid topology, measurements, or exhausted placement work.
pub fn flat_placement_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<NodeGeometry>, Error> {
    let component = measured_component(input)?;
    super::place_flat_component(&component.graph, seed, component.order())
}

/// Runs measured flat placement through the box refinements before routing.
///
/// # Errors
/// Rejects invalid topology, measurements, or exhausted placement work.
pub fn refined_flat_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<NodeGeometry>, Error> {
    measured_component(input)?.place(seed)
}

pub(crate) struct MeasuredComponent {
    pub graph: Graph,
    pub port_shapes: Vec<crate::ovg_seed::PortShape>,
    pub node_labels: Vec<Option<crate::layout_graph::Label>>,
    pub obstacle_order: Vec<usize>,
    pub node_ids: Vec<i64>,
    entity_order: Vec<usize>,
    pub edge_owners: Vec<[usize; 2]>,
}

pub(super) fn measured_component(input: &Graph) -> Result<MeasuredComponent, Error> {
    MeasuredComponent::new(input, LayoutGraph::translate(input)?)
}

impl MeasuredComponent {
    pub(crate) fn order(&self) -> PlacementOrder<'_> {
        PlacementOrder {
            obstacles: &self.obstacle_order,
            entities: &self.entity_order,
        }
    }

    pub(crate) fn place(&self, seed: i64) -> Result<Vec<NodeGeometry>, Error> {
        self.place_for_trial(seed, &mut OrientationTrial::default())
    }

    pub(crate) fn place_for_trial(
        &self,
        seed: i64,
        orientation: &mut OrientationTrial,
    ) -> Result<Vec<NodeGeometry>, Error> {
        let bodies = super::direct::place_flat_component_for_trial(
            &self.graph,
            seed,
            self.order(),
            orientation,
        )?;
        super::refinement::refine_flat_component_for_trial(
            &self.graph,
            &bodies,
            self.order(),
            orientation,
        )
    }

    pub(crate) fn new(input: &Graph, mut graph: LayoutGraph) -> Result<Self, Error> {
        if graph.roots.len() != graph.nodes.len() || input.nodes.iter().any(|node| node.is_group) {
            return Err(Error::UnsupportedGraph);
        }
        graph.prescale();
        let components = graph.flat_components();
        let [component] = components.as_slice() else {
            return Err(Error::UnsupportedGraph);
        };
        let trees = graph.tree_preprocess()?;
        if trees.tree_roots.iter().any(|roots| !roots.is_empty())
            || !trees.nodes.iter().copied().eq(0..graph.nodes.len())
            || !trees.edges.iter().copied().eq(0..graph.edges.len())
            || trees.containers[0] != graph.roots
            || may_assign_hierarchy(&graph, &component.nodes)
            || !graph.leaf_clusters(&trees, &[])?.clusters.is_empty()
            || has_hub(&graph)
        {
            return Err(Error::UnsupportedGraph);
        }
        Ok(Self::project(input, &graph, component, &graph.roots))
    }

    fn project(
        input: &Graph,
        graph: &LayoutGraph,
        component: &Component,
        siblings: &[usize],
    ) -> Self {
        Self::project_scope(input, graph, component, siblings, graph.direction)
    }

    pub(crate) fn project_scope(
        input: &Graph,
        graph: &LayoutGraph,
        component: &Component,
        siblings: &[usize],
        direction: Option<Direction>,
    ) -> Self {
        let direction = direction.map(|direction| {
            match direction {
                Direction::Top => "BT",
                Direction::Right => "LR",
                Direction::Bottom => "TB",
                Direction::Left => "RL",
            }
            .to_owned()
        });
        let ids = |index: usize| &input.nodes[graph.nodes[index].input_index].id;
        let nodes = component
            .nodes
            .iter()
            .map(|&index| {
                let node = &graph.nodes[index];
                Node {
                    id: ids(index).clone(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: if node.shape == Shape::Square {
                        "rect".into()
                    } else {
                        input.nodes[node.input_index].shape.clone()
                    },
                    width: node.width,
                    height: node.height,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                }
            })
            .collect();
        let edges = component
            .edges
            .iter()
            .map(|&index| {
                let edge = &graph.edges[index];
                let (label, label_width, label_height) =
                    edge.label.as_ref().map_or_else(Default::default, |label| {
                        (label.text.clone(), label.width, label.height)
                    });
                Edge {
                    id: input.edges[index].id.clone(),
                    source: ids(edge.from).clone(),
                    target: ids(edge.to).clone(),
                    source_arrow: edge.source_arrow,
                    target_arrow: edge.target_arrow,
                    label,
                    label_width,
                    label_height,
                }
            })
            .collect();
        // The split orders optimizer nodes by breadth-first reachability. Go's
        // obstruction scan still runs in original container sibling order.
        let mut bfs_index = vec![None; graph.nodes.len()];
        for (index, &slot) in component.nodes.iter().enumerate() {
            bfs_index[slot] = Some(index);
        }
        let obstacle_order = siblings
            .iter()
            .filter_map(|&slot| bfs_index[slot])
            .collect();
        let node_ids: Vec<_> = component
            .nodes
            .iter()
            .map(|&slot| graph.nodes[slot].id)
            .collect();
        let mut entity_order: Vec<_> = (0..node_ids.len()).collect();
        entity_order.sort_unstable_by_key(|&index| node_ids[index]);
        let edge_owners = component
            .edges
            .iter()
            .map(|&slot| {
                let edge = &graph.edges[slot];
                [edge.from, edge.to]
                    .map(|node| bfs_index[node].expect("split component owns endpoints"))
            })
            .collect();
        let node_labels = component
            .nodes
            .iter()
            .map(|&slot| graph.nodes[slot].label.clone())
            .collect();
        let port_shapes = component
            .nodes
            .iter()
            .map(|&slot| graph.nodes[slot].shape.into())
            .collect();
        Self {
            graph: Graph {
                direction,
                nodes,
                edges,
            },
            port_shapes,
            node_labels,
            obstacle_order,
            node_ids,
            entity_order,
            edge_owners,
        }
    }
}

/// Places, combines, and refines disconnected measured components before routing.
///
/// # Errors
/// Rejects topology requiring a tree, hierarchy, cluster, or hub placement.
pub fn refined_split_flat_from_measurements(
    input: &Graph,
    seed: i64,
) -> Result<Vec<NodeGeometry>, Error> {
    MeasuredSplit::new(input, LayoutGraph::translate(input)?)?.place(seed)
}

pub(crate) struct MeasuredSplit {
    pub master: MeasuredComponent,
    pub components: Vec<MeasuredComponent>,
}

impl MeasuredSplit {
    pub(crate) fn new(input: &Graph, mut graph: LayoutGraph) -> Result<Self, Error> {
        if graph.roots.len() != graph.nodes.len() || input.nodes.iter().any(|node| node.is_group) {
            return Err(Error::UnsupportedGraph);
        }
        graph.prescale();
        let trees = graph.tree_preprocess()?;
        let components = graph.flat_components();
        if components.len() < 2
            || components
                .iter()
                .any(|component| may_assign_hierarchy(&graph, &component.nodes))
            || trees.tree_roots.iter().any(|roots| !roots.is_empty())
            || trees.nodes.len() != graph.nodes.len()
            || !graph.leaf_clusters(&trees, &[])?.clusters.is_empty()
            || has_hub(&graph)
        {
            return Err(Error::UnsupportedGraph);
        }

        let master = Component {
            nodes: trees.nodes,
            edges: trees.edges,
        };
        let master = MeasuredComponent::project(input, &graph, &master, &trees.containers[0]);
        let components = components
            .iter()
            .map(|component| {
                MeasuredComponent::project(input, &graph, component, &trees.containers[0])
            })
            .collect();
        Ok(Self { master, components })
    }

    pub(crate) fn place(&self, seed: i64) -> Result<Vec<NodeGeometry>, Error> {
        self.place_for_trial(seed, &mut OrientationTrial::default())
    }

    pub(crate) fn place_for_trial(
        &self,
        seed: i64,
        orientation: &mut OrientationTrial,
    ) -> Result<Vec<NodeGeometry>, Error> {
        let mut placed = self
            .components
            .iter()
            .map(|component| {
                super::direct::place_flat_subgraph_for_trial(
                    &component.graph,
                    seed,
                    component.order(),
                    orientation,
                )
            })
            .collect::<Result<Vec<_>, Error>>()?;
        super::combine_flat_components(&self.master.graph, &mut placed)?;
        let mut coordinates: HashMap<_, _> = placed
            .into_iter()
            .flatten()
            .map(|body| (body.id.clone(), body))
            .collect();
        let ordered = self
            .master
            .graph
            .nodes
            .iter()
            .map(|node| coordinates.remove(&node.id).ok_or(Error::InvalidGraph))
            .collect::<Result<Vec<_>, _>>()?;
        super::refinement::refine_flat_component_for_trial(
            &self.master.graph,
            &ordered,
            self.master.order(),
            orientation,
        )
    }
}

// Automatic hierarchy discovery requires a source and a distinct sink. Keep
// potential hierarchies in the hierarchy path until ranking is available.
fn may_assign_hierarchy(graph: &LayoutGraph, nodes: &[usize]) -> bool {
    if nodes.len() < 3 {
        return false;
    }
    let conforms = |index: usize, source: bool| {
        graph.nodes[index].incident_edges.iter().all(|&edge| {
            let edge = &graph.edges[edge];
            if edge.from == edge.to {
                return true;
            }
            let [own, adjacent] = if edge.from == index {
                [edge.source_arrow, edge.target_arrow]
            } else {
                [edge.target_arrow, edge.source_arrow]
            };
            own != adjacent && adjacent == source
        })
    };
    let source = nodes.iter().copied().find(|&index| conforms(index, true));
    source.is_some_and(|source| {
        nodes
            .iter()
            .any(|&index| index != source && conforms(index, false))
    })
}

// Proximity records a hub when a leaf spoke shares a node with another
// non-leaf connection. These placements need the upstream spoke pass.
fn has_hub(graph: &LayoutGraph) -> bool {
    graph.nodes.iter().enumerate().any(|(index, node)| {
        let (mut leaf, mut non_leaf) = (false, false);
        for &edge in &node.incident_edges {
            let edge = &graph.edges[edge];
            let other = if edge.from == index {
                edge.to
            } else {
                edge.from
            };
            if graph.nodes[other].incident_edges.len() == 1 {
                leaf = true;
            } else {
                non_leaf = true;
            }
        }
        leaf && non_leaf
    })
}
