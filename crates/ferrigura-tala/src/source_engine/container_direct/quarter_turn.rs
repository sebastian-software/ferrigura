// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/container_orientation.go.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use super::{OrientationContext, OrientationTrial, directed_endpoints, horizontal};
use crate::layout_graph::bounds::bounding_box_values;
use crate::layout_graph::{
    Arrangement, Direction,
    source_views::{
        CandidateRejection, GraphArena, PlacementCandidate, PlacementOperationError,
        PlacementTransactionOptions, ViewId,
    },
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{QuarterTurnScenario, quarter_turn_checkpoint};

const MAX_GRAPH_SIZE: f64 = 30_000.0;
const FLOW_EPSILON: f64 = 1e-9;

#[derive(Clone, Copy)]
pub(crate) struct InteriorScope {
    pub(crate) view: ViewId,
    pub(crate) root: Option<usize>,
    pub(crate) has_ancestor_obstacles: bool,
    pub(crate) orientation: OrientationContext,
}

pub(crate) use crate::layout_graph::source_views::compaction::CompactionAxis as TransitionAxis;

#[derive(Clone, Copy)]
pub(crate) enum CompactionBoundary {
    Before,
    After,
}

pub(crate) trait TransitionObserver {
    fn observe(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        axis: TransitionAxis,
        boundary: CompactionBoundary,
    ) -> Result<(), Error>;
}

impl<F> TransitionObserver for F
where
    F: FnMut(&GraphArena, ViewId, TransitionAxis, CompactionBoundary) -> Result<(), Error>,
{
    fn observe(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        axis: TransitionAxis,
        boundary: CompactionBoundary,
    ) -> Result<(), Error> {
        self(arena, view, axis, boundary)
    }
}

#[derive(Clone, Copy, Default)]
struct Flow {
    x: f64,
    y: f64,
    across: f64,
    along: f64,
}

struct Turn {
    root: usize,
    view: ViewId,
    local: HashSet<usize>,
    horizontal: bool,
    negative: bool,
    sign: f64,
    forward: f64,
}

pub(crate) fn orient_source_interior(
    arena: &mut GraphArena,
    scope: InteriorScope,
    mut trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
    transactions: &mut WorkGuard<'_>,
    mut observe: Option<&mut dyn TransitionObserver>,
) -> Result<bool, Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    let Some((turn, mut work)) = prepare_turn(arena, scope, trial.as_deref_mut(), cancellation)?
    else {
        return Ok(false);
    };
    let before = footprint(arena, turn.view, turn.root)?;
    let mut transaction = arena.begin_placement_transaction(
        turn.view,
        PlacementTransactionOptions {
            ignore_container_escape: true,
            ..PlacementTransactionOptions::default()
        },
        transactions,
    )?;
    let result = transaction.commit_operations(
        arena,
        cancellation,
        transactions,
        [|arena: &mut GraphArena, _: &mut WorkGuard<'_>| {
            turn.rotate(arena, &mut work)?;
            turn.compact(arena, cancellation, &mut observe)?;
            turn.validate(arena, before, &mut work)?;
            Ok(())
        }],
    )?;
    if result == PlacementCandidate::Accepted {
        if turn.horizontal
            && let Some(trial) = trial
        {
            trial.source_eligible = true;
        }
        Ok(true)
    } else {
        Ok(false)
    }
}

fn prepare_turn<'a>(
    arena: &GraphArena,
    scope: InteriorScope,
    trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'a>,
) -> Result<Option<(Turn, WorkGuard<'a>)>, Error> {
    let Some(root) = scope.root else {
        return Ok(None);
    };
    let graph = arena.view(scope.view);
    let body = &arena.ordered_graph.nodes[root];
    let state = &arena.node_state[root];
    if scope.orientation.disabled
        || !(3..=16).contains(&graph.nodes.len())
        || scope.has_ancestor_obstacles
        || body.fixed_top_left.is_some()
        || state.cluster.is_some()
        || state.sequence.is_some()
        || state.force_hierarchy
        || state
            .graph
            .is_some_and(|owner| arena.directions(owner).contains_key(&Some(root)))
    {
        return Ok(None);
    }
    let Some(&direction) = arena
        .directions(scope.view)
        .get(&arena.owning_container(root))
    else {
        return Ok(None);
    };
    let is_horizontal = horizontal(direction);
    if (is_horizontal && trial.is_none()) || body.incident_edges.len() < 3 {
        return Ok(None);
    }
    let mut work = WorkGuard::new(cancellation, "ContainerOrientation", MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    let mut destinations = HashSet::new();
    for &edge in &body.incident_edges {
        work.step().map_err(WorkError::into_layout_error)?;
        let Some([from, to]) = directed_endpoints(&arena.ordered_graph.edges[edge]) else {
            return Ok(None);
        };
        if from != root || to == root {
            return Ok(None);
        }
        destinations.insert(to);
    }
    if destinations.len() < 2 {
        return Ok(None);
    }

    let mut local = HashSet::with_capacity(graph.nodes.len());
    for &node in &graph.nodes {
        let body = &arena.ordered_graph.nodes[node];
        let state = &arena.node_state[node];
        if state.is_container
            || state.hierarchy.is_some()
            || body.fixed_top_left.is_some()
            || state.sequence.is_some()
            || arena.trees(scope.view).contains_key(&Some(node))
            || arena.sequences(scope.view).contains_key(&node)
            || state.herd.is_some()
            || state
                .loop_offsets
                .is_some_and(|offsets| offsets.iter().any(|&value| value > 0.0))
        {
            return Ok(None);
        }
        local.insert(node);
    }
    if graph.nodes.iter().any(|&node| {
        arena.node_state[node]
            .nears
            .iter()
            .any(|near| !local.contains(near))
    }) {
        return Ok(None);
    }

    let initial = interior_flow(arena, scope.view, &local, &mut work)?;
    let (across, along, transverse, forward) = if is_horizontal {
        (initial.along, initial.across, initial.y, initial.x)
    } else {
        (initial.across, initial.along, initial.x, initial.y)
    };
    if across <= along + FLOW_EPSILON || transverse.abs() <= FLOW_EPSILON {
        return Ok(None);
    }
    if is_horizontal
        && let Some(trial) = trial
        && !trial.turn_sources
    {
        trial.source_eligible = true;
        work.finish().map_err(WorkError::into_layout_error)?;
        return Ok(None);
    }
    let negative = matches!(direction, Direction::Top | Direction::Left);
    let mut sign = if (transverse < 0.0) != negative {
        -1.0
    } else {
        1.0
    };
    if is_horizontal {
        sign = -sign;
    }
    Ok(Some((
        Turn {
            root,
            view: scope.view,
            local,
            horizontal: is_horizontal,
            negative,
            sign,
            forward,
        },
        work,
    )))
}

impl Turn {
    fn rotate(&self, arena: &mut GraphArena, work: &mut WorkGuard<'_>) -> Result<(), Error> {
        let centers = arena
            .view(self.view)
            .nodes
            .iter()
            .map(|&node| center(arena, node).map(|position| (node, position)))
            .collect::<Result<Vec<_>, _>>()?;
        for (node, point) in centers {
            work.step().map_err(WorkError::into_layout_error)?;
            if let Some(&cluster) = arena.clusters(self.view).get(&node) {
                let record = &arena.cluster_records[cluster.0];
                let arrangement = if record.arrangement == Some(Arrangement::Row) {
                    Arrangement::Column
                } else {
                    Arrangement::Row
                };
                let padding = arena.cluster_padding_between(&record.nodes, arrangement, true)?;
                let record = &mut arena.cluster_records[cluster.0];
                record.arrangement = Some(arrangement);
                record.desired_arrangement = Some(arrangement);
                record.padding = padding;
                let cluster = *arena
                    .clusters(self.view)
                    .get(&node)
                    .ok_or(Error::InvalidGraph)?;
                arena.resize_cluster_geometry(cluster)?;
            }
            let body = &arena.ordered_graph.nodes[node];
            arena.node_state[node].top_left = Some(Point {
                x: (-self.sign * point.y - body.width / 2.0).round(),
                y: (self.sign * point.x - body.height / 2.0).round(),
            });
        }
        arena.sync_nested_geometry(self.view)
    }

    fn compact(
        &self,
        arena: &mut GraphArena,
        cancellation: Cancellation<'_>,
        observe: &mut Option<&mut dyn TransitionObserver>,
    ) -> Result<(), Error> {
        let cell = arena.view(self.view).cell_size;
        arena.view_mut(self.view).cell_size = 1.0;
        let result = catch_unwind(AssertUnwindSafe(|| {
            for axis in [TransitionAxis::Horizontal, TransitionAxis::Vertical] {
                if let Some(observe) = observe {
                    observe.observe(arena, self.view, axis, CompactionBoundary::Before)?;
                }
                arena.compact_source_transition(self.view, axis, true, 1.0, cancellation)?;
                if let Some(observe) = observe {
                    observe.observe(arena, self.view, axis, CompactionBoundary::After)?;
                }
            }
            arena.sync_nested_geometry(self.view)
        }));
        arena.view_mut(self.view).cell_size = cell;
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn validate(
        &self,
        arena: &GraphArena,
        before: [f64; 2],
        work: &mut WorkGuard<'_>,
    ) -> Result<(), PlacementOperationError> {
        let (min, max) =
            bounding_box_values(&arena.view(self.view).nodes, |node| arena.bounds_node(node))
                .map_err(|error| error.into_layout_error())?;
        let [width, height] = footprint(arena, self.view, self.root)?;
        if max.x - min.x > MAX_GRAPH_SIZE
            || max.y - min.y > MAX_GRAPH_SIZE
            || !(0.0..=MAX_GRAPH_SIZE).contains(&width)
            || !(0.0..=MAX_GRAPH_SIZE).contains(&height)
            || width * height > 2.0 * before[0] * before[1]
        {
            return Err(CandidateRejection::NonImproving.into());
        }
        let after = interior_flow(arena, self.view, &self.local, work)?;
        let after_forward = if self.horizontal { after.x } else { after.y };
        let sign = if self.negative { -1.0 } else { 1.0 };
        if sign * after_forward <= sign * self.forward + FLOW_EPSILON {
            return Err(CandidateRejection::NonImproving.into());
        }
        work.finish().map_err(WorkError::into_layout_error)?;
        Ok(())
    }
}

fn footprint(arena: &GraphArena, view: ViewId, root: usize) -> Result<[f64; 2], Error> {
    let [min, max] = arena.frame_fit_bounds(root, &arena.view(view).nodes)?;
    let padding = arena.container_padding(view, Some(root), false);
    Ok(arena.fitted_dimensions(root, [max.x - min.x, max.y - min.y], padding))
}

fn center(arena: &GraphArena, node: usize) -> Result<Point, Error> {
    let at = arena.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
    let body = &arena.ordered_graph.nodes[node];
    Ok(Point {
        x: at.x + body.width / 2.0,
        y: at.y + body.height / 2.0,
    })
}

fn interior_flow(
    arena: &GraphArena,
    view: ViewId,
    local: &HashSet<usize>,
    work: &mut WorkGuard<'_>,
) -> Result<Flow, Error> {
    let mut flow = Flow::default();
    let mut seen = HashSet::new();
    for &edge in &arena.view(view).edges {
        work.step().map_err(WorkError::into_layout_error)?;
        let Some([from, to]) = directed_endpoints(&arena.ordered_graph.edges[edge]) else {
            continue;
        };
        if from == to || !local.contains(&from) || !local.contains(&to) || !seen.insert([from, to])
        {
            continue;
        }
        let a = center(arena, from)?;
        let b = center(arena, to)?;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.abs() + dy.abs();
        if length > 0.0 {
            flow.x += dx / length;
            flow.across += dx.abs() / length;
            flow.y += dy / length;
            flow.along += dy.abs() / length;
        }
    }
    work.finish().map_err(WorkError::into_layout_error)?;
    Ok(flow)
}
