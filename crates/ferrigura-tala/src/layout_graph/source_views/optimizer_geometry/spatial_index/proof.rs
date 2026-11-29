// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use serde::{Deserialize, Serialize};

use super::super::candidates::{SizedCandidateRequest, SizedCandidatesScratch};
use super::*;
use crate::{layout_graph::LayoutGraph, limits::Cancellation, sizeless::CheckedOffsets};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceUnoccupiedCase {
    graph: String,
    node: usize,
    spacing: Vec<Spacing>,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spacing {
    margin: [f64; 4],
    loop_offsets: Option<[Option<f64>; 9]>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Operation {
    Nearest {
        floor: Option<Point>,
        limit: Option<u64>,
        checked: bool,
        queries: Vec<NearestCall>,
    },
    Scan {
        points: Vec<Point>,
    },
    Fill {
        floor: Option<Point>,
        limit: Option<u64>,
        herd: bool,
        queries: Vec<FillCall>,
    },
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NearestCall {
    point: Point,
    minimize_self: bool,
    trim_incidence: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FillCall {
    point: Point,
    nearest: i32,
    minimize_self: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FillResult {
    status: &'static str,
    work: u64,
    count: usize,
    points_bits: String,
    retained: usize,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult {
    status: &'static str,
    distance: Option<i32>,
    work: u64,
    checked_len: usize,
    checked_bits: String,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Outcome {
    Nearest(Vec<SearchResult>),
    Scan(Vec<[(bool, u64, bool); 2]>),
    Fill(Vec<FillResult>),
}

/// Replays source search and scan receipts on the same positioned graph.
/// # Errors
/// Returns an error if the source fixture cannot be decoded.
pub fn source_unoccupied_checkpoints(
    cases: Vec<SourceUnoccupiedCase>,
) -> Result<impl Serialize, Error> {
    cases.into_iter().map(replay).collect::<Result<Vec<_>, _>>()
}

fn replay(input: SourceUnoccupiedCase) -> Result<Outcome, Error> {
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
    for (state, spacing) in arena.node_state.iter_mut().zip(input.spacing) {
        state.margin = spacing.margin;
        state.raw_loop_offsets = spacing.loop_offsets.map(std::boxed::Box::new);
    }
    let node = input.node;
    match input.operation {
        Operation::Nearest {
            floor,
            limit,
            checked,
            queries,
        } => run_search(
            &mut arena,
            node,
            floor,
            limit.unwrap_or(u64::MAX),
            checked,
            &queries,
        )
        .map(Outcome::Nearest),
        Operation::Fill {
            floor,
            limit,
            herd,
            queries,
        } => {
            if herd {
                mark_herd(&mut arena, node);
            }
            Ok(Outcome::Fill(run_fill(
                &arena,
                node,
                floor,
                limit.unwrap_or(u64::MAX),
                &queries,
            )))
        }
        Operation::Scan { points } => {
            let mut table = ScanTable::default();
            if !table.build(&arena, arena.root(), node) {
                return Err(Error::InvalidGraph);
            }
            Ok(Outcome::Scan(
                points
                    .into_iter()
                    .map(|point| table_at(&mut table, &arena, point))
                    .collect(),
            ))
        }
    }
}

fn run_search(
    arena: &mut GraphArena,
    node: usize,
    floor: Option<Point>,
    limit: u64,
    checked: bool,
    queries: &[NearestCall],
) -> Result<Vec<SearchResult>, Error> {
    let view = arena.root();
    let mut spatial = OptimizerSpatialIndex::default();
    spatial
        .rebuild(
            arena,
            view,
            &mut OptimizationWorkGuard::uncancellable("LocalOptimize", u64::MAX),
        )
        .map_err(GuardedOptimizerError::into_layout_error)?;
    let mut work = OptimizationWorkGuard::uncancellable("LocalOptimize", limit);
    let mut offsets = CheckedOffsets::default();
    let mut results = Vec::new();
    for query in queries {
        if query.trim_incidence {
            arena.ordered_graph.nodes[node].incident_edges.pop();
        }
        let result = spatial.closest_unoccupied(
            arena,
            NearestPlacement {
                view,
                node,
                median: query.point,
                fixed_origin: floor,
                minimize_self: query.minimize_self,
            },
            checked.then_some(&mut offsets),
            &mut work,
        );
        let (status, distance) = match result.map_err(GuardedOptimizerError::into_layout_error) {
            Ok(distance) => ("ok", Some(distance)),
            Err(Error::UnsupportedGraph) => ("not-found", None),
            Err(Error::WorkLimit) => ("budget", None),
            Err(Error::Cancelled) => ("cancelled", None),
            Err(_) => ("invalid", None),
        };
        results.push(SearchResult {
            status,
            distance,
            work: work.used(),
            checked_len: offsets.len(),
            checked_bits: point_bits_digest(offsets.points()),
        });
        if status != "ok" {
            break;
        }
    }
    Ok(results)
}

fn run_fill(
    arena: &GraphArena,
    node: usize,
    floor: Option<Point>,
    limit: u64,
    queries: &[FillCall],
) -> Vec<FillResult> {
    let view = arena.root();
    let mut work = OptimizationWorkGuard::uncancellable("LocalOptimize", limit);
    let mut scratch = SizedCandidatesScratch::default();
    let mut results = Vec::new();
    for query in queries {
        let result = scratch.generate(
            arena,
            SizedCandidateRequest {
                view,
                node,
                median: query.point,
                fixed_origin: floor,
                nearest: query.nearest,
                minimize_self: query.minimize_self,
            },
            &mut work,
        );
        let (status, points): (_, &[Point]) =
            match result.map_err(GuardedOptimizerError::into_layout_error) {
                Ok(points) => ("ok", points),
                Err(Error::WorkLimit) => ("budget", &[]),
                Err(Error::Cancelled) => ("cancelled", &[]),
                Err(_) => ("invalid", &[]),
            };
        results.push(FillResult {
            status,
            work: work.used(),
            count: points.len(),
            points_bits: point_bits_digest(points),
            retained: scratch.retained_count(),
        });
        if status != "ok" {
            break;
        }
    }
    results
}

fn mark_herd(arena: &mut GraphArena, node: usize) {
    let id = super::super::super::HerdId(arena.herd_records.len());
    arena.herd_records.push(Default::default());
    arena.node_state[node].herd = Some(id);
}

fn point_bits_digest(offsets: &[Point]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for point in offsets {
        for bits in [point.x.to_bits(), point.y.to_bits()] {
            hash = (hash ^ bits).wrapping_mul(0x100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

fn table_at(table: &mut ScanTable, arena: &GraphArena, point: Point) -> [(bool, u64, bool); 2] {
    let result = table.scan(arena, point);
    [
        (result.overlaps, result.units, result.complete),
        (
            result.overlaps,
            result.units + result.others,
            result.complete,
        ),
    ]
}

#[cfg(test)]
mod tests;
