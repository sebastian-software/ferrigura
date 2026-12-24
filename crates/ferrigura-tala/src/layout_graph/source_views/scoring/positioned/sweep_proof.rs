// SPDX-License-Identifier: MPL-2.0

use std::{cell::Cell, sync::Arc};

use serde::{Deserialize, Serialize};

use super::{GraphArena, PositionedScoreSweep, SourceEdgeLengthOptions};
use crate::context::{CancelReason, Cancellation, Cancelled};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::{
    HerdSide, LayoutGraph,
    source_views::{HerdAssignment, HerdId, HerdOrientation, SourceEdgeAbduction},
};
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceScoreSweepInput {
    graph: String,
    signal: bool,
    herds: Vec<(i64, f64)>,
    uncles: Vec<(i64, Vec<i64>)>,
    sweeps: Vec<ScoreSweep>,
}

#[derive(Deserialize)]
struct ScoreSweep {
    node: i64,
    abductions: Option<Vec<SweepAbduction>>,
    targets: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SweepAbduction {
    edge: usize,
    from: i64,
    current_from: i64,
    current_to: i64,
}

#[derive(Debug, Serialize, PartialEq)]
struct Row {
    score: String,
    polls: usize,
}

/// Measures the actual arena scoring sweep on a pinned Go source graph.
/// # Errors
/// Returns a graph, movement, or scoring error if the replay is invalid.
pub fn source_score_sweep_checkpoint(
    input: SourceScoreSweepInput,
) -> Result<impl Serialize, Error> {
    observe(input)
}

fn observe(input: SourceScoreSweepInput) -> Result<Vec<Vec<Row>>, Error> {
    let mut arena = GraphArena::from_layout_graph(LayoutGraph {
        direction: None,
        roots: Vec::new(),
        nodes: Vec::new(),
        edges: Vec::new(),
    });
    GraphArena::unmarshal_source_graph(
        input.graph.as_bytes(),
        Some(&mut arena),
        Some(Cancellation::None),
    )
    .map_err(|_| Error::InvalidGraph)?;
    let slots: FastHashMap<i64, usize> = arena
        .ordered_graph
        .nodes
        .iter()
        .enumerate()
        .map(|(slot, node)| (node.id, slot))
        .collect();
    let view = arena.root();
    let mut uncles = FastHashMap::default();
    for (id, ids) in input.uncles {
        uncles.insert(
            slots[&id],
            Arc::new(ids.iter().map(|id| slots[id]).collect()),
        );
    }
    if !uncles.is_empty() {
        let handle = arena.tables.common_uncle_siblings.insert(uncles);
        arena.view_mut(view).entities.common_uncle_siblings = Some(handle);
    }
    for (id, value) in input.herds {
        let herd = HerdId(arena.herd_records.len());
        arena.herd_records.push(HerdAssignment {
            orientation: HerdOrientation::Side(HerdSide::Left),
            value,
            ..Default::default()
        });
        arena.node_state[slots[&id]].herd = Some(herd);
    }

    let mut output = Vec::with_capacity(input.sweeps.len());
    for sweep in input.sweeps {
        let abductions = sweep.abductions.map(|records| {
            records
                .into_iter()
                .map(|record| SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: arena.view(view).edges[record.edge],
                    original_from: Some(slots[&record.from]),
                    original_to: None,
                    current_from: Some(slots[&record.current_from]),
                    current_to: Some(slots[&record.current_to]),
                })
                .collect::<Vec<_>>()
        });
        let node = slots[&sweep.node];
        let original = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        let options = SourceEdgeLengthOptions {
            abductions: abductions.as_deref(),
            ..SourceEdgeLengthOptions::POSITIONED
        };
        let mut scorer = PositionedScoreSweep::new(node, options);
        let mut rows = Vec::with_capacity(sweep.targets.len());
        for [x, y] in sweep.targets {
            arena.move_node_to(node, Point { x, y })?;
            let polls = Cell::new(0);
            let count = || {
                polls.set(polls.get() + 1);
                None::<CancelReason>
            };
            let cancellation = if input.signal {
                Cancellation::Signal(&count)
            } else {
                Cancellation::Poll(&count)
            };
            let value = scorer
                .score(&mut arena, cancellation, None)
                .map_err(crate::Error::from_cancellation)?;
            let sweep_polls = polls.replace(0);
            let plain = arena
                .source_node_edge_length(node, options, cancellation)
                .map_err(crate::Error::from_cancellation)?;
            assert_eq!(
                value.to_bits(),
                plain.to_bits(),
                "source move sweep value for {}",
                sweep.node
            );
            assert!(input.signal || sweep_polls == polls.get());
            rows.push(Row {
                score: format!("{:016x}", value.to_bits()),
                polls: if input.signal { 0 } else { sweep_polls },
            });
        }
        if input.signal {
            arena.move_node_to(node, original)?;
        }
        output.push(rows);
    }
    Ok(output)
}
