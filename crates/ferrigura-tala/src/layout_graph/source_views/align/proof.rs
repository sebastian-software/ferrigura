// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::super::{TreeId, TreeView};
use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::{CancelReason, Cancellation};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceAlignScenario {
    graph: TreePreprocessInput,
    cell_size: f64,
    table_rows: Vec<(usize, usize)>,
    table_edges: Vec<(usize, [Option<usize>; 2])>,
    limit: i64,
    cancel_at: Option<usize>,
    signal: bool,
    sequence_abductions: Vec<[Option<usize>; 5]>,
    tree: Option<[usize; 5]>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: &'static str,
    work: Option<i64>,
    polls: usize,
    ordered_nodes: Vec<usize>,
    ordered_edges: Vec<usize>,
    cells: String,
    body: Vec<(Option<[String; 2]>, [String; 2])>,
    scales: [String; 3],
    cached: usize,
    initial_deltas: Vec<(bool, [String; 2])>,
}

pub fn source_align_checkpoints(
    fixtures: Vec<SourceAlignScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        fixtures
            .iter()
            .map(observe)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn observe(input: &SourceAlignScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.view_mut(view).cell_size = input.cell_size;
    for &(node, rows) in &input.table_rows {
        arena.node_state[node].table_columns = rows;
    }
    arena.edge_columns.extend(input.table_edges.iter().copied());
    if let Some(sequence) = arena.sequence_records.first_mut() {
        sequence.abductions = input
            .sequence_abductions
            .iter()
            .map(
                |&[edge, original_from, original_to, current_from, current_to]| {
                    Ok(SourceEdgeAbduction {
                        identity: SourceEdgeAbduction::new_identity(),
                        edge: edge.ok_or(Error::InvalidGraph)?,
                        original_from,
                        original_to,
                        current_from,
                        current_to,
                    })
                },
            )
            .collect::<Result<Vec<_>, Error>>()?
            .into();
    }
    if let Some([sentinel, root, child, sentinel_edge, child_edge]) = input.tree {
        arena.tree_records.extend([
            TreeView {
                node: root,
                parent: None,
                children: vec![TreeId(1)].into(),
                sentinel_edge: Some(sentinel_edge),
                orientation: None,
            },
            TreeView {
                node: child,
                parent: Some(TreeId(0)),
                children: Default::default(),
                sentinel_edge: Some(child_edge),
                orientation: None,
            },
        ]);
        arena
            .trees_mut(view)
            .insert(Some(sentinel), vec![TreeId(0)].into());
        arena.replace_node_to_tree(
            view,
            [(root, TreeId(0)), (child, TreeId(1))]
                .into_iter()
                .collect(),
        );
    }

    let bits = |value: f64| format!("{:016x}", value.to_bits());
    let point = |Point { x, y }| [bits(x), bits(y)];
    let initial_deltas = arena
        .view(view)
        .edges
        .iter()
        .map(|&edge| {
            Ok((
                arena.source_edge_axis_aligned(edge)?,
                point(arena.source_alignment_delta(view, edge)?),
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let polls = Cell::new(0);
    let poll = || {
        let at = polls.get() + 1;
        polls.set(at);
        input
            .cancel_at
            .filter(|&limit| at >= limit)
            .map(|_| CancelReason::Cancelled)
    };
    let cancellation = if input.signal {
        Cancellation::Signal(&|| None)
    } else {
        Cancellation::Poll(&poll)
    };
    let mut work = None;
    let result = match WorkGuard::new(cancellation, "SourceAlignWitness", input.limit) {
        Ok(mut guard) => {
            let result = arena.source_align(view, cancellation, &mut guard);
            work = Some(guard.used());
            result
        }
        Err(error) => Err(error.into_layout_error()),
    };
    let status = match result {
        Ok(()) => "ok",
        Err(Error::Cancelled) => "cancelled",
        Err(Error::WorkLimit) => "limit",
        Err(_) => "invalid",
    };
    let graph = arena.view(view);
    let costs = graph.routing_costs();
    let body = arena
        .ordered_graph
        .nodes
        .iter()
        .zip(&arena.node_state)
        .map(|(node, state)| {
            (
                state.top_left.map(point),
                [node.width, node.height].map(bits),
            )
        })
        .collect();
    Ok(Observation {
        status,
        work,
        polls: polls.get(),
        ordered_nodes: graph.nodes.clone(),
        ordered_edges: graph.edges.clone(),
        cells: bits(graph.cell_size),
        body,
        scales: [costs.turn, costs.crossing, costs.non_center_port].map(bits),
        cached: graph.edge_length_cache.len(),
        initial_deltas,
    })
}
