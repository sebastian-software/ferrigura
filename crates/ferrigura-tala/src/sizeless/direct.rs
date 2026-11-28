// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/direct.go and
// internal/layoutgraph/node.go.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::sized_candidates::optimize_sized_with_loop_corners;
use super::sized_cost::{Bounds, opposite};
use super::transition::loop_reservations;
use super::{PlacementOrder, preferred_direction};
use crate::layout_graph::OrientationTrial;
use crate::{Error, Graph, MAX_EDGES, MAX_NODES, NodeGeometry, valid_dimension};

const RIGHT: i32 = 2;
const BOTTOM: i32 = 4;
const LEFT: i32 = -2;
const TOP: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Vote {
    direction: i32,
    count: usize,
}

/// Places a single unfixed, prepared rectangular component and anchors the
/// body's bounding box at the packing origin.
///
/// # Errors
/// Returns an error for unsupported topology, invalid geometry or exhausted placement work.
pub fn place_flat_component(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<Vec<NodeGeometry>, Error> {
    place_flat_component_for_trial(graph, seed, order, &mut OrientationTrial::default())
}

pub(crate) fn place_flat_component_for_trial(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    orientation: &mut OrientationTrial,
) -> Result<Vec<NodeGeometry>, Error> {
    let bodies = place_flat_subgraph_for_trial(graph, seed, order, orientation)?;
    let mut components = [bodies];
    crate::placement::combine_flat_components_with_loop_corners(
        graph,
        &mut components,
        orientation.separate_loop_corners,
    )?;
    let [placed] = components;
    Ok(placed)
}

/// Places and directs one component in its local optimization coordinates.
///
/// # Errors
/// Returns an error for unsupported topology, invalid geometry or exhausted placement work.
pub fn place_flat_subgraph(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
) -> Result<Vec<NodeGeometry>, Error> {
    place_flat_subgraph_for_trial(graph, seed, order, &mut OrientationTrial::default())
}

pub(crate) fn place_flat_subgraph_for_trial(
    graph: &Graph,
    seed: i64,
    order: PlacementOrder<'_>,
    orientation: &mut OrientationTrial,
) -> Result<Vec<NodeGeometry>, Error> {
    let mut bodies =
        optimize_sized_with_loop_corners(graph, seed, order, orientation.separate_loop_corners)?;
    direct_flat_component_for_trial(graph, &mut bodies, orientation)?;
    Ok(bodies)
}

/// Mirrors a placed flat component toward its prevailing
/// directed-edge orientations. Both axes reflect about the origin.
///
/// # Errors
/// Returns an error for unsupported topology or invalid placement geometry.
pub fn direct_flat_component(graph: &Graph, bodies: &mut [NodeGeometry]) -> Result<(), Error> {
    direct_flat_component_for_trial(graph, bodies, &mut OrientationTrial::default())?;
    Ok(())
}

pub(crate) fn direct_flat_component_for_trial(
    graph: &Graph,
    bodies: &mut [NodeGeometry],
    orientation: &mut OrientationTrial,
) -> Result<(bool, bool), Error> {
    if bodies.len() > MAX_NODES || graph.edges.len() > MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if graph.nodes.iter().any(|node| {
        node.parent_id.is_some()
            || node.is_group
            || crate::layout_graph::Shape::parse(node).is_err()
    }) {
        return Err(Error::UnsupportedGraph);
    }
    if graph.nodes.len() != bodies.len()
        || bodies.iter().any(|body| {
            !body.x.is_finite()
                || !body.y.is_finite()
                || !valid_dimension(body.width)
                || !valid_dimension(body.height)
        })
    {
        return Err(Error::InvalidGraph);
    }
    let positions: HashMap<_, _> = bodies
        .iter()
        .enumerate()
        .map(|(index, body)| (body.id.as_str(), index))
        .collect();
    if positions.len() != bodies.len()
        || graph
            .nodes
            .iter()
            .any(|node| !positions.contains_key(node.id.as_str()))
    {
        return Err(Error::InvalidGraph);
    }
    let mut directed = Vec::new();
    for edge in &graph.edges {
        if edge.source_arrow == edge.target_arrow {
            continue;
        }
        let &source = positions
            .get(edge.source.as_str())
            .ok_or(Error::InvalidGraph)?;
        let &target = positions
            .get(edge.target.as_str())
            .ok_or(Error::InvalidGraph)?;
        directed.push(if edge.source_arrow {
            [target, source]
        } else {
            [source, target]
        });
    }
    let (mirror_x, mirror_y) = directed_mirror_axes(
        bodies,
        directed.into_iter(),
        preferred_direction(graph)?,
        bodies.len(),
        graph.edges.len(),
        orientation,
    );
    let loop_reserves = loop_reservations(graph, bodies, orientation.separate_loop_corners);
    for (body, reserve) in bodies.iter_mut().zip(loop_reserves) {
        if mirror_x {
            body.x = -body.x - body.width + reserve.left - reserve.right;
        }
        if mirror_y {
            body.y = -body.y - body.height + reserve.top - reserve.bottom;
        }
    }
    Ok((mirror_x, mirror_y))
}

pub(crate) fn directed_mirror_axes(
    bodies: &[NodeGeometry],
    directed: impl Iterator<Item = [usize; 2]> + Clone,
    preferred: Option<i32>,
    direct_node_count: usize,
    incident_edge_count: usize,
    orientation: &mut OrientationTrial,
) -> (bool, bool) {
    let empty = [RIGHT, BOTTOM, LEFT, TOP].map(|direction| Vote {
        direction,
        count: 0,
    });
    let direction_for = |[from, to]: [usize; 2]| {
        Bounds::from(&bodies[from])
            .direction_relative_to(Bounds::from(&bodies[to]))
            .map(opposite)
    };
    let mut counts = empty;
    for direction in directed.clone().filter_map(direction_for) {
        record_direction(&mut counts, direction);
    }
    let ordinary = mirror_axes(counts, preferred);
    let Some(preferred) = preferred else {
        return ordinary;
    };
    let horizontal = preferred.abs() == RIGHT;
    let [right, down, left, up] = counts.map(|vote| vote.count);
    let opposed = if horizontal {
        right > 0 && left > 0
    } else {
        down > 0 && up > 0
    };
    if opposed
        && incident_edge_count >= direct_node_count
        && (orientation.distinct_directions || !orientation.direction_eligible)
    {
        let mut distinct = empty;
        let mut seen = HashSet::new();
        for direction in directed
            .filter(|pair| seen.insert(*pair))
            .filter_map(direction_for)
        {
            record_direction(&mut distinct, direction);
        }
        let alternative = mirror_axes(distinct, Some(preferred));
        let changes_axis = if horizontal {
            alternative.0 != ordinary.0
        } else {
            alternative.1 != ordinary.1
        };
        if changes_axis {
            orientation.direction_eligible = true;
            if orientation.distinct_directions {
                return alternative;
            }
        }
    }
    ordinary
}

fn record_direction([right, bottom, left, top]: &mut [Vote; 4], direction: i32) {
    match direction {
        RIGHT => right.count += 1,
        BOTTOM => bottom.count += 1,
        LEFT => left.count += 1,
        TOP => top.count += 1,
        -1 => {
            top.count += 1;
            left.count += 1;
        }
        1 => {
            top.count += 1;
            right.count += 1;
        }
        3 => {
            bottom.count += 1;
            right.count += 1;
        }
        -3 => {
            bottom.count += 1;
            left.count += 1;
        }
        _ => unreachable!("only compass directions are recorded"),
    }
}

fn compare_votes(a: Vote, b: Vote, preferred: Option<i32>) -> Ordering {
    b.count
        .cmp(&a.count)
        .then_with(|| (Some(b.direction) == preferred).cmp(&(Some(a.direction) == preferred)))
}

fn mirror_axes(mut votes: [Vote; 4], preferred: Option<i32>) -> (bool, bool) {
    votes.sort_by(|a, b| compare_votes(*a, *b, preferred));
    let [primary, second, third, last] = votes;
    let secondary = if second.direction == opposite(primary.direction) {
        third
    } else {
        second
    };
    let horizontal = |angle: i32| angle.abs() == RIGHT;
    let preferred_x = preferred
        .filter(|&angle| horizontal(angle))
        .unwrap_or(RIGHT);
    let preferred_y = preferred
        .filter(|&angle| !horizontal(angle))
        .unwrap_or(BOTTOM);
    let (mut mirror_x, mut mirror_y) = (false, false);
    for vote in [
        Some(primary),
        (secondary.count > last.count).then_some(secondary),
    ]
    .into_iter()
    .flatten()
    {
        if horizontal(vote.direction) {
            mirror_x = vote.direction != preferred_x;
        } else {
            mirror_y = vote.direction != preferred_y;
        }
    }
    (mirror_x, mirror_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_count_comparison_is_reflexive_and_stable() {
        let mut votes = [LEFT, TOP, RIGHT, BOTTOM].map(|direction| Vote {
            direction,
            count: 2,
        });
        for vote in votes {
            assert_eq!(compare_votes(vote, vote, Some(RIGHT)), Ordering::Equal);
        }
        votes.sort_by(|a, b| compare_votes(*a, *b, Some(RIGHT)));
        assert_eq!(votes.map(|vote| vote.direction), [RIGHT, LEFT, TOP, BOTTOM]);
    }

    #[test]
    fn direction_transforms_follow_primary_and_secondary_votes() {
        for (preferred, counts, expected) in [
            (Some(RIGHT), [0, 0, 0, 0], (false, false)),
            (Some(RIGHT), [1, 0, 0, 0], (false, false)),
            (Some(LEFT), [1, 0, 0, 0], (true, false)),
            (Some(TOP), [0, 1, 0, 0], (false, true)),
            (Some(BOTTOM), [0, 0, 0, 1], (false, true)),
            (Some(RIGHT), [0, 0, 2, 1], (true, true)),
            (Some(RIGHT), [1, 0, 1, 1], (false, true)),
            (Some(BOTTOM), [0, 1, 1, 0], (true, false)),
            (None, [0, 1, 1, 0], (true, false)),
        ] {
            let votes = std::array::from_fn(|index| Vote {
                direction: [RIGHT, BOTTOM, LEFT, TOP][index],
                count: counts[index],
            });
            assert_eq!(mirror_axes(votes, preferred), expected);
        }
    }
}
