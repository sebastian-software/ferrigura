// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{Error, GraphArena};
use crate::Point;
use crate::go_rand::GoRand;
use crate::layout_graph::{
    Direction, LayoutEdge, source_sequences::add_sequences,
    source_views::combine::proof::CombineSubgraphScenario,
};
use crate::limits::{CancelReason, Cancellation};

/// Raw original graph, completed attempt, and seed evaluation work/cancellation witness.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCompletedResultScenario {
    original: CombineSubgraphScenario,
    actual: CombineSubgraphScenario,
    limit: u64,
    #[serde(default)]
    cancel_at: usize,
    #[serde(default)]
    mutation: String,
    #[serde(default)]
    dense: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    status: &'static str,
    polls: usize,
    used: u64,
    score: Option<[String; 2]>,
    consumed_sequence_edges: Vec<i64>,
}

/// Evaluates raw completed attempts without running available layout stages.
/// # Errors
/// Returns an error only for a malformed fixture representation.
pub fn source_completed_result_checkpoints(
    scenarios: Vec<SourceCompletedResultScenario>,
) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceCompletedResultScenario) -> Result<Outcome, Error> {
    let (mut original, _) = input.original.arena()?;
    let (mut actual, _) = input.actual.arena()?;
    for arena in [&mut original, &mut actual] {
        add_dense_edges(arena, input.dense)?;
        for state in &mut arena.node_state {
            state.is_sequence_step =
                state.source_shape == Some(crate::node_shape::D2ShapeKind::Step);
        }
    }
    mutate(&mut actual, &input.mutation)?;
    let polls = Cell::new(0);
    let poll = || {
        polls.set(polls.get() + 1);
        (input.cancel_at != 0 && polls.get() >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let mut used = 0;
    let result = actual.evaluate_source_seed_result_with_limit(
        &original,
        Cancellation::Poll(&poll),
        input.limit,
        |work| used = work,
    );
    let (status, score, mut consumed_sequence_edges) = match result {
        Ok(result) => {
            let bits = |value: f64| format!("{:016x}", value.to_bits());
            (
                "ok",
                Some([bits(result.score.penalty), bits(result.score.area)]),
                result.consumed_sequence_edges.into_iter().collect(),
            )
        }
        Err(error) => (
            match error {
                Error::Cancelled => "cancelled",
                Error::WorkLimit => "limit",
                _ => "invalid",
            },
            None,
            Vec::new(),
        ),
    };
    consumed_sequence_edges.sort_unstable();
    Ok(Outcome {
        status,
        polls: polls.get(),
        used,
        score,
        consumed_sequence_edges,
    })
}

fn add_dense_edges(arena: &mut GraphArena, count: usize) -> Result<(), Error> {
    if count == 0 {
        return Ok(());
    }
    if count > 50_000
        || arena.ordered_graph.nodes.len() != 2
        || !arena.ordered_graph.edges.is_empty()
    {
        return Err(Error::InvalidGraph);
    }
    let root = arena.root();
    for index in 0..count {
        let ordinal = u32::try_from(index).map_err(|_| Error::InvalidGraph)?;
        arena.push_source_edge(LayoutEdge {
            id: i64::from(ordinal) + 1,
            absolute_id: ordinal.to_string(),
            from: 0,
            to: 1,
            source_arrow: false,
            target_arrow: true,
            reversed_for_layout: false,
            min_width: 0.0,
            min_height: 0.0,
            label: None,
            is_curve: false,
            border_radius: None,
        });
        for node in &mut arena.ordered_graph.nodes {
            node.incident_edges.push(index);
        }
        arena.view_mut(root).edges.push(index);
        arena.edge_routes.insert(
            index,
            vec![
                Point {
                    x: 0.0,
                    y: f64::from(ordinal),
                },
                Point {
                    x: 100.0,
                    y: f64::from(ordinal + 1),
                },
            ],
        );
    }
    Ok(())
}

fn mutate(arena: &mut GraphArena, name: &str) -> Result<(), Error> {
    let view = arena.root();
    let node = &mut arena.ordered_graph.nodes;
    match name {
        "" => {}
        "node-nan" => {
            arena.node_state[0]
                .top_left
                .as_mut()
                .ok_or(Error::InvalidGraph)?
                .x = f64::NAN
        }
        "width-zero" => node[0].width = 0.0,
        "missing-position" => arena.node_state[0].top_left = None,
        "route-nan" => {
            arena.edge_routes.get_mut(&0).ok_or(Error::InvalidGraph)?[0].y = f64::INFINITY
        }
        "route-absent" => {
            arena.edge_routes.remove(&0);
        }
        "route-out-of-range" => {
            arena.edge_routes.get_mut(&0).ok_or(Error::InvalidGraph)?[0].x = 1_000_000_001.0
        }
        "label-fraction" => arena.edge_labels.entry(0).or_default().percentage = f64::NAN,
        "foreign-endpoint" => arena.ordered_graph.edges[0].from = usize::MAX,
        "duplicate-node" => node[1].id = node[0].id,
        "changed-endpoint" => arena.ordered_graph.edges[0].from = arena.ordered_graph.edges[0].to,
        "changed-node-id" => node[0].id += 100,
        "changed-edge-id" => arena.ordered_graph.edges[0].id += 100,
        "changed-shape" => {
            arena.node_state[0].source_shape = Some(crate::node_shape::D2ShapeKind::Circle);
            arena.node_state[0].source_shape_is_unset = false;
        }
        "changed-direction" => {
            arena.directions_mut(view).insert(None, Direction::Left);
        }
        "changed-hierarchy" => arena.view_mut(view).is_root_hierarchy = true,
        "changed-parent" => node[0].parent = Some(1),
        "changed-3d" => node[0].packing_decoration.is_3d = true,
        "changed-multiple" => node[0].packing_decoration.is_multiple = true,
        "changed-fixed" => node[0].fixed_top_left = Some(Point { x: -19.0, y: 22.0 }),
        "changed-desired" => node[0].desired_width = Some(50.0),
        "changed-font" => arena.node_state[0].font_size = Some(13),
        "changed-edge-arrow" => {
            arena
                .edge_arrowheads
                .insert(0, ["diamond".into(), "triangle".into()]);
        }
        "changed-edge-style" => {
            arena
                .edge_route_metadata
                .entry(0)
                .or_default()
                .appearance
                .stroke = Some("red".to_owned())
        }
        "changed-edge-label" => {
            arena.ordered_graph.edges[0]
                .label
                .as_mut()
                .ok_or(Error::InvalidGraph)?
                .width += 2.0
        }
        "changed-explicit" => {
            arena
                .sequence_edge_facts
                .entry(0)
                .or_default()
                .keep_explicit = true
        }
        "changed-column" => {
            arena.edge_columns.insert(0, [Some(0), None]);
        }
        "changed-visibility" => arena.sequence_edge_facts.entry(0).or_default().invisible = true,
        "unknown-omission" => remove_result_edge(arena, 0),
        name if name.starts_with("sequence-") => {
            let mut rng = GoRand::new(1);
            add_sequences(arena, view, &mut rng, Cancellation::None)?;
            arena.cleanup_source_groups(view)?;
            let sequence = *arena
                .sequences(view)
                .values()
                .next()
                .ok_or(Error::InvalidGraph)?;
            match name {
                "sequence-omit" => {}
                "sequence-wrong-order" => arena.sequence_records[sequence.0].nodes.reverse(),
                "sequence-repeat-member" => {
                    let members = &mut arena.sequence_records[sequence.0].nodes;
                    members[1] = members[0];
                }
                "sequence-foreign-member" => {
                    let member = arena.sequence_records[sequence.0].nodes[1];
                    let foreign = arena.node_state.len();
                    arena.node_state.push(arena.node_state[member].clone());
                    arena
                        .ordered_graph
                        .nodes
                        .push(arena.ordered_graph.nodes[member].clone());
                    arena.sequence_records[sequence.0].nodes[1] = foreign;
                }
                "sequence-present" | "sequence-changed-explicit" => {
                    arena.view_mut(view).edges.push(0);
                    arena.ordered_graph.nodes[0].incident_edges.push(0);
                    arena.ordered_graph.nodes[1].incident_edges.push(0);
                    if name == "sequence-changed-explicit" {
                        arena
                            .sequence_edge_facts
                            .entry(0)
                            .or_default()
                            .keep_explicit = true;
                    }
                }
                "sequence-missing-ordinary" => remove_result_edge(arena, 1),
                "sequence-unexpected-edge" | "sequence-duplicate-edge" => {
                    let mut extra = arena.ordered_graph.edges[1].clone();
                    if name == "sequence-unexpected-edge" {
                        extra.id += 100;
                        extra.from = 0;
                    }
                    let slot = arena.ordered_graph.edges.len();
                    arena.ordered_graph.nodes[extra.from]
                        .incident_edges
                        .push(slot);
                    arena.ordered_graph.nodes[extra.to]
                        .incident_edges
                        .push(slot);
                    arena.push_source_edge(extra);
                    arena
                        .edge_routes
                        .insert(slot, arena.edge_routes[&1].clone());
                    arena.view_mut(view).edges.push(slot);
                }
                _ => return Err(Error::InvalidGraph),
            }
        }
        _ => return Err(Error::InvalidGraph),
    }
    Ok(())
}

fn remove_result_edge(arena: &mut GraphArena, edge: usize) {
    let root = arena.root();
    let record = &arena.ordered_graph.edges[edge];
    let endpoints = [record.from, record.to];
    for node in endpoints {
        arena.remove_edge_incidence(node, edge);
    }
    arena.view_mut(root).edges.retain(|&slot| slot != edge);
}
