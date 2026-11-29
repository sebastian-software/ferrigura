// SPDX-License-Identifier: MPL-2.0
// Live-Go observations of source Transpose selection and quarter turns.

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::{GraphArena, SourceEdgeAbduction, TransposePlan};
use crate::layout_graph::source_views::{CombineSubgraphScenario, HierarchyId, TreeId};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransposeScenario {
    graph: CombineSubgraphScenario,
    pivot: usize,
    cell_size: f64,
    cancel_at: Option<usize>,
    abductions: Option<Vec<[Option<usize>; 4]>>,
    hierarchy: Option<usize>,
    sentinel: Option<usize>,
    tree_member: Option<usize>,
    rotate: Option<Rotation>,
}

#[derive(Deserialize)]
struct Rotation {
    node: usize,
    anchor: usize,
    turns: usize,
    snap: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    center: Option<usize>,
    nodes: Vec<usize>,
    reachability_work: Option<i64>,
    polls: usize,
    positions: Vec<Option<[String; 2]>>,
}

pub fn transpose_checkpoints(
    scenarios: Vec<TransposeScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(scenario: &TransposeScenario) -> Result<Observation, Error> {
    let (mut arena, _) = scenario.graph.arena()?;
    let view = arena.root();
    arena.view_mut(view).cell_size = scenario.cell_size;
    if let Some(slot) = scenario.hierarchy {
        arena.node_state[slot].hierarchy = Some(HierarchyId(0));
    }
    if let Some(slot) = scenario.sentinel {
        arena.trees_mut(view).insert(Some(slot), Vec::new());
    }
    if let Some(slot) = scenario.tree_member {
        arena.replace_node_to_tree(view, [(slot, TreeId(0))].into());
    }
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        scenario
            .cancel_at
            .filter(|&at| current >= at)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let abductions = scenario.abductions.as_ref().map(|edges| {
        edges
            .iter()
            .enumerate()
            .map(
                |(edge, &[original_from, original_to, current_from, current_to])| {
                    SourceEdgeAbduction {
                        edge,
                        original_from,
                        original_to,
                        current_from,
                        current_to,
                    }
                },
            )
            .collect::<Vec<_>>()
    });
    let mut reachability_work = None;
    let plan = if let Some(rotate) = &scenario.rotate {
        arena.rotate_around(view, rotate.node, rotate.anchor, rotate.turns, rotate.snap)?;
        Ok(None)
    } else {
        WorkGuard::new(cancellation, "SourceTransposeWitness", 1_000_000_000)
            .map_err(WorkError::into_layout_error)
            .and_then(|work| {
                arena.plan_transpose(
                    view,
                    scenario.pivot,
                    abductions.as_deref(),
                    cancellation,
                    &work,
                    |used| reachability_work = Some(used),
                )
            })
    };
    let (status, center, nodes) = match plan {
        Ok(Some(TransposePlan { center, nodes })) => ("ok", Some(center), nodes),
        Ok(None) => ("ok", None, Vec::new()),
        Err(Error::Cancelled) => ("cancelled", None, Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(Observation {
        status,
        center,
        nodes,
        reachability_work,
        polls: polls.get(),
        positions: arena
            .node_state
            .iter()
            .map(|state| state.top_left.map(point_bits))
            .collect(),
    })
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(|coordinate| format!("{:016x}", coordinate.to_bits()))
}
