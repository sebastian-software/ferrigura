// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from pinned D2 TALA: internal/placement/{compaction,node_placement}.go
// and internal/layoutgraph/{node,geometry_policy}.go.

use std::collections::HashMap;

use super::{PhaseState, compaction::Axis, order_ranks, ordered_nears, run_with_nears};
use crate::geometry::Box;
use crate::layout_graph::geometry::LoopExtents;
use crate::layout_graph::geometry::NODE_GAP;
use crate::layout_graph::{Arrangement, source_views::SourceNodeSpacing};
use crate::routing::loops_by_host;
use crate::{Error, Graph, NodeGeometry, Point, valid_dimension};

const CONNECTED_NODE_GAP: f64 = 60.0;
const EDGE_LABEL_PADDING: f64 = 10.0;
const TRANSITION_FACTOR: f64 = 3.0;

/// Initializes the sized optimizer's rectangular bodies on the grid.
/// The transition inflates each axis of the preceding sizeless solution.
///
/// # Errors
/// Returns an error for unsupported component topology or invalid measurements.
pub fn transition_to_sized(
    graph: &Graph,
    seed: i64,
    entity_order: &[usize],
) -> Result<Vec<NodeGeometry>, Error> {
    let state = prepared_transition(graph, seed, entity_order)?;
    Ok(state.nodes)
}

/// Converts a local compound grid to the sized lattice using its assigned nears.
/// # Errors
/// Rejects malformed nearby-node indices, unsupported topology, or exhausted work.
pub fn transition_with_nears(
    graph: &Graph,
    seed: i64,
    entity_order: &[usize],
    nears: &[Vec<usize>],
) -> Result<Vec<NodeGeometry>, Error> {
    let ranks = order_ranks(graph.nodes.len(), entity_order)?;
    let nears = ordered_nears(nears, &ranks)?;
    Ok(prepare_transition(graph, seed, ranks, &nears, &[], &[], false)?.nodes)
}

pub(super) struct Transition {
    pub(super) nodes: Vec<NodeGeometry>,
    pub(super) ranks: Vec<usize>,
    pub(super) gaps: Vec<Vec<Spacing>>,
    pub(super) loops: Vec<LoopExtents>,
    pub(super) phase: PhaseState,
}

pub(super) fn prepared_transition(
    graph: &Graph,
    seed: i64,
    entity_order: &[usize],
) -> Result<Transition, Error> {
    let ranks = order_ranks(graph.nodes.len(), entity_order)?;
    prepare_transition(graph, seed, ranks, &[], &[], &[], false)
}

pub(super) fn prepare_transition(
    graph: &Graph,
    seed: i64,
    ranks: Vec<usize>,
    nears: &[Vec<usize>],
    common_uncles: &[Vec<usize>],
    vessels: &[Option<Arrangement>],
    separate_loop_corners: bool,
) -> Result<Transition, Error> {
    let phase = run_with_nears(graph, seed, false, &ranks, nears, common_uncles, vessels)?;
    transition_with_phase(graph, ranks, phase, separate_loop_corners)
}

pub(super) fn transition_with_phase(
    graph: &Graph,
    ranks: Vec<usize>,
    phase: PhaseState,
    separate_loop_corners: bool,
) -> Result<Transition, Error> {
    let mut transition = initial_transition(graph, ranks, phase, separate_loop_corners)?;
    let cell = transition.phase.grid.cell_size;
    for axis in [Axis::Horizontal, Axis::Vertical] {
        transition_axis(
            &mut transition.nodes,
            &transition.gaps,
            axis,
            cell,
            &transition.ranks,
        );
    }
    for node in &mut transition.nodes {
        for coordinate in [&mut node.x, &mut node.y] {
            if *coordinate % cell != 0.0 {
                *coordinate = (*coordinate / cell).floor() * cell;
            }
        }
    }
    Ok(transition)
}

pub(super) fn initial_transition(
    graph: &Graph,
    ranks: Vec<usize>,
    phase: PhaseState,
    separate_loop_corners: bool,
) -> Result<Transition, Error> {
    initial_transition_with_incidence(graph, ranks, phase, separate_loop_corners, None)
}

pub(super) fn initial_transition_with_incidence(
    graph: &Graph,
    ranks: Vec<usize>,
    phase: PhaseState,
    separate_loop_corners: bool,
    incidence: Option<&[Vec<SourceAdjacentGap>]>,
) -> Result<Transition, Error> {
    let nodes = graph
        .nodes
        .iter()
        .zip(&phase.grid.nodes)
        .map(|(node, location)| NodeGeometry {
            id: node.id.clone(),
            x: f64::from(location.x),
            y: f64::from(location.y),
            width: node.width,
            height: node.height,
        })
        .collect::<Vec<_>>();
    let loops = loop_reservations(graph, &nodes, separate_loop_corners);
    let gaps = edge_gaps_with_incidence(graph, &loops, incidence)?;
    Ok(Transition {
        nodes,
        gaps,
        loops,
        phase,
        ranks,
    })
}

pub(crate) struct SourceAdjacentGap {
    pub(crate) node: usize,
    pub(crate) minimum: [f64; 2],
}

#[derive(Clone, Copy, Default)]
pub(super) struct Spacing {
    pub(super) edge_count: usize,
    pub(super) minimum: [f64; 2],
    loops: [LoopExtents; 2],
}

impl Spacing {
    fn include_edge(&mut self, minimum: [f64; 2]) {
        self.edge_count += 1;
        for (stored, size) in self.minimum.iter_mut().zip(minimum) {
            *stored = stored.max(size);
        }
    }

    fn gap(self) -> [f64; 2] {
        if self.edge_count == 0 {
            return [NODE_GAP; 2];
        }
        self.minimum.map(|size| size.max(CONNECTED_NODE_GAP))
    }

    fn at(self, first: &NodeGeometry, point: Point, second: &NodeGeometry) -> f64 {
        let gap = oriented_gap(
            point.x,
            point.y,
            first.width,
            first.height,
            second,
            self.gap(),
        );
        let [a, b] = self.loops;
        gap.max(NODE_GAP + a.clearance(b, first, point, second))
    }
}

pub(super) fn loop_reservations(
    graph: &Graph,
    nodes: &[NodeGeometry],
    separate_loop_corners: bool,
) -> Vec<LoopExtents> {
    let loops = loops_by_host(graph);
    nodes
        .iter()
        .map(|body| {
            loops
                .get(body.id.as_str())
                .map_or_else(LoopExtents::default, |group| {
                    group.extents_with_corners(body, separate_loop_corners)
                })
        })
        .collect()
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn edge_gaps(
    graph: &Graph,
    loop_reserves: &[LoopExtents],
) -> Result<Vec<Vec<Spacing>>, Error> {
    edge_gaps_with_incidence(graph, loop_reserves, None)
}

fn edge_gaps_with_incidence(
    graph: &Graph,
    loop_reserves: &[LoopExtents],
    incidence: Option<&[Vec<SourceAdjacentGap>]>,
) -> Result<Vec<Vec<Spacing>>, Error> {
    let size = graph.nodes.len();
    let mut gaps = vec![vec![Spacing::default(); size]; size];
    for (a, &reserve_a) in loop_reserves.iter().enumerate() {
        for (b, &reserve_b) in loop_reserves.iter().enumerate() {
            gaps[a][b].loops = [reserve_a, reserve_b];
        }
    }
    if let Some(incidence) = incidence {
        if incidence.len() != size {
            return Err(Error::InvalidGraph);
        }
        for (gaps, row) in gaps.iter_mut().zip(incidence) {
            for neighbor in row {
                gaps.get_mut(neighbor.node)
                    .ok_or(Error::InvalidGraph)?
                    .include_edge(neighbor.minimum);
            }
        }
        return Ok(gaps);
    }

    let indices: HashMap<_, _> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.as_str(), index))
        .collect();
    for edge in &graph.edges {
        if !valid_dimension(edge.label_width) || !valid_dimension(edge.label_height) {
            return Err(Error::InvalidGraph);
        }
        let source = *indices
            .get(edge.source.as_str())
            .ok_or(Error::InvalidGraph)?;
        let target = *indices
            .get(edge.target.as_str())
            .ok_or(Error::InvalidGraph)?;
        let mut spacing = gaps[source][target];
        let minimum =
            [edge.label_width, edge.label_height].map(|size| size.ceil() + EDGE_LABEL_PADDING);
        spacing.include_edge(minimum);
        gaps[source][target] = spacing;
        spacing.loops.reverse();
        gaps[target][source] = spacing;
    }
    Ok(gaps)
}

/// Inflates a rotated, already sized leaf scope on the source engine's
/// unit grid. The trial keeps the original transaction's overlap exemptions.
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) fn clear_rotated_scope(
    graph: &Graph,
    before: &[NodeGeometry],
    trial: &mut [NodeGeometry],
    entities: &[usize],
) -> Result<bool, Error> {
    use crate::layout_graph::geometry::exact_overlap;

    let ranks = order_ranks(trial.len(), entities)?;
    let gaps = edge_gaps(graph, &loop_reservations(graph, before, false))?;
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let predecessors = visibility_predecessors(trial, &gaps, axis);
        inflate_axis(
            trial,
            &gaps,
            &predecessors,
            &ranks,
            Inflation {
                axis,
                cell: 1.0,
                factor: 1.0,
                transition: true,
            },
        );
    }
    for (a, first) in trial.iter().enumerate() {
        for (b, second) in trial.iter().enumerate().skip(a + 1) {
            let spacing = gaps[a][b];
            let near = |first: &NodeGeometry, second: &NodeGeometry| {
                overlaps_at(
                    first,
                    second,
                    Point {
                        x: first.x,
                        y: first.y,
                    },
                    spacing,
                )
            };
            if near(first, second) && !near(&before[a], &before[b])
                || exact_overlap(first, second) && !exact_overlap(&before[a], &before[b])
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn transition_axis(
    nodes: &mut [NodeGeometry],
    gaps: &[Vec<Spacing>],
    axis: Axis,
    cell: f64,
    ranks: &[usize],
) {
    let predecessors = visibility_predecessors(nodes, gaps, axis);
    inflate_axis(
        nodes,
        gaps,
        &predecessors,
        ranks,
        Inflation {
            axis,
            cell,
            factor: TRANSITION_FACTOR,
            transition: true,
        },
    );
}

pub(super) struct Inflation {
    pub(super) axis: Axis,
    pub(super) cell: f64,
    pub(super) factor: f64,
    pub(super) transition: bool,
}

pub(super) fn inflate_axis(
    nodes: &mut [NodeGeometry],
    gaps: &[Vec<Spacing>],
    predecessors: &[Vec<usize>],
    ranks: &[usize],
    Inflation {
        axis,
        cell,
        factor,
        transition,
    }: Inflation,
) {
    for target in ordered_along_axis(nodes, axis, ranks) {
        let Some(anchor) = nearest_predecessor(nodes, predecessors, axis, target) else {
            continue;
        };
        let spacing = if transition {
            CONNECTED_NODE_GAP
        } else {
            oriented_body_gap(&nodes[target], &nodes[anchor], gaps[target][anchor])
        };
        let floor = compaction_floor(&nodes[anchor], axis, cell, factor, spacing);
        let coordinate = match axis {
            Axis::Horizontal => &mut nodes[target].x,
            Axis::Vertical => &mut nodes[target].y,
        };
        *coordinate = coordinate.max(floor * cell);
    }
}

pub(super) fn ordered_along_axis(
    nodes: &[NodeGeometry],
    axis: Axis,
    ranks: &[usize],
) -> Vec<usize> {
    let mut order: Vec<_> = (0..nodes.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        start(axis, &nodes[a])
            .total_cmp(&start(axis, &nodes[b]))
            .then(ranks[a].cmp(&ranks[b]))
    });
    order
}

pub(super) fn nearest_predecessor(
    nodes: &[NodeGeometry],
    predecessors: &[Vec<usize>],
    axis: Axis,
    target: usize,
) -> Option<usize> {
    predecessors[target]
        .iter()
        .copied()
        .fold(None, |best, index| {
            if best.is_none_or(|old| end(axis, &nodes[index]) > end(axis, &nodes[old])) {
                Some(index)
            } else {
                best
            }
        })
}

pub(super) fn compaction_floor(
    anchor: &NodeGeometry,
    axis: Axis,
    cell: f64,
    factor: f64,
    gap: f64,
) -> f64 {
    let mut floor = ((start(axis, anchor) + factor * length(axis, anchor)) / cell).ceil();
    while floor * cell - end(axis, anchor) <= gap {
        floor += 1.0;
    }
    floor
}

pub(super) fn oriented_body_gap(
    first: &NodeGeometry,
    second: &NodeGeometry,
    spacing: Spacing,
) -> f64 {
    spacing.at(
        first,
        Point {
            x: first.x,
            y: first.y,
        },
        second,
    )
}

// The source's candidate checks use a fixed broad-phase radius even if a
// loop's measured reserve or an edge's label requires a larger gap.
pub(super) fn within_overlap_prefilter(
    body: &NodeGeometry,
    point: Point,
    other: &NodeGeometry,
) -> bool {
    const MAX_SAFE_DELTA: f64 = 500.0;
    !(point.x > other.x + other.width + MAX_SAFE_DELTA
        || point.x + body.width + MAX_SAFE_DELTA < other.x
        || point.y > other.y + other.height + MAX_SAFE_DELTA
        || point.y + body.height + MAX_SAFE_DELTA < other.y)
}

pub(super) fn overlaps_at(
    first: &NodeGeometry,
    second: &NodeGeometry,
    point: Point,
    spacing: Spacing,
) -> bool {
    overlaps_at_with_source(first, second, point, spacing, None)
}

pub(super) fn overlaps_at_with_source(
    first: &NodeGeometry,
    second: &NodeGeometry,
    point: Point,
    spacing: Spacing,
    source: Option<[SourceNodeSpacing; 2]>,
) -> bool {
    let gap = source.map_or_else(
        || spacing.at(first, point, second),
        |source| {
            let candidate = Box {
                x: point.x,
                y: point.y,
                width: first.width,
                height: first.height,
            };
            let other = Box {
                x: second.x,
                y: second.y,
                width: second.width,
                height: second.height,
            };
            let connected = spacing.edge_count != 0;
            let minimum = if connected { spacing.minimum } else { [0.0; 2] };
            SourceNodeSpacing::candidate_gap(source, connected, minimum, candidate, other)
        },
    );
    point.x < second.x + second.width + gap
        && point.x + first.width + gap > second.x
        && point.y < second.y + second.height + gap
        && point.y + first.height + gap > second.y
}

pub(super) fn visibility_predecessors(
    nodes: &[NodeGeometry],
    gaps: &[Vec<Spacing>],
    axis: Axis,
) -> Vec<Vec<usize>> {
    let across = axis.opposite();
    let mut predecessors = vec![Vec::new(); nodes.len()];
    for (first_index, first) in nodes.iter().enumerate() {
        for (second_index, second) in nodes.iter().enumerate() {
            if start(axis, first) >= start(axis, second) {
                continue;
            }
            let gap = oriented_body_gap(first, second, gaps[first_index][second_index]);
            if start(across, first) > end(across, second) + gap
                || end(across, first) + gap < start(across, second)
            {
                continue;
            }
            let blocked = nodes.iter().enumerate().any(|(index, blocker)| {
                index != first_index
                    && index != second_index
                    && start(axis, blocker) >= end(axis, first)
                    && end(axis, blocker) <= start(axis, second)
                    && start(across, blocker) <= start(across, first).max(start(across, second))
                    && end(across, blocker) >= end(across, first).min(end(across, second))
            });
            if !blocked {
                predecessors[second_index].push(first_index);
            }
        }
    }
    predecessors
}

pub(super) fn oriented_gap(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    other: &NodeGeometry,
    [horizontal, vertical]: [f64; 2],
) -> f64 {
    let horizontal_gap = x + width < other.x || other.x + other.width < x;
    let vertical_gap = y + height < other.y || other.y + other.height < y;
    match (horizontal_gap, vertical_gap) {
        (true, false) => horizontal,
        (false, true) => vertical,
        _ => horizontal.min(vertical),
    }
}

pub(super) fn start(axis: Axis, body: &NodeGeometry) -> f64 {
    match axis {
        Axis::Horizontal => body.x,
        Axis::Vertical => body.y,
    }
}

fn length(axis: Axis, body: &NodeGeometry) -> f64 {
    match axis {
        Axis::Horizontal => body.width,
        Axis::Vertical => body.height,
    }
}

pub(super) fn end(axis: Axis, body: &NodeGeometry) -> f64 {
    start(axis, body) + length(axis, body)
}
