// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use crate::{
    Error, Point,
    layout_graph::source_trees::{TreePreprocessInput, source_fixture},
    limits::{CancelReason, Cancellation, OptimizationError, OptimizationWorkGuard},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizerGeometryScenario {
    graph: TreePreprocessInput,
    limit: u64,
    cancel_at: usize,
    #[serde(default)]
    fixed: Vec<(usize, Point)>,
    #[serde(default)]
    minimums: Vec<[f64; 2]>,
    cell_size: Option<f64>,
    queries: Vec<Query>,
}

#[derive(Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Query {
    SizedSwap {
        node: usize,
        seed: i64,
        with_current: bool,
    },
    SizedMove {
        node: usize,
        #[serde(default)]
        floor: Option<Point>,
        points: Vec<Point>,
        #[serde(default)]
        obstacles: Vec<[f64; 4]>,
        improve: bool,
    },
    SizedPoints {
        node: usize,
        point: Point,
        #[serde(default)]
        floor: Option<Point>,
        minimize_self: bool,
        distance: i32,
        herd: bool,
    },
    Nearest {
        node: usize,
        point: Point,
        #[serde(default)]
        floor: Option<Point>,
        minimize_self: bool,
        checked: bool,
    },
    BuildSpatial,
    IndexedOccupation {
        point: Point,
    },
    IndexedOverlap {
        node: usize,
        point: Point,
        #[serde(default)]
        exclude: Vec<usize>,
    },
    IndexedCanMove {
        node: usize,
        point: Point,
    },
    SizedMedian {
        node: usize,
        seed: i64,
        temperature: f64,
        #[serde(default)]
        replacements: Vec<(usize, [Option<usize>; 2])>,
    },
    CanMove {
        node: usize,
        point: Point,
        include_sizes: bool,
    },
    FixedOrigin {
        container: Option<usize>,
    },
    Charge {
        node: usize,
        abductions: usize,
        include_sizes: bool,
    },
    IsDescendant {
        node: usize,
        container: Option<usize>,
    },
    SetupSizeless,
    SetupSized {
        container: Option<usize>,
        #[serde(default)]
        abduct: Vec<usize>,
    },
    CanOptimize {
        node: usize,
    },
    Move {
        node: usize,
        point: Point,
    },
}

#[derive(Serialize)]
#[serde(untagged)]
enum ResultValue {
    Boolean(bool),
    Admission(Vec<bool>),
    SizedSwap {
        candidate: Option<usize>,
        #[serde(rename = "nextRandom")]
        next_random: String,
    },
    SizedMove {
        moved: bool,
        exact: bool,
        retained: Option<RetainedMoveScore>,
    },
    Points(Vec<[f64; 2]>),
    Nearest {
        distance: i32,
        checked: usize,
    },
    Occupation(Option<usize>),
    SizedMedian {
        position: Point,
        children: Vec<usize>,
        #[serde(rename = "nextRandom")]
        next_random: String,
    },
    SizedSetup {
        origin: Option<Point>,
        requirements: Vec<Vec<(usize, usize, i64, i64)>>,
    },
    Origin(Point),
    None,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RetainedMoveScore {
    location: Point,
    edge_length: f64,
    full: Option<[f64; 2]>,
}

#[derive(Serialize)]
struct Capture {
    positions: Vec<Option<Point>>,
    values: Vec<ResultValue>,
    work: u64,
    polls: usize,
    failure: Option<&'static str>,
    #[serde(rename = "checkedOffsets")]
    checked_offsets: Vec<[f64; 2]>,
}

/// Observes the source guards for fixed origins and placement candidate moves.
///
/// # Errors
/// Returns a translation error if graph topology or query data is invalid.
pub fn optimizer_geometry_checkpoint(
    input: OptimizerGeometryScenario,
) -> Result<impl Serialize, Error> {
    let mut arena = source_fixture(&input.graph)?;
    for (slot, point) in input.fixed {
        arena.ordered_graph.nodes[slot].fixed_top_left = Some(point);
    }
    let view = arena.root();
    if let Some(cell_size) = input.cell_size {
        arena.view_mut(view).cell_size = cell_size;
    }
    for (edge, minimum) in arena.ordered_graph.edges.iter_mut().zip(input.minimums) {
        [edge.min_width, edge.min_height] = minimum;
    }
    let polls = Cell::new(0);
    let reason = || {
        polls.set(polls.get() + 1);
        (polls.get() == input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&reason);
    let mut used = 0;
    let mut values = Vec::new();
    let mut spatial = super::spatial_index::OptimizerSpatialIndex::default();
    spatial.start_pass(cancellation);
    let mut checked_offsets = crate::sizeless::CheckedOffsets::default();
    let mut candidate_scratch = super::candidates::SizedCandidatesScratch::default();
    let mut movement = super::sized_move::SizedMoveScratch::default();
    let mut swap = super::sized_swap::SizedSwapScratch::default();
    let mut current = None;
    let result = (|| {
        let mut work =
            OptimizationWorkGuard::new(cancellation, "OptimizerGeometryProbe", input.limit)
                .map_err(OptimizationError::into_layout_error)?;
        for query in input.queries {
            let answer = match query {
                Query::SizedSwap {
                    node,
                    seed,
                    with_current,
                } => {
                    let mut random = crate::go_rand::GoRand::new(seed);
                    swap.best_candidate(
                        &mut arena,
                        &mut spatial,
                        super::sized_swap::SizedSwapRequest {
                            view,
                            node,
                            abductions: None,
                            current: if with_current { current.take() } else { None },
                        },
                        &mut random,
                        cancellation.into(),
                        &mut work,
                    )
                    .map(|candidate| ResultValue::SizedSwap {
                        candidate,
                        next_random: random.int63().to_string(),
                    })
                    .map_err(super::GuardedOptimizerError::into_layout_error)
                }

                Query::SizedMove {
                    node,
                    floor,
                    points,
                    obstacles,
                    improve,
                } => {
                    let obstacles: Vec<_> = obstacles
                        .into_iter()
                        .map(|[x, y, width, height]| crate::geometry::Box {
                            x,
                            y,
                            width,
                            height,
                        })
                        .collect();
                    movement
                        .move_best(
                            &mut arena,
                            &mut spatial,
                            super::sized_move::SizedMoveRequest {
                                view,
                                node,
                                abductions: None,
                                obstacles: &obstacles,
                                fixed_origin: floor,
                                must_improve: improve,
                            },
                            &points,
                            cancellation.into(),
                            &mut work,
                        )
                        .map(|outcome| {
                            current = outcome.current_score;
                            ResultValue::SizedMove {
                                moved: outcome.moved,
                                exact: outcome.exact,
                                retained: outcome.current_score.map(|score| RetainedMoveScore {
                                    location: score.location,
                                    edge_length: score.edge_length,
                                    full: score.full,
                                }),
                            }
                        })
                        .map_err(super::GuardedOptimizerError::into_layout_error)
                }

                Query::SizedPoints {
                    node,
                    point,
                    floor,
                    minimize_self,
                    distance,
                    herd,
                } => {
                    if herd && arena.node_state[node].herd.is_none() {
                        let id = super::super::HerdId(arena.herd_records.len());
                        arena.herd_records.push(Default::default());
                        arena.node_state[node].herd = Some(id);
                    }
                    let request = super::candidates::SizedCandidateRequest {
                        view,
                        node,
                        median: point,
                        fixed_origin: floor,
                        nearest: distance,
                        minimize_self,
                    };
                    candidate_scratch
                        .generate(&arena, request, &mut work)
                        .map(|points| {
                            ResultValue::Points(
                                points.iter().map(|point| [point.x, point.y]).collect(),
                            )
                        })
                        .map_err(super::GuardedOptimizerError::into_layout_error)
                }

                Query::Nearest {
                    node,
                    point,
                    floor,
                    minimize_self,
                    checked,
                } => spatial
                    .closest_unoccupied(
                        &arena,
                        super::spatial_index::NearestPlacement {
                            view,
                            node,
                            median: point,
                            fixed_origin: floor,
                            minimize_self,
                        },
                        checked.then_some(&mut checked_offsets),
                        &mut work,
                    )
                    .map(|distance| ResultValue::Nearest {
                        distance,
                        checked: checked_offsets.len(),
                    })
                    .map_err(super::GuardedOptimizerError::into_layout_error),

                Query::BuildSpatial => spatial
                    .rebuild(&arena, view, &mut work)
                    .map(|()| ResultValue::None)
                    .map_err(super::GuardedOptimizerError::into_layout_error),
                Query::IndexedOccupation { point } => spatial
                    .is_occupied(&arena, view, point, &mut work)
                    .map(ResultValue::Occupation)
                    .map_err(super::GuardedOptimizerError::into_layout_error),
                Query::IndexedOverlap {
                    node,
                    point,
                    exclude,
                } => spatial
                    .does_overlap(&arena, node, point, &exclude, &mut work)
                    .map(ResultValue::Boolean)
                    .map_err(super::GuardedOptimizerError::into_layout_error),
                Query::IndexedCanMove { node, point } => spatial
                    .can_move(&arena, view, node, point, &mut work)
                    .map(ResultValue::Boolean)
                    .map_err(super::GuardedOptimizerError::into_layout_error),

                Query::SizedMedian {
                    node,
                    seed,
                    temperature,
                    replacements,
                } => {
                    let mut random = crate::go_rand::GoRand::new(seed);
                    let abductions = replacements
                        .into_iter()
                        .map(|(slot, [from, to])| {
                            let edge = arena
                                .ordered_graph
                                .edges
                                .get(slot)
                                .ok_or(Error::InvalidGraph)?;
                            Ok(super::super::SourceEdgeAbduction {
                                identity: super::super::SourceEdgeAbduction::new_identity(),
                                edge: slot,
                                original_from: from,
                                original_to: to,
                                current_from: Some(edge.from),
                                current_to: Some(edge.to),
                            })
                        })
                        .collect::<Result<Vec<_>, Error>>()?;
                    let mut scratch = super::sized_median::SizedMedianScratch::default();
                    (|| {
                        scratch.factor_children(node, &abductions, &mut work)?;
                        let position = scratch.candidate_point(
                            &arena,
                            super::sized_median::SizedMedianRequest {
                                view,
                                node,
                                abductions: &abductions,
                                temperature,
                            },
                            &mut random,
                            &mut work,
                        )?;
                        Ok(ResultValue::SizedMedian {
                            position,
                            children: scratch.protruding,
                            next_random: random.int63().to_string(),
                        })
                    })()
                    .map_err(super::GuardedOptimizerError::into_layout_error)
                }

                Query::CanMove {
                    node,
                    point,
                    include_sizes,
                } => arena
                    .optimizer_can_move(node, point, include_sizes, &mut work)
                    .map(ResultValue::Boolean),
                Query::FixedOrigin { container } => arena
                    .optimizer_fixed_origin(view, container, &mut work)
                    .map(|point| point.map_or(ResultValue::None, ResultValue::Origin)),
                Query::Charge {
                    node,
                    abductions,
                    include_sizes,
                } => arena
                    .charge_optimizer_scoring(node, abductions, include_sizes, &mut work)
                    .map(|()| ResultValue::None),
                Query::IsDescendant { node, container } => arena
                    .optimizer_is_descendant_of(Some(node), container, &mut work)
                    .map_err(super::GuardedOptimizerError::into_layout_error)
                    .map(ResultValue::Boolean),
                Query::SetupSizeless => arena
                    .prepare_sizeless_optimizer(view, cancellation)
                    .map_err(super::GuardedOptimizerError::into_layout_error)
                    .map(ResultValue::Admission),
                Query::SetupSized { container, abduct } => {
                    let abductions = abduct
                        .into_iter()
                        .map(|slot| {
                            let edge = arena
                                .ordered_graph
                                .edges
                                .get(slot)
                                .ok_or(Error::InvalidGraph)?;
                            Ok(super::super::SourceEdgeAbduction {
                                identity: super::super::SourceEdgeAbduction::new_identity(),
                                edge: slot,
                                original_from: Some(edge.from),
                                original_to: None,
                                current_from: Some(edge.from),
                                current_to: Some(edge.to),
                            })
                        })
                        .collect::<Result<Vec<_>, Error>>()?;
                    arena
                        .prepare_sized_optimizer(view, container, &abductions, 0, cancellation)
                        .map_err(super::GuardedOptimizerError::into_layout_error)
                        .map(|origin| {
                            let requirements = arena
                                .view(view)
                                .nodes
                                .iter()
                                .map(|&slot| {
                                    let mut rows = arena.node_state[slot]
                                        .long_distance_neighbors
                                        .iter()
                                        .map(|(&peer, item)| {
                                            (peer, item.edge_count, item.max_width, item.max_height)
                                        })
                                        .collect::<Vec<_>>();
                                    rows.sort_unstable_by_key(|row| row.0);
                                    rows
                                })
                                .collect();
                            ResultValue::SizedSetup {
                                origin,
                                requirements,
                            }
                        })
                }
                Query::CanOptimize { node } => arena
                    .optimizer_can_optimize_sizeless(view, node, &mut work)
                    .map_err(super::GuardedOptimizerError::into_layout_error)
                    .map(ResultValue::Boolean),
                Query::Move { node, point } => arena
                    .optimizer_move_node_abs(node, point, &mut work)
                    .map(|()| ResultValue::None),
            };
            used = work.used();
            values.push(answer?);
        }
        Ok(())
    })();
    Ok(Capture {
        positions: arena
            .node_state
            .iter()
            .map(|state| state.top_left)
            .collect(),
        values,
        work: used,
        polls: polls.get(),
        checked_offsets: checked_offsets
            .points()
            .iter()
            .map(|point| [point.x, point.y])
            .collect(),
        failure: match result {
            Ok(()) => None,
            Err(Error::Cancelled) => Some("cancelled"),
            Err(Error::WorkLimit) => Some("limit"),
            Err(Error::InvalidGraph) => Some("invalid"),
            Err(Error::UnsupportedGraph) => Some("unsupported"),
            Err(error) => return Err(error),
        },
    })
}
