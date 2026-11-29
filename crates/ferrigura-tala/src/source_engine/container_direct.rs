// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{direct,container_orientation}.go.

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::Error;
use crate::layout_graph::{
    Direction, LayoutEdge,
    source_views::{GraphArena, ViewId},
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

mod mirror;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
pub(crate) mod quarter_turn;
pub(crate) use mirror::{direct_component, mirror_axes};
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{ContainerDirectScenario, container_direct_checkpoint};

#[derive(Clone, Copy, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OrientationTrial {
    pub(crate) turn_sources: bool,
    pub(crate) source_eligible: bool,
    pub(crate) distinct_directions: bool,
    pub(crate) direction_eligible: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct OrientationContext {
    pub(crate) disabled: bool,
}

impl OrientationContext {
    /// Evaluates the whole source edge slice once, including loops retained by
    /// a hidden group member before child views are localized.
    pub(crate) fn preflight(
        arena: &GraphArena,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<Self, Error> {
        let mut guard = WorkGuard::new(
            cancellation,
            "ContainerOrientationPreflight",
            MAX_ENGINE_WORK_UNITS,
        )
        .map_err(WorkError::into_layout_error)?;
        for &edge in &arena.view(view).edges {
            guard.step().map_err(WorkError::into_layout_error)?;
            let body = &arena.ordered_graph.edges[edge];
            if body.from == body.to {
                return Ok(Self { disabled: true });
            }
        }
        guard.finish().map_err(WorkError::into_layout_error)?;
        Ok(Self { disabled: false })
    }
}

/// Geographic order is part of the upstream stable tie break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    right: usize,
    bottom: usize,
    left: usize,
    top: usize,
}

impl Counts {
    fn record(&mut self, arena: &GraphArena, [from, to]: [usize; 2]) {
        let (Some(a), Some(b)) = (
            arena.node_state[from].top_left,
            arena.node_state[to].top_left,
        ) else {
            return;
        };
        let first = &arena.ordered_graph.nodes[from];
        let second = &arena.ordered_graph.nodes[to];
        self.right += usize::from(a.x + first.width < b.x);
        self.bottom += usize::from(a.y + first.height < b.y);
        self.left += usize::from(b.x + second.width < a.x);
        self.top += usize::from(b.y + second.height < a.y);
    }

    fn transforms_to(self, preferred: Option<Direction>) -> [bool; 2] {
        use Direction::{Bottom, Left, Right, Top};

        let mut votes = [
            (Right, self.right),
            (Bottom, self.bottom),
            (Left, self.left),
            (Top, self.top),
        ];
        votes.sort_by(|&a, &b| compare_votes(a, b, preferred));
        let [primary, second, third, last] = votes;
        let secondary = if second.0 == opposite(primary.0) {
            third
        } else {
            second
        };
        let target = [
            preferred.filter(|&d| horizontal(d)).unwrap_or(Right),
            preferred.filter(|&d| !horizontal(d)).unwrap_or(Bottom),
        ];
        let mut axes = [false; 2];
        let axis = usize::from(!horizontal(primary.0));
        axes[axis] = primary.0 != target[axis];
        if secondary.1 > last.1 {
            let axis = usize::from(!horizontal(secondary.0));
            axes[axis] = secondary.0 != target[axis];
        }
        axes
    }

    fn contested(self, direction: Direction) -> bool {
        if horizontal(direction) {
            self.left > 0 && self.right > 0
        } else {
            self.top > 0 && self.bottom > 0
        }
    }
}

fn compare_votes(
    a: (Direction, usize),
    b: (Direction, usize),
    preferred: Option<Direction>,
) -> Ordering {
    b.1.cmp(&a.1)
        .then_with(|| (Some(b.0) == preferred).cmp(&(Some(a.0) == preferred)))
}

pub(super) fn opposite(direction: Direction) -> Direction {
    use Direction::{Bottom, Left, Right, Top};
    match direction {
        Right => Left,
        Left => Right,
        Top => Bottom,
        Bottom => Top,
    }
}

pub(super) fn horizontal(direction: Direction) -> bool {
    matches!(direction, Direction::Left | Direction::Right)
}

pub(super) fn directed_endpoints(edge: &LayoutEdge) -> Option<[usize; 2]> {
    match (edge.source_arrow, edge.target_arrow) {
        (false, true) => Some([edge.from, edge.to]),
        (true, false) => Some([edge.to, edge.from]),
        _ => None,
    }
}

fn container_counts(
    arena: &GraphArena,
    view: ViewId,
    container: Option<usize>,
) -> (Counts, Vec<usize>) {
    let mut counts = Counts::default();
    let mut seen = HashSet::new();
    let mut counted = Vec::new();
    for &node in arena.containers(view).get(&container).into_iter().flatten() {
        if arena.node_state[node].graph != Some(view) {
            continue;
        }
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            if seen.insert(edge) {
                counted.push(edge);
                if let Some(pair) = directed_endpoints(&arena.ordered_graph.edges[edge]) {
                    counts.record(arena, pair);
                }
            }
        }
    }
    (counts, counted)
}

fn distinct_counts(
    arena: &GraphArena,
    counted: &[usize],
    cancellation: Cancellation<'_>,
) -> Result<Counts, Error> {
    let mut guard = WorkGuard::new(
        cancellation,
        "DistinctEdgeDirections",
        crate::layout_graph::MAX_EDGES as i64,
    )
    .map_err(WorkError::into_layout_error)?;
    let mut counts = Counts::default();
    let mut seen = HashSet::new();
    for &slot in counted {
        guard.step().map_err(WorkError::into_layout_error)?;
        let Some(pair) = directed_endpoints(&arena.ordered_graph.edges[slot]) else {
            continue;
        };
        let invisible = arena
            .sequence_edge_facts
            .get(&slot)
            .is_some_and(|facts| facts.invisible);
        if invisible || seen.insert(pair) {
            counts.record(arena, pair);
        }
    }
    guard.finish().map_err(WorkError::into_layout_error)?;
    Ok(counts)
}

fn has_fixed_descendant(arena: &GraphArena, node: usize) -> bool {
    if arena.ordered_graph.nodes[node].fixed_top_left.is_some() {
        return true;
    }
    let state = &arena.node_state[node];
    let Some(graph) = state.graph else {
        return false;
    };
    if state.is_container
        && arena
            .containers(graph)
            .get(&Some(node))
            .is_some_and(|children| {
                children
                    .iter()
                    .any(|&child| has_fixed_descendant(arena, child))
            })
    {
        return true;
    }
    let members = if state.is_cluster_vessel {
        arena
            .clusters(graph)
            .get(&node)
            .map(|id| &arena.cluster_records[id.0].nodes)
    } else {
        arena
            .sequences(graph)
            .get(&node)
            .map(|id| &arena.sequence_records[id.0].nodes)
    };
    members.is_some_and(|children| {
        children
            .iter()
            .any(|&child| has_fixed_descendant(arena, child))
    })
}

pub(crate) fn direct_axes(
    arena: &GraphArena,
    view: ViewId,
    container: Option<usize>,
    trial: Option<&mut OrientationTrial>,
    cancellation: Cancellation<'_>,
) -> Result<[bool; 2], Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    let nodes = &arena.view(view).nodes;
    let Some(&first) = nodes.first() else {
        return Ok([false; 2]);
    };
    if arena.node_state[first].hierarchy.is_some() {
        return Ok([false; 2]);
    }
    for &node in nodes {
        if has_fixed_descendant(arena, node)
            || [
                arena.sequences(view).get(&node).copied(),
                arena.node_state[node].sequence,
            ]
            .into_iter()
            .flatten()
            .any(|id| !arena.sequence_records[id.0].abductions.is_empty())
        {
            return Ok([false; 2]);
        }
    }

    let preferred = arena.directions(view).get(&container).copied();
    let (counts, counted) = container_counts(arena, view, container);
    let mut axes = counts.transforms_to(preferred);
    if let (Some(trial), Some(preferred)) = (trial, preferred)
        && (trial.distinct_directions || !trial.direction_eligible)
        && (counted.len() >= nodes.len())
        && counts.contested(preferred)
    {
        let alternative =
            distinct_counts(arena, &counted, cancellation)?.transforms_to(Some(preferred));
        let axis = usize::from(!horizontal(preferred));
        if alternative[axis] != axes[axis] {
            trial.direction_eligible = true;
            if trial.distinct_directions {
                axes = alternative;
            }
        }
    }
    Ok(axes)
}
