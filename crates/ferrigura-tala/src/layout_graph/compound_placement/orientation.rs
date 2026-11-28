// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/direct.go.

use std::collections::{HashMap, HashSet};

use super::fitting::{fit, position_children};
use super::leaf::LocalInputs;
use super::{Abduction, Herds, PlacedBody, Scope};
use crate::initialize::preferred_direction;
use crate::layout_graph::{Component, Direction};
use crate::sizeless::measured::MeasuredComponent;
use crate::sizeless::{FrameDescendant, clear_rotated_scope, directed_mirror_axes};
use crate::{Error, NodeGeometry, Point};

pub(super) struct DirectedComponent {
    pub contents: HashMap<i64, Vec<PlacedBody>>,
    pub axes: (bool, bool),
    pub mirrored_nodes: Vec<i64>,
}

pub(super) fn direct_compound_component(
    state: &LocalInputs<'_>,
    scope: &Scope,
    component: &MeasuredComponent,
    bodies: &mut [NodeGeometry],
    descendants: &[FrameDescendant],
    orientation: &mut OrientationTrial,
) -> Result<DirectedComponent, Error> {
    let mut positioned = bodies.to_vec();
    let mut ids = component.node_ids.clone();
    for child in descendants {
        let owner = &bodies[child.owner];
        positioned.push(NodeGeometry {
            id: state.input.nodes
                [state.authored.nodes[state.node_slots[&child.body.id]].input_index]
                .id
                .clone(),
            x: owner.x + child.body.position.x,
            y: owner.y + child.body.position.y,
            width: child.body.width,
            height: child.body.height,
        });
        ids.push(child.body.id);
    }
    let positions: HashMap<_, _> = ids.iter().copied().zip(0..).collect();
    let mut directed_edges = Vec::new();
    let mut incident_edges = 0;
    for edge in &scope.edges {
        let authored = &state.authored.edges[state.edge_slots[&edge.id]];
        let [from, to] = [authored.from, authored.to].map(|node| state.authored.nodes[node].id);
        if let (Some(&from), Some(&to)) = (positions.get(&from), positions.get(&to))
            && (from < bodies.len() || to < bodies.len())
        {
            incident_edges += 1;
            if authored.source_arrow != authored.target_arrow {
                directed_edges.push([from, to]);
            }
        }
    }
    let (flip_x, flip_y) = directed_mirror_axes(
        &positioned,
        directed_edges.into_iter(),
        preferred_direction(&component.graph)?,
        bodies.len(),
        incident_edges,
        orientation,
    );
    if !flip_x && !flip_y {
        return Ok(DirectedComponent {
            contents: HashMap::new(),
            axes: (false, false),
            mirrored_nodes: Vec::new(),
        });
    }

    let mut reachable = vec![false; ids.len()];
    reachable[..bodies.len()].fill(true);
    let mut queued: Vec<_> = (0..bodies.len()).collect();
    let mut next = 0;
    let mut neighbors = vec![Vec::new(); ids.len()];
    for edge in &state.authored.edges {
        let [from, to] = [edge.from, edge.to].map(|node| state.authored.nodes[node].id);
        if let (Some(&from), Some(&to)) = (positions.get(&from), positions.get(&to)) {
            neighbors[from].push(to);
            neighbors[to].push(from);
        }
    }
    let mut reached_frames = HashSet::new();
    while let Some(&slot) = queued.get(next) {
        next += 1;
        let node = &state.authored.nodes[state.node_slots[&ids[slot]]];
        reached_frames.insert(node.parent);
        for &peer in &neighbors[slot] {
            if !reachable[peer] {
                reachable[peer] = true;
                queued.push(peer);
            }
        }
    }
    let ancestry: Vec<Vec<_>> = ids
        .iter()
        .map(|id| {
            std::iter::successors(
                state.authored.nodes[state.node_slots[id]].parent,
                |&parent| state.authored.nodes[parent].parent,
            )
            .collect()
        })
        .collect();
    let mut mirrored_nodes = Vec::new();
    for (index, (body, ancestors)) in positioned.iter_mut().zip(&ancestry).enumerate() {
        if !reached_frames.contains(&ancestors.first().copied()) {
            continue;
        }
        if state.trees.is_some() && index >= bodies.len() {
            mirrored_nodes.push(ids[index]);
        }
        if flip_x {
            body.x = -body.x - body.width;
        }
        if flip_y {
            body.y = -body.y - body.height;
        }
    }

    // Reposition each frame after its inner frames have themselves been
    // mirrored and repositioned. Descendants without a reachable owner
    // preserve their shape inside the frame as it moves.
    let placed = |slot, body: &NodeGeometry| PlacedBody {
        id: ids[slot],
        position: Point {
            x: body.x,
            y: body.y,
        },
        width: body.width,
        height: body.height,
    };
    let mut frames = (0..ids.len())
        .filter(|&index| {
            !state.authored.nodes[state.node_slots[&ids[index]]]
                .children
                .is_empty()
        })
        .collect::<Vec<_>>();
    frames.sort_by_key(|&slot| std::cmp::Reverse(ancestry[slot].len()));
    for index in frames {
        let slot = state.node_slots[&ids[index]];
        let inside: Vec<_> = ancestry
            .iter()
            .enumerate()
            .filter_map(|(i, parents)| parents.contains(&slot).then_some(i))
            .collect();
        let frame = placed(index, &positioned[index]);
        let mut contents = inside
            .iter()
            .map(|&i| placed(i, &positioned[i]))
            .collect::<Vec<_>>();
        position_children(state.graph, state.node_slots, &frame, &mut contents)?;
        for (i, body) in inside.into_iter().zip(contents) {
            positioned[i].x = body.position.x;
            positioned[i].y = body.position.y;
        }
    }
    bodies.clone_from_slice(&positioned[..bodies.len()]);
    let interiors = component
        .node_ids
        .iter()
        .filter_map(|id| {
            state.interiors.get(id).map(|contents| {
                (
                    *id,
                    contents
                        .iter()
                        .map(|body| {
                            let index = positions[&body.id];
                            placed(index, &positioned[index])
                        })
                        .collect(),
                )
            })
        })
        .collect();
    Ok(DirectedComponent {
        contents: interiors,
        axes: (flip_x, flip_y),
        mirrored_nodes,
    })
}

#[derive(Default)]
pub(crate) struct OrientationTrial {
    pub turn_horizontal_sources: bool,
    pub source_eligible: bool,
    pub distinct_directions: bool,
    pub direction_eligible: bool,
    pub separate_loop_corners: bool,
}

/// The ordinary pipeline takes a vertical turn locally. Horizontal turns are
/// considered separately on the selected-seed orientation trial.
pub(super) fn orient_source_interior(
    state: &LocalInputs<'_>,
    scope: &Scope,
    inherited: &[Abduction],
    herds: &Herds<'_>,
    nodes: &mut [PlacedBody],
    trial: &mut OrientationTrial,
) -> Result<(), Error> {
    let Some(frame_id) = scope.container else {
        return Ok(());
    };
    let frame = state.node_slots[&frame_id];
    let container = &state.authored.nodes[frame];
    let outer_direction = container.parent.map_or(state.authored.direction, |parent| {
        state.authored.nodes[parent].direction
    });
    let Some(direction) = outer_direction else {
        return Ok(());
    };
    if container.direction.is_some()
        || !(3..=16).contains(&nodes.len())
        || nodes.iter().any(|node| {
            !state.authored.nodes[state.node_slots[&node.id]]
                .children
                .is_empty()
                || herds.side(node.id).is_some()
                || state.trees.is_some_and(|trees| trees.is_sentinel(node.id))
        })
        || !source_boundary(state, frame_id, inherited)
    {
        return Ok(());
    }
    let full = Component {
        nodes: nodes
            .iter()
            .map(|body| state.node_slots[&body.id])
            .collect(),
        edges: scope
            .edges
            .iter()
            .map(|edge| state.edge_slots[&edge.id])
            .collect(),
    };
    let component =
        MeasuredComponent::project_scope(state.input, state.graph, &full, &full.nodes, None);
    let mut bodies = Vec::with_capacity(nodes.len());
    for (body, measured) in nodes.iter().zip(&component.graph.nodes) {
        bodies.push(NodeGeometry {
            id: measured.id.clone(),
            x: body.position.x,
            y: body.position.y,
            width: body.width,
            height: body.height,
        });
    }
    let footprint = |positions: &[NodeGeometry]| {
        let placed: Vec<_> = positions
            .iter()
            .zip(nodes.iter())
            .map(|(body, source)| PlacedBody {
                position: Point {
                    x: body.x,
                    y: body.y,
                },
                ..source.clone()
            })
            .collect();
        let fitted = fit(state.graph, state.node_slots, frame, &placed)?;
        Ok::<_, Error>([fitted.width, fitted.height])
    };
    if let Some(turned) = quarter_turn(&component, &bodies, direction, trial, footprint)? {
        for (node, body) in nodes.iter_mut().zip(turned) {
            node.position = Point {
                x: body.x,
                y: body.y,
            };
        }
    }
    Ok(())
}

fn source_boundary(state: &LocalInputs<'_>, frame: i64, inherited: &[Abduction]) -> bool {
    let graph = state.authored;
    let node = &graph.nodes[state.node_slots[&frame]];
    let projected: HashMap<_, _> = inherited.iter().map(|edge| (edge.id, edge)).collect();
    let original = node
        .incident_edges
        .iter()
        .copied()
        .filter(|&index| !projected.contains_key(&graph.edges[index].id));
    let mut boundary = original
        .map(|index| {
            let edge = &graph.edges[index];
            (edge, graph.nodes[edge.from].id, graph.nodes[edge.to].id)
        })
        .collect::<Vec<_>>();
    boundary.extend(inherited.iter().filter_map(|abduction| {
        let (from, to) = (abduction.current_from?, abduction.current_to?);
        (from == frame || to == frame).then_some((
            &graph.edges[state.edge_slots[&abduction.id]],
            from,
            to,
        ))
    }));
    if boundary.len() < 3 {
        return false;
    }
    let mut targets = HashSet::new();
    for (edge, from, to) in boundary {
        if edge.source_arrow == edge.target_arrow || from != frame || to == frame {
            return false;
        }
        targets.insert(to);
    }
    targets.len() >= 2
}

fn quarter_turn(
    component: &MeasuredComponent,
    bodies: &[NodeGeometry],
    direction: Direction,
    orientation: &mut OrientationTrial,
    footprint: impl Fn(&[NodeGeometry]) -> Result<[f64; 2], Error>,
) -> Result<Option<Vec<NodeGeometry>>, Error> {
    let mut seen = HashSet::new();
    let flows = component
        .graph
        .edges
        .iter()
        .zip(&component.edge_owners)
        .filter_map(|(edge, &[from, to])| {
            (edge.target_arrow != edge.source_arrow && from != to && seen.insert([from, to]))
                .then_some([from, to])
        })
        .collect::<Vec<_>>();
    const MAX_GRAPH_SIZE: f64 = 30_000.0;
    let horizontal = matches!(direction, Direction::Left | Direction::Right);
    let negative = matches!(direction, Direction::Top | Direction::Left);
    let before = flow(&flows, bodies);
    let (across, along, transverse, forward) = if horizontal {
        (before.along, before.across, before.y, before.x)
    } else {
        (before.across, before.along, before.x, before.y)
    };
    if across <= along + 1e-9 || transverse.abs() <= 1e-9 {
        return Ok(None);
    }
    if horizontal && !orientation.turn_horizontal_sources {
        orientation.source_eligible = true;
        return Ok(None);
    }
    let turn = if ((transverse < 0.0) == negative) != horizontal {
        1.0
    } else {
        -1.0
    };
    let mut trial: Vec<_> = bodies
        .iter()
        .map(|body| {
            let x = body.x + body.width / 2.0;
            let y = body.y + body.height / 2.0;
            NodeGeometry {
                x: (-turn * y - body.width / 2.0).round(),
                y: (turn * x - body.height / 2.0).round(),
                ..body.clone()
            }
        })
        .collect();
    if !clear_rotated_scope(
        &component.graph,
        bodies,
        &mut trial,
        component.order().entities,
    )? {
        return Ok(None);
    }
    let [width_before, height_before] = footprint(bodies)?;
    let [width, height] = footprint(&trial)?;
    let sign = if negative { -1.0 } else { 1.0 };
    let after = flow(&flows, &trial);
    let after_forward = if horizontal { after.x } else { after.y };
    let accepted = width >= 0.0
        && height >= 0.0
        && width <= MAX_GRAPH_SIZE
        && height <= MAX_GRAPH_SIZE
        && width * height <= 2.0 * width_before * height_before
        && sign * after_forward > sign * forward + 1e-9;
    orientation.source_eligible |= horizontal && accepted;
    Ok(accepted.then_some(trial))
}

#[derive(Default)]
struct Flow {
    x: f64,
    y: f64,
    across: f64,
    along: f64,
}

fn flow(edges: &[[usize; 2]], bodies: &[NodeGeometry]) -> Flow {
    let mut result = Flow::default();
    for &[from, to] in edges {
        let a = &bodies[from];
        let b = &bodies[to];
        let dx = (b.x + b.width / 2.0) - (a.x + a.width / 2.0);
        let dy = (b.y + b.height / 2.0) - (a.y + a.height / 2.0);
        let length = dx.abs() + dy.abs();
        if length > 0.0 {
            result.x += dx / length;
            result.y += dy / length;
            result.across += dx.abs() / length;
            result.along += dy.abs() / length;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_graph::{LayoutGraph, tree_preprocess::TreePreprocess};
    use crate::{Edge, Graph, Node};

    fn turn_fixture(direction: &str, reverse: bool, source_arrows: bool) -> Vec<PlacedBody> {
        let node = |id: &str, parent_id: Option<&str>, is_group| Node {
            id: id.to_owned(),
            parent_id: parent_id.map(str::to_owned),
            direction: None,
            is_group,
            shape: "rect".to_owned(),
            width: if is_group { 0.0 } else { 100.0 },
            height: if is_group { 0.0 } else { 60.0 },
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        let edge = |from: &str, to: &str, source_arrow| Edge {
            id: format!("{from}-{to}"),
            source: from.to_owned(),
            target: to.to_owned(),
            source_arrow,
            target_arrow: !source_arrow,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        let input = Graph {
            direction: Some(direction.to_owned()),
            nodes: [
                node("source", None, true),
                node("a", Some("source"), false),
                node("b", Some("source"), false),
                node("c", Some("source"), false),
                node("d", None, false),
                node("e", None, false),
                node("f", None, false),
            ]
            .into(),
            edges: [edge("a", "b", reverse), edge("b", "c", reverse)]
                .into_iter()
                .chain(["d", "e", "f"].map(|target| {
                    if source_arrows {
                        edge(target, "source", true)
                    } else {
                        edge("source", target, false)
                    }
                }))
                .collect(),
        };
        let graph = LayoutGraph::translate(&input).unwrap();
        let node_slots = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id, i))
            .collect();
        let edge_slots = graph
            .edges
            .iter()
            .enumerate()
            .map(|(i, edge)| (edge.id, i))
            .collect();
        let hierarchy = graph.hierarchy_for(&TreePreprocess::from_authored(&graph));
        let scope = hierarchy
            .scopes
            .iter()
            .find(|scope| scope.container.is_some())
            .unwrap();
        let state = LocalInputs {
            input: &input,
            graph: &graph,
            authored: &graph,
            node_slots: &node_slots,
            edge_slots: &edge_slots,
            interiors: &HashMap::new(),
            common_uncles: &vec![None; graph.nodes.len()],
            clusters: Default::default(),
            trees: None,
        };
        let herds = Herds::new(&graph, &node_slots, &[]).unwrap();
        let mut nodes = [0.0, 400.0, 800.0]
            .into_iter()
            .zip(&scope.nodes)
            .map(|(x, id)| PlacedBody {
                id: *id,
                position: Point { x, y: 0.0 },
                width: 100.0,
                height: 60.0,
            })
            .collect::<Vec<_>>();
        orient_source_interior(
            &state,
            scope,
            &[],
            &herds,
            &mut nodes,
            &mut OrientationTrial::default(),
        )
        .unwrap();
        nodes
    }

    #[test]
    fn container_orientation_follows_surrounding_flow() {
        for direction in ["TB", "BT"] {
            for reverse in [false, true] {
                let bodies = turn_fixture(direction, reverse, false);
                let sign = if (direction == "TB") != reverse {
                    1.0
                } else {
                    -1.0
                };
                assert!(
                    bodies
                        .windows(2)
                        .all(|pair| sign * (pair[1].position.y - pair[0].position.y) > 0.0)
                );
                assert!(
                    bodies
                        .iter()
                        .all(|body| (body.width, body.height) == (100.0, 60.0))
                );
            }
        }
    }

    #[test]
    fn container_orientation_counts_semantic_boundary_arrows() {
        let bodies = turn_fixture("TB", false, true);
        assert!(bodies[1].position.y > bodies[0].position.y);
    }
}
