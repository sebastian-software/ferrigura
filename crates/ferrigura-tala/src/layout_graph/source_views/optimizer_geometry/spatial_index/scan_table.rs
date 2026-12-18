// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied.go.

use super::{GraphArena, MAX_SAFE_DELTA, Point, ViewId};
use crate::{
    geometry::Box,
    layout_graph::source_views::overlap::{Facing, NODE_GAP, Side, SourceNodeSpacing},
};

#[derive(Default)]
pub(super) struct ScanTable {
    node: usize,
    width: f64,
    height: f64,
    edge_units: u64,
    node_spacing: Option<SourceNodeSpacing>,
    connected_peers: Vec<usize>,
    entries: Vec<Entry>,
}

enum Entry {
    ScannedNode,
    Unpositioned,
    Positioned {
        node: usize,
        body: Box,
        body_right: f64,
        body_bottom: f64,
        reach_right: f64,
        reach_bottom: f64,
        uniform_gap: Option<f64>,
        known_gaps: u16,
        gaps: [i64; 9],
    },
}

pub(super) struct ScanResult {
    pub(super) overlaps: bool,
    pub(super) units: u64,
    pub(super) others: u64,
    pub(super) complete: bool,
}

impl ScanTable {
    pub(super) fn build(&mut self, arena: &GraphArena, view: ViewId, node: usize) -> bool {
        self.node = node;
        let body = &arena.ordered_graph.nodes[node];
        self.width = body.width;
        self.height = body.height;
        self.edge_units = body.incident_edges.len() as u64;
        let node_spacing = arena.source_node_spacing(node);
        self.node_spacing = Some(node_spacing);
        self.connected_peers.clear();
        let node_count = arena.ordered_graph.nodes.len();
        let edges = &arena.ordered_graph.edges;
        for &slot in &body.incident_edges {
            let Some(edge) = edges.get(slot) else {
                self.entries.clear();
                return false;
            };
            if edge.from >= node_count || edge.to >= node_count {
                self.entries.clear();
                return false;
            }
            let adjacent = if edge.from == node {
                edge.to
            } else {
                edge.from
            };
            self.connected_peers.push(adjacent);
        }
        let plain_node = node_spacing.plain;
        self.entries.clear();
        for &other in &arena.view(view).nodes {
            let entry = if other == node {
                Entry::ScannedNode
            } else {
                match arena.node_box(other) {
                    Ok(Some(body)) => {
                        let body_right = body.right();
                        let body_bottom = body.bottom();
                        let uniform_gap = (plain_node
                            && arena.is_plain_spacing(other)
                            && !self.connected_peers.contains(&other))
                        .then_some(NODE_GAP as f64);
                        Entry::Positioned {
                            node: other,
                            body,
                            body_right,
                            body_bottom,
                            reach_right: body_right + MAX_SAFE_DELTA,
                            reach_bottom: body_bottom + MAX_SAFE_DELTA,
                            uniform_gap,
                            known_gaps: 0,
                            gaps: [0; 9],
                        }
                    }
                    Ok(None) => Entry::Unpositioned,
                    Err(_) => {
                        self.entries.clear();
                        return false;
                    }
                }
            };
            self.entries.push(entry);
        }
        true
    }

    pub(super) fn scan(&mut self, arena: &GraphArena, point: Point) -> ScanResult {
        let right = point.x + self.width;
        let bottom = point.y + self.height;
        let reach_right = right + MAX_SAFE_DELTA;
        let reach_bottom = bottom + MAX_SAFE_DELTA;
        let mut result = ScanResult {
            overlaps: false,
            units: 0,
            others: 0,
            complete: true,
        };
        for entry in &mut self.entries {
            result.units += 1;
            if matches!(entry, Entry::ScannedNode) {
                continue;
            }
            result.others += 1;
            let Entry::Positioned {
                node,
                body,
                body_right,
                body_bottom,
                reach_right: other_right,
                reach_bottom: other_bottom,
                uniform_gap,
                known_gaps,
                gaps,
            } = entry
            else {
                continue;
            };
            if point.x > *other_right
                || reach_right < body.x
                || point.y > *other_bottom
                || reach_bottom < body.y
            {
                continue;
            }
            result.units += self.edge_units;
            let gap = if let Some(gap) = *uniform_gap {
                gap
            } else {
                let direction = Facing::at(point, [self.width, self.height], *body);
                let slot = gap_slot(direction);
                let bit = 1 << slot;
                if *known_gaps & bit == 0 {
                    let fallback;
                    let node_spacing = match &self.node_spacing {
                        Some(spacing) => spacing,
                        None => {
                            fallback = arena.source_node_spacing(self.node);
                            &fallback
                        }
                    };
                    let node_box = Box {
                        x: point.x,
                        y: point.y,
                        width: self.width,
                        height: self.height,
                    };
                    let Ok(gap) = arena.node_gap_counted_with(
                        self.node,
                        node_spacing,
                        node_box,
                        *node,
                        Some(*body),
                        &mut 0,
                    ) else {
                        result.complete = false;
                        return result;
                    };
                    gaps[slot] = gap;
                    *known_gaps |= bit;
                }
                gaps[slot] as f64
            };
            if point.x < *body_right + gap
                && right + gap > body.x
                && point.y < *body_bottom + gap
                && bottom + gap > body.y
            {
                result.overlaps = true;
                return result;
            }
        }
        result
    }
}

fn gap_slot(direction: Facing) -> usize {
    let horizontal = match direction.horizontal {
        Some(Side::Left) => 0,
        None => 1,
        Some(Side::Right) => 2,
        _ => unreachable!("horizontal direction"),
    };
    let vertical = match direction.vertical {
        Some(Side::Top) => 0,
        None => 1,
        Some(Side::Bottom) => 2,
        _ => unreachable!("vertical direction"),
    };
    3 * vertical + horizontal
}
