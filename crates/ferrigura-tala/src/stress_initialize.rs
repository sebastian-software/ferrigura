// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde:
// d2layouts/d2talalayout/internal/placement/stress_initialize.go.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::f64::consts::PI;

use crate::initialize::{Cell, Neighbor, placement_adjacency};
use crate::{Error, Graph, Point};

const MIN_NODES: usize = 4;
const MAX_NODES: usize = 64;
const MAX_EDGES: usize = 256;
const SWEEPS: u32 = 48;
const START_LEARNING_RATE: f64 = 0.7;
const END_LEARNING_RATE: f64 = 0.02;

/// Returns the starting grid positions for one unpinned placement subgraph.
///
/// The even-seed pipeline uses this stage before its ordinary optimization.
/// The points follow the supplied node order. Disconnected and out-of-size
/// inputs return `Ok(None)` and use the ordinary initializer upstream.
///
/// # Errors
/// Returns an error for duplicate node IDs or edge endpoints outside the
/// supplied placement subgraph.
pub fn initialize_by_graph_distance(graph: &Graph) -> Result<Option<Vec<Point>>, Error> {
    if !distance_eligible(graph.nodes.len(), graph.edges.len()) {
        return Ok(None);
    }
    let adjacency = placement_adjacency(graph)?;
    Ok(
        distance_positions(&adjacency, graph.edges.len(), &|| false)?
            .map(|positions| positions.into_iter().map(position_point).collect()),
    )
}

/// Node positions and pins at the entry to the graph-distance initializer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceNodePosition {
    pub top_left: Option<Point>,
    pub fixed_top_left: Option<Point>,
}

/// Applies starting positions only after the complete placement succeeds.
/// # Errors
/// Returns an error for cancelled requests or inconsistent or invalid input.
pub fn initialize_positioned_by_graph_distance(
    graph: &Graph,
    positions: &mut [DistanceNodePosition],
    cancelled: impl Fn() -> bool,
) -> Result<bool, Error> {
    check_cancellation(&cancelled)?;
    if positions.len() != graph.nodes.len() {
        return Err(Error::InvalidGraph);
    }
    if !distance_eligible(graph.nodes.len(), graph.edges.len())
        || positions.iter().any(|node| node.fixed_top_left.is_some())
    {
        return Ok(false);
    }
    let adjacency = placement_adjacency(graph)?;
    let Some(starting_positions) = distance_positions(&adjacency, graph.edges.len(), &cancelled)?
    else {
        return Ok(false);
    };
    for (node, starting_position) in positions.iter_mut().zip(starting_positions) {
        node.top_left = Some(position_point(starting_position));
    }
    Ok(true)
}

fn position_point((x, y): Cell) -> Point {
    Point {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn distance_eligible(node_count: usize, edge_count: usize) -> bool {
    (MIN_NODES..=MAX_NODES).contains(&node_count) && edge_count <= MAX_EDGES
}

pub(crate) fn distance_positions(
    adjacency: &[Vec<Neighbor>],
    edge_count: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Vec<Cell>>, Error> {
    let count = adjacency.len();
    if !distance_eligible(count, edge_count) {
        return Ok(None);
    }

    let mut distances = vec![vec![f64::INFINITY; count]; count];
    for (index, row) in distances.iter_mut().enumerate() {
        row[index] = 0.0;
        for edge in &adjacency[index] {
            if edge.node != index {
                row[edge.node] = 1.0;
            }
        }
    }

    // Connectedness is measured using authored edges, regardless of direction.
    for via in 0..count {
        check_cancellation(cancelled)?;
        for from in 0..count {
            for to in 0..count {
                distances[from][to] =
                    distances[from][to].min(distances[from][via] + distances[via][to]);
            }
        }
    }
    if distances
        .iter()
        .flatten()
        .any(|distance| distance.is_infinite())
    {
        return Ok(None);
    }

    let count_integer = u32::try_from(count).expect("subgraph size is bounded");
    let count_f64 = f64::from(count_integer);
    let ring_radius = count_f64.sqrt();
    let mut points: Vec<_> = (0..count_integer)
        .map(|index| {
            let angle = 2.0 * PI * f64::from(index) / count_f64;
            Point {
                x: ring_radius * angle.cos(),
                y: ring_radius * angle.sin(),
            }
        })
        .collect();

    // Minimize squared relative error between Euclidean and graph distances
    // with rotated pair order, keeping the layout RNG untouched.
    for sweep in 0..SWEEPS {
        check_cancellation(cancelled)?;
        let progress = f64::from(sweep) / f64::from(SWEEPS - 1);
        let rate = START_LEARNING_RATE * (END_LEARNING_RATE / START_LEARNING_RATE).powf(progress);
        for first in 0..count {
            let i = (first + sweep as usize) % count;
            for second in first + 1..count {
                let j = (second + sweep as usize) % count;
                let mut dx = points[i].x - points[j].x;
                let mut dy = points[i].y - points[j].y;
                let mut length = dx.hypot(dy);
                if length < 1e-9 {
                    dx = 1e-6;
                    dy = 1e-6;
                    length = std::f64::consts::SQRT_2 * 1e-6;
                }
                let distance = distances[i][j];
                let weight = (rate / (distance * distance)).min(1.0);
                let amount = 0.5 * weight * (length - distance) / length;
                let move_x = dx * amount;
                let move_y = dy * amount;
                points[i].x -= move_x;
                points[i].y -= move_y;
                points[j].x += move_x;
                points[j].y += move_y;
            }
        }
    }

    let mut order: Vec<_> = (0..count).collect();
    order.sort_by_key(|&index| Reverse(adjacency[index].len()));
    let mut occupied = HashSet::with_capacity(count);
    let mut cells = vec![(0, 0); count];
    let max_radius = i32::try_from(count).expect("subgraph size is bounded");
    for index in order {
        check_cancellation(cancelled)?;
        let point = points[index];
        let target_x = point.x * 2.0 + count_f64;
        let target_y = point.y * 2.0 + count_f64;
        let cell = nearest_cell(target_x, target_y, &occupied, max_radius);
        occupied.insert(cell);
        cells[index] = cell;
    }
    check_cancellation(cancelled)?;
    Ok(Some(cells))
}

fn check_cancellation(cancelled: &dyn Fn() -> bool) -> Result<(), Error> {
    if cancelled() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn nearest_cell(
    target_x: f64,
    target_y: f64,
    occupied: &HashSet<(i32, i32)>,
    max_radius: i32,
) -> (i32, i32) {
    let cx = target_x.round() as i32;
    let cy = target_y.round() as i32;
    let mut best = (cx, cy);
    let mut cost = f64::INFINITY;
    for radius in 0..=max_radius {
        let left = cx - radius;
        let right = cx + radius;
        let top = cy - radius;
        let bottom = cy + radius;
        for x in left..=right {
            for y in top..=bottom {
                if (x != left && x != right && y != top && y != bottom)
                    || occupied.contains(&(x, y))
                {
                    continue;
                }
                let distance =
                    (f64::from(x) - target_x).powi(2) + (f64::from(y) - target_y).powi(2);
                if distance < cost {
                    best = (x, y);
                    cost = distance;
                }
            }
        }
        if cost.is_finite() {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use crate::{Edge, Node};

    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        count: usize,
        edges: Vec<(usize, usize)>,
        expected: Option<Vec<[f64; 2]>>,
    }

    fn measured_graph(count: usize, edges: impl IntoIterator<Item = (usize, usize)>) -> Graph {
        Graph {
            direction: None,
            nodes: (0..count)
                .map(|index| Node {
                    id: index.to_string(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "squareRect".into(),
                    width: 100.0,
                    height: 50.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: edges
                .into_iter()
                .enumerate()
                .map(|(index, (from, to))| Edge {
                    id: index.to_string(),
                    source: from.to_string(),
                    target: to.to_string(),
                    source_arrow: false,
                    target_arrow: false,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
        }
    }

    fn path(count: usize) -> impl Iterator<Item = (usize, usize)> {
        (1..count).map(|index| (index - 1, index))
    }

    #[test]
    fn matches_the_pinned_go_grid_and_fallback_cases() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("stress_initialize/positions.json")).unwrap();
        for case in cases {
            let graph = measured_graph(case.count, case.edges);
            let actual = initialize_by_graph_distance(&graph)
                .unwrap()
                .map(|points| points.into_iter().map(|p| [p.x, p.y]).collect());
            assert_eq!(actual, case.expected, "{}", case.name);
        }
    }

    #[test]
    fn graph_distance_initialization() {
        const EXPECTED: [Cell; 12] = [
            (18, 16),
            (16, 17),
            (14, 17),
            (12, 17),
            (10, 16),
            (9, 14),
            (8, 12),
            (8, 10),
            (9, 8),
            (11, 6),
            (13, 6),
            (15, 6),
        ];
        let graph = measured_graph(12, path(12));
        let mut positions = [DistanceNodePosition {
            top_left: None,
            fixed_top_left: None,
        }; 12];
        assert!(initialize_positioned_by_graph_distance(&graph, &mut positions, || false).unwrap());
        let points = positions.map(|node| node.top_left.unwrap());
        assert_eq!(points, EXPECTED.map(position_point));
        assert!(
            points
                .iter()
                .all(|p| p.x.fract() == 0.0 && p.y.fract() == 0.0)
        );
        assert_eq!(
            points
                .into_iter()
                .map(|p| (p.x.to_bits(), p.y.to_bits()))
                .collect::<HashSet<_>>()
                .len(),
            points.len()
        );
        assert!(
            graph
                .nodes
                .iter()
                .all(|node| node.width == 100.0 && node.height == 50.0)
        );
        let distance =
            |end: usize| (points[0].x - points[end].x).hypot(points[0].y - points[end].y);
        assert!(distance(11) >= 2.0 * distance(1));
        let prior = positions;
        assert!(initialize_positioned_by_graph_distance(&graph, &mut positions, || false).unwrap());
        assert_eq!(positions, prior);

        let cells = |seed| {
            crate::initialize::initialize_for_seed(&graph, &[], seed, &[])
                .unwrap()
                .nodes
                .into_iter()
                .map(|node| (node.x, node.y))
                .collect::<Vec<_>>()
        };
        assert_eq!(cells(2), EXPECTED);
        assert_eq!(
            cells(1),
            (1..=12).rev().map(|x| (x, 12)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn graph_distance_fallback_and_cancellation_preserve_prior_positions() {
        for (name, count, connected, pinned, poll) in [
            ("fixed", 8, true, true, None),
            ("disconnected", 8, false, false, None),
            ("large", 65, true, false, None),
            ("cancelled before work", 8, true, false, Some(1)),
            ("cancelled during relaxation", 8, true, false, Some(10)),
            ("cancelled before publishing", 8, true, false, Some(66)),
        ] {
            let edges = path(count).take(if connected { count - 1 } else { 0 });
            let graph = measured_graph(count, edges);
            let mut positions: Vec<_> = (0..u32::try_from(count).unwrap())
                .map(|index| DistanceNodePosition {
                    top_left: Some(Point {
                        x: f64::from(index),
                        y: 17.0,
                    }),
                    fixed_top_left: None,
                })
                .collect();
            if pinned {
                positions[2].fixed_top_left = Some(Point { x: 20.0, y: 30.0 });
            }
            let prior = positions.clone();
            let polls = std::cell::Cell::new(0);
            let cancelled = || {
                polls.set(polls.get() + 1);
                Some(polls.get()) == poll
            };
            let expected = if poll.is_some() {
                Err(Error::Cancelled)
            } else {
                Ok(false)
            };
            assert_eq!(
                initialize_positioned_by_graph_distance(&graph, &mut positions, cancelled),
                expected,
                "{name}"
            );
            assert_eq!(positions, prior, "{name}");
        }
    }
}
