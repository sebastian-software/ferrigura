// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placement/direct.go.

use std::collections::{HashMap, HashSet};

use super::fitting::position_children;
use super::leaf::LocalInputs;
use super::{PlacedBody, Scope};
use crate::initialize::preferred_direction;
use crate::sizeless::measured::MeasuredComponent;
use crate::sizeless::{FrameDescendant, directed_mirror_axes};
use crate::{Error, NodeGeometry, Point};

pub(super) fn direct_compound_component(
    state: &LocalInputs<'_>,
    scope: &Scope,
    component: &MeasuredComponent,
    bodies: &mut [NodeGeometry],
    descendants: &[FrameDescendant],
) -> Result<HashMap<i64, Vec<PlacedBody>>, Error> {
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
    let votes = scope.edges.iter().filter_map(|edge| {
        let authored = &state.authored.edges[state.edge_slots[&edge.id]];
        let [from, to] = [authored.from, authored.to].map(|node| state.authored.nodes[node].id);
        let (&from, &to) = (positions.get(&from)?, positions.get(&to)?);
        (authored.source_arrow != authored.target_arrow
            && (from < bodies.len() || to < bodies.len()))
        .then_some([from, to])
    });
    let (flip_x, flip_y) =
        directed_mirror_axes(&positioned, votes, preferred_direction(&component.graph)?);
    if !flip_x && !flip_y {
        return Ok(HashMap::new());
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
    for (body, ancestors) in positioned.iter_mut().zip(&ancestry) {
        if !reached_frames.contains(&ancestors.first().copied()) {
            continue;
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
    Ok(interiors)
}
