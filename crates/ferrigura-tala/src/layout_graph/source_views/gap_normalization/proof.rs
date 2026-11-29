// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};

use super::{CompactionAxis, GapDirection, GapReduction, GraphArena, body};
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, RoutingCosts, SequenceId, SequenceView,
    combine::proof::CombineSubgraphScenario,
};
use crate::limits::{CancelReason, Cancellation, WorkError, WorkGuard};
use crate::{Error, Point};

const MEMO_KEY: u64 = 0x6e6f726d67617073;
const LOCATION: &str = "GapNormalizationTransactions";

/// Positioned graph, guard and optional individual gap reduction to compare.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceGapScenario {
    graph: CombineSubgraphScenario,
    cell: f64,
    raw_costs: [f64; 3],
    memo_entries: usize,
    cap: i64,
    cancel_at: usize,
    panic_at: usize,
    replay: bool,
    probe: Option<Probe>,
    #[serde(default)]
    edge_sizes: Vec<[f64; 2]>,
    #[serde(default)]
    sequences: Vec<(usize, Vec<usize>)>,
    #[serde(default)]
    clusters: Vec<ClusterProbe>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    node: usize,
    axis: CompactionAxis,
    forwards: bool,
    recover: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClusterProbe {
    vessel: usize,
    members: Vec<usize>,
    container: Option<usize>,
    arrangement: Arrangement,
    desired: Arrangement,
    padding: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GapOutcome {
    status: &'static str,
    changed: bool,
    score: Option<String>,
    nodes: Vec<[String; 4]>,
    inner_boxes: Vec<[String; 4]>,
    routes: Vec<Vec<[String; 2]>>,
    raw_costs: [String; 3],
    cell: String,
    memo_entries: usize,
    initial_memo: Option<String>,
    order: Vec<i64>,
    polls: usize,
    used: i64,
}

/// Runs the source gap stage or isolated reducer on positioned proof graphs.
///
/// # Errors
/// Returns an error for malformed witness metadata.
pub fn source_gap_checkpoints(scenarios: Vec<SourceGapScenario>) -> Result<impl Serialize, Error> {
    scenarios
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(scenario: SourceGapScenario) -> Result<GapOutcome, Error> {
    let (mut arena, _) = scenario.graph.arena()?;
    let view = arena.root();
    let [crossing, turn, non_center_port] = scenario.raw_costs;
    {
        let graph = arena.view_mut(view);
        graph.cell_size = scenario.cell;
        *graph.routing_costs_mut() = RoutingCosts {
            crossing,
            turn,
            non_center_port,
        };
        for slot in 0..scenario.memo_entries {
            graph
                .edge_length_cache
                .insert(MEMO_KEY + slot as u64, 17.0 + slot as f64);
        }
    }
    for edge in &mut arena.ordered_graph.edges {
        edge.target_arrow = false;
    }
    for (edge, [width, height]) in arena
        .ordered_graph
        .edges
        .iter_mut()
        .zip(scenario.edge_sizes)
    {
        edge.min_width = width;
        edge.min_height = height;
    }
    for (vessel, nodes) in scenario.sequences {
        let id = SequenceId(arena.sequence_records.len());
        for &step in &nodes {
            arena.node_state[step].sequence = Some(id);
        }
        arena.sequence_records.push(SequenceView {
            vessel: Some(vessel),
            nodes: nodes.into(),
            owner: Some(view),
            ..SequenceView::default()
        });
        arena.sequences_mut(view).insert(vessel, id);
    }
    for source in scenario.clusters {
        let id = ClusterId(arena.cluster_records.len());
        for &node in &source.members {
            arena.node_state[node].cluster = Some(id);
        }
        arena.node_state[source.vessel].is_cluster_vessel = true;
        arena.cluster_records.push(ClusterView {
            vessel: Some(source.vessel),
            owner: Some(view),
            nodes: source.members.into(),
            container: source.container,
            arrangement: Some(source.arrangement),
            desired_arrangement: Some(source.desired),
            padding: source.padding,
            ..ClusterView::default()
        });
        arena.clusters_mut(view).insert(source.vessel, id);
    }
    let polls = Cell::new(0);
    let poll = || {
        let current = polls.get() + 1;
        polls.set(current);
        assert_ne!(scenario.panic_at, current, "Go gap cancellation probe");
        (scenario.cancel_at != 0 && current >= scenario.cancel_at)
            .then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&poll);
    let mut used = 0;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut work = WorkGuard::new(cancellation, LOCATION, scenario.cap)
            .map_err(WorkError::into_layout_error)?;
        let run = catch_unwind(AssertUnwindSafe(|| {
            if let Some(probe) = scenario.probe {
                arena
                    .reduce_source_gap(
                        probe.node,
                        GapReduction {
                            axis: probe.axis,
                            direction: if probe.forwards {
                                GapDirection::Forward
                            } else {
                                GapDirection::Backward
                            },
                            recover_symmetry: probe.recover,
                        },
                        cancellation,
                        &mut work,
                    )
                    .map(|(changed, score)| (changed, Some(bits(score))))
            } else {
                work.finish().map_err(WorkError::into_layout_error)?;
                arena
                    .normalize_source_gaps_with_guard(
                        view,
                        cancellation,
                        &mut work,
                        scenario.replay,
                    )
                    .map(|changed| (changed, None))
            }
        }));
        used = work.used();
        match run {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }));
    let (status, changed, score) = match result {
        Ok(Ok((changed, score))) => ("ok", changed, score),
        Ok(Err(Error::Cancelled)) => ("cancelled", false, None),
        Ok(Err(Error::WorkLimit)) => ("limit", false, None),
        Ok(Err(_)) => ("invalid", false, None),
        Err(_) => ("panic", false, None),
    };
    let (nodes, inner_boxes) = geometry(&arena)?;
    let graph = arena.view(view);
    let costs = graph.routing_costs();
    Ok(GapOutcome {
        status,
        changed,
        score,
        nodes,
        inner_boxes,
        routes: (0..arena.ordered_graph.edges.len())
            .map(|edge| {
                arena.edge_routes[&edge]
                    .iter()
                    .copied()
                    .map(point_bits)
                    .collect()
            })
            .collect(),
        raw_costs: [costs.crossing, costs.turn, costs.non_center_port].map(bits),
        cell: bits(graph.cell_size),
        memo_entries: graph.edge_length_cache.len(),
        initial_memo: graph.edge_length_cache.get(&MEMO_KEY).map(bits),
        order: graph
            .nodes
            .iter()
            .map(|&node| arena.ordered_graph.nodes[node].id)
            .collect(),
        polls: polls.get(),
        used,
    })
}

type Geometry = (Vec<[String; 4]>, Vec<[String; 4]>);

fn geometry(arena: &GraphArena) -> Result<Geometry, Error> {
    (0..arena.node_state.len())
        .map(|node| {
            let shape = arena.source_shape_kind(node);
            let bounds = body(arena, node)?;
            let inner = shape.rounded_inner_box(bounds);
            let coords = |b: crate::geometry::Box| [b.x, b.y, b.width, b.height].map(bits);
            Ok((coords(bounds), coords(inner)))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|rows| rows.into_iter().unzip())
}

fn point_bits(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
