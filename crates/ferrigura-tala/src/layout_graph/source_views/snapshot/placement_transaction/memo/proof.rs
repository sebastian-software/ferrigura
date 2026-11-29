// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::Cancellation;
use crate::{Error, Point};

use super::super::{PlacementCandidate, PlacementTransactionOptions, WorkGuard};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StableTransactionScenario {
    graph: TreePreprocessInput,
    margins: Vec<(usize, [f64; 4])>,
    edge_padding: Vec<(usize, [f64; 2])>,
    stable_structure: bool,
    affect_containers: bool,
    ignore_container_escape: bool,
    signal: bool,
    #[serde(default)]
    count_rejected: bool,
    steps: Vec<Motion>,
}

#[derive(Deserialize)]
struct Motion {
    node: usize,
    delta: [f64; 2],
    refresh: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    result: &'static str,
    units: Option<i64>,
    geometry: Vec<[String; 4]>,
}

pub fn stable_transaction_checkpoints(
    scenarios: Vec<StableTransactionScenario>,
) -> Result<serde_json::Value, Error> {
    serde_json::to_value(
        scenarios
            .into_iter()
            .map(checkpoint)
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|_| Error::InvalidGraph)
}

fn checkpoint(scenario: StableTransactionScenario) -> Result<Vec<Outcome>, Error> {
    let mut arena = source_fixture(&scenario.graph)?;
    let view = arena.root();
    for (slot, [top, right, bottom, left]) in scenario.margins {
        arena.node_state[slot].margin = [left, top, right, bottom];
    }
    for (slot, [width, height]) in scenario.edge_padding {
        let edge = &mut arena.ordered_graph.edges[slot];
        edge.min_width = width;
        edge.min_height = height;
    }
    let cancellation = if scenario.signal {
        Cancellation::Signal(&|| None)
    } else {
        Cancellation::None
    };
    let acquire =
        || WorkGuard::new(cancellation, "SourceStableTransaction", 1_000_000_000).unwrap();
    let mut transaction = arena.begin_placement_transaction(
        view,
        PlacementTransactionOptions {
            stable_structure: scenario.stable_structure,
            affect_containers: scenario.affect_containers,
            ignore_container_escape: scenario.ignore_container_escape,
        },
        &mut acquire(),
    )?;
    let mut outcomes = Vec::with_capacity(scenario.steps.len());
    for motion in scenario.steps {
        let mut work = acquire();
        let [x, y] = motion.delta;
        let result = transaction.commit(&mut arena, cancellation, &mut work, |arena, _| {
            arena.move_node_with_children(motion.node, Point { x, y })?;
            Ok(PlacementCandidate::Accepted)
        });
        let units = work.used();
        let tag = match result {
            Ok(PlacementCandidate::Accepted) => {
                if motion.refresh {
                    transaction.update_state(&mut arena, &mut work)?;
                } else {
                    transaction.rollback(&mut arena);
                }
                "accepted"
            }
            Ok(PlacementCandidate::Rejected) => "rejected",
            Err(Error::InvalidGraph) => "invalid",
            Err(error) => return Err(error),
        };
        let geometry = (0..arena.node_state.len())
            .map(|node| {
                super::geometry(&arena, node)
                    .expect("source generated only positioned nodes")
                    .map(|value| format!("{value:016x}"))
            })
            .collect();
        outcomes.push(Outcome {
            result: tag,
            units: (tag == "accepted" || scenario.count_rejected).then_some(units),
            geometry,
        });
    }
    Ok(outcomes)
}
