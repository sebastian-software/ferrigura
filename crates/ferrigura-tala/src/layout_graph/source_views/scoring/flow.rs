// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/flow_continuity.go.

use super::prepare::{PreparedIncident, PreparedNodeScore};
use super::{GraphArena, source_mul_add};
use crate::Point;
use crate::layout_graph::geometry::{go_max, go_min};

pub(super) mod proof;

const MAX_INCIDENT: usize = 8;
const INCOMING: u8 = 1;
const OUTGOING: u8 = 2;

#[derive(Clone, Copy, Default)]
struct Ray {
    adjacent: usize,
    x: f64,
    y: f64,
    roles: u8,
}

impl GraphArena {
    pub(super) fn source_flow_continuity(
        &mut self,
        node: usize,
        prepared: &PreparedNodeScore,
    ) -> f64 {
        let state = &self.node_state[node];
        let owned = &self.ordered_graph.nodes[node];
        if state.top_left.is_none()
            || !(2..=MAX_INCIDENT).contains(&owned.incident_edges.len())
            || state.cluster.is_some()
            || state.sequence.is_some()
            || state.herd.is_some()
        {
            return 0.0;
        }
        let view = state
            .graph
            .expect("positioned source node owns a graph view");
        if self
            .containers(view)
            .get(&Some(node))
            .is_some_and(|children| !children.is_empty())
        {
            return 0.0;
        }
        let mut rays = [Ray::default(); MAX_INCIDENT];
        let mut count = 0;
        let anchor = self.flow_center(node).expect("checked source position");
        for incident in &prepared.edges {
            let Some((peer, center, role)) = self.flow_peer(node, incident) else {
                continue;
            };
            if let Some(prior) = rays[..count].iter_mut().find(|ray| ray.adjacent == peer) {
                prior.roles |= role;
                continue;
            }
            let x = center.x - anchor.x;
            let y = center.y - anchor.y;
            let length = ray_length(x, y);
            if length != 0.0 {
                rays[count] = Ray {
                    adjacent: peer,
                    x: x / length,
                    y: y / length,
                    roles: role,
                };
                count += 1;
            }
        }
        self.source_turn_cost(view) * angular_cost(&rays[..count])
    }

    fn flow_peer(&self, node: usize, incident: &PreparedIncident) -> Option<(usize, Point, u8)> {
        let edge = &self.ordered_graph.edges[incident.slot];
        let [replacement, peer] = incident.replacements;
        if self
            .sequence_edge_facts
            .get(&incident.slot)
            .is_some_and(|facts| facts.invisible)
            || edge.from == edge.to
            || self
                .edge_columns
                .get(&incident.slot)
                .is_some_and(|columns| columns.iter().any(Option::is_some))
            || edge.source_arrow == edge.target_arrow
            || replacement != node
            || self.ordered_graph.nodes[peer].parent != self.ordered_graph.nodes[node].parent
        {
            return None;
        }
        let incoming = (edge.to == node) ^ edge.source_arrow;
        Some((
            peer,
            self.flow_center(peer)?,
            if incoming { INCOMING } else { OUTGOING },
        ))
    }

    fn flow_center(&self, node: usize) -> Option<Point> {
        let position = self.node_state[node].top_left?;
        let body = &self.ordered_graph.nodes[node];
        Some(Point {
            x: source_mul_add(body.width, 0.5, position.x),
            y: source_mul_add(body.height, 0.5, position.y),
        })
    }
}

fn angular_cost(rays: &[Ray]) -> f64 {
    let mut spine = f64::INFINITY;
    let mut branch_sum = 0.0;
    let mut branches = 0;
    for (index, a) in rays.iter().enumerate() {
        for b in &rays[index + 1..] {
            let dot = go_max(-1.0, go_min(1.0, source_mul_add(a.y, b.y, a.x * b.x)));
            if (a.roles & INCOMING != 0 && b.roles & OUTGOING != 0)
                || (a.roles & OUTGOING != 0 && b.roles & INCOMING != 0)
            {
                spine = go_min(spine, 1.0 + dot);
            }
            if a.roles & b.roles != 0 {
                branch_sum += go_max(0.0, 2.0 * dot - 1.0);
                branches += 1;
            }
        }
    }
    let mut cost = 0.0;
    if spine != f64::INFINITY {
        cost += spine;
    }
    if branches > 0 {
        cost += branch_sum / f64::from(branches);
    }
    cost
}

fn ray_length(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let (major, minor) = if x < y { (y, x) } else { (x, y) };
    if major == 0.0 {
        return 0.0;
    }
    let ratio = minor / major;
    major * source_mul_add(ratio, ratio, 1.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::super::SourceEdgeLengthOptions;
    use super::*;
    use crate::layout_graph::source_views::{
        ClusterId, HerdId, SequenceEdgeFacts, SequenceId, tests::arena,
    };
    use crate::limits::{Cancellation, scoring::ScoringPoll};

    fn fixture(points: &[[f64; 2]], rays: &[[usize; 2]]) -> GraphArena {
        let mut arena = arena(points.len() + 1, rays);
        let view = arena.root();
        arena.view_mut(view).cell_size = 40.0;
        for (node, [x, y]) in std::iter::once([0.0, 0.0])
            .chain(points.iter().copied())
            .enumerate()
        {
            let body = &mut arena.ordered_graph.nodes[node];
            body.width = 40.0;
            body.height = 40.0;
            arena.node_state[node].top_left = Some(Point {
                x: x - 20.0,
                y: y - 20.0,
            });
        }
        arena
    }

    fn prepare(arena: &GraphArena) -> PreparedNodeScore {
        arena
            .source_prepare_node_score(
                0,
                SourceEdgeLengthOptions {
                    penalize_direction: false,
                    ..SourceEdgeLengthOptions::POSITIONED
                },
                &ScoringPoll::new(Cancellation::None).unwrap(),
            )
            .unwrap()
    }

    #[test]
    fn live_flow_ignores_special_edges_and_skips_grouped_or_container_pivots() {
        for name in [
            "undirected",
            "bidirectional",
            "invisible",
            "table",
            "cluster",
            "sequence",
            "herd",
            "abducted",
            "cross-container",
            "container",
        ] {
            let mut arena = fixture(
                &[[0.0, -160.0], [160.0, 0.0], [900.0, 900.0]],
                &[[1, 0], [0, 2]],
            );
            let view = arena.root();
            let mut setup = prepare(&arena);
            match name {
                "undirected" => arena.ordered_graph.edges[0].target_arrow = false,
                "bidirectional" => arena.ordered_graph.edges[0].source_arrow = true,
                "invisible" => {
                    arena.sequence_edge_facts.insert(
                        0,
                        SequenceEdgeFacts {
                            invisible: true,
                            ..Default::default()
                        },
                    );
                }
                "table" => {
                    arena.edge_columns.insert(0, [Some(1), None]);
                }
                "cluster" => arena.node_state[0].cluster = Some(ClusterId(0)),
                "sequence" => arena.node_state[0].sequence = Some(SequenceId(0)),
                "herd" => arena.node_state[0].herd = Some(HerdId(0)),
                "abducted" => setup.edges[0].replacements[0] = 1,
                "cross-container" => arena.ordered_graph.nodes[1].parent = Some(3),
                "container" => {
                    arena.containers_mut(view).insert(Some(0), vec![1]);
                }
                _ => unreachable!(),
            }
            assert_eq!(arena.source_flow_continuity(0, &setup), 0.0, "{name}");
            assert_eq!(
                arena.view(view).routing_costs.turn == 0.0,
                matches!(name, "cluster" | "sequence" | "herd" | "container"),
                "{name}"
            );
        }
    }

    #[test]
    fn live_flow_merges_reciprocal_roles_across_source_arrow_and_incidence_orders() {
        let mut arena = fixture(&[[0.0, -160.0], [160.0, 0.0]], &[[1, 0], [0, 2], [0, 1]]);
        let view = arena.root();
        let turns = arena.source_turn_cost(view);
        let original = arena.ordered_graph.edges.clone();
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            arena.ordered_graph.nodes[0].incident_edges = order.to_vec();
            for source_arrows in 0u8..8 {
                arena.ordered_graph.edges.clone_from(&original);
                for (slot, edge) in arena.ordered_graph.edges.iter_mut().enumerate() {
                    if source_arrows & (1 << slot) != 0 {
                        std::mem::swap(&mut edge.from, &mut edge.to);
                        std::mem::swap(&mut edge.source_arrow, &mut edge.target_arrow);
                    }
                }
                let setup = prepare(&arena);
                assert_eq!(arena.source_flow_continuity(0, &setup), turns);
            }
        }
    }

    #[test]
    fn live_flow_is_allocation_free_at_eight_edges_and_short_circuits_at_nine() {
        let edges = [
            [1, 0],
            [0, 2],
            [0, 1],
            [2, 0],
            [0, 1],
            [2, 0],
            [0, 1],
            [2, 0],
            [0, 1],
        ];
        let mut arena = fixture(&[[0.0, 160.0], [96.0, 128.0]], &edges[..8]);
        let view = arena.root();
        let setup = prepare(&arena);
        let turns = arena.source_turn_cost(view);
        let score = arena.source_flow_continuity(0, &setup);
        assert!(score > 0.0 && score <= 3.0 * turns);
        let counts = allocation_counter::measure(|| {
            for _ in 0..100 {
                std::hint::black_box(arena.source_flow_continuity(0, &setup));
            }
        });
        assert_eq!(counts.count_total, 0);
        arena.ordered_graph.nodes[0].incident_edges.push(8);
        let empty = PreparedNodeScore {
            edges: Vec::new(),
            factor: 0.0,
            direction: None,
        };
        assert_eq!(arena.source_flow_continuity(0, &empty), 0.0);
    }
}
