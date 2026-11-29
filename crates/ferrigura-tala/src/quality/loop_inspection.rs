// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/quality/{loop_inspection,inspection_geometry,inspection_labels,crossings}.go.

use crate::Error;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::limits::Cancellation;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::inspection::enters;
use super::labels::is_descendant;
use super::routes::classify_crossing;
use super::{
    Box, EVALUATION_LIMIT, EvaluationError, PositionedEdge, PositionedGraph, Work, validate,
};
use crate::layout_graph::geometry::{box_covers as covers, boxes_overlap as overlaps};

const MAX_COLLISION_PAIRS: usize = 4_096;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopNode {
    pub id: i64,
    pub rectangular: bool,
    pub invisible: bool,
    pub has_loop_offsets: bool,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoopEdge {
    pub id: i64,
    pub invisible: bool,
    pub curved: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
enum Part {
    NodeBody,
    NodeText,
    NodeIcon,
    EdgeRoute,
    EdgeText,
    SourceText,
    TargetText,
    InteriorRoute,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Item {
    id: i64,
    part: Part,
}

impl Item {
    fn new(id: i64, part: Part) -> Self {
        Self { id, part }
    }
}

/// Collision multiplicities by the identities of both painted pieces.
#[derive(Debug, Default)]
pub struct LoopInspection {
    pairs: BTreeMap<[Item; 2], i64>,
    conflicts: i64,
    incomplete: bool,
    work: u64,
}

impl LoopInspection {
    fn add(&mut self, a: Item, b: Item, count: i64, concerns_loop: bool) {
        if count == 0 || self.incomplete {
            return;
        }
        let mut pair = [a, b];
        pair.sort_unstable();
        if self.pairs.len() == MAX_COLLISION_PAIRS && !self.pairs.contains_key(&pair) {
            self.incomplete = true;
            self.conflicts = 0;
            return;
        }
        *self.pairs.entry(pair).or_default() += count;
        if concerns_loop {
            self.conflicts += count;
        }
    }

    /// Returns the conflicts that can trigger a loop clearance trial.
    #[must_use]
    pub const fn conflicts(&self) -> i64 {
        self.conflicts
    }

    /// Requires the candidate to remove a loop conflict and keep existing clearances.
    #[must_use]
    pub fn improves(&self, before: &Self) -> bool {
        self.conflicts < before.conflicts && self.preserves(before)
    }

    /// Checks that each individual obstacle pair is no worse than before.
    #[must_use]
    pub fn preserves(&self, before: &Self) -> bool {
        !self.incomplete
            && !before.incomplete
            && self
                .pairs
                .iter()
                .all(|(pair, count)| *count <= before.pairs.get(pair).copied().unwrap_or(0))
    }

    /// Serializes a stable representation of the collision pairs for oracle comparison.
    #[must_use]
    pub fn checkpoint(&self) -> impl Serialize + '_ {
        #[derive(Serialize)]
        struct Checkpoint<'a> {
            pairs: Vec<(&'a [Item; 2], i64)>,
            conflicts: i64,
            incomplete: bool,
            work: u64,
        }

        Checkpoint {
            pairs: self
                .pairs
                .iter()
                .map(|(pair, &count)| (pair, count))
                .collect(),
            conflicts: self.conflicts,
            incomplete: self.incomplete,
            work: self.work,
        }
    }
}

/// Inspects an actual positioned candidate. Node and edge metadata is in
/// positioned graph order and retains the authored stable entity identities.
///
/// # Errors
/// Returns malformed inventory, invalid geometry, resource exhaustion, or cancellation.
pub fn inspect_loop_clearance(
    graph: &PositionedGraph,
    nodes: &[LoopNode],
    edges: &[LoopEdge],
    cancelled: Option<&dyn Fn() -> bool>,
) -> Result<LoopInspection, EvaluationError> {
    if nodes.len() != graph.nodes.len() || edges.len() != graph.edges.len() {
        return Err(EvaluationError::InvalidGeometry);
    }
    let mut issues = LoopInspection::default();
    for edge in edges {
        if cancelled.is_some_and(|cancel| cancel()) {
            return Err(EvaluationError::Cancelled);
        }
        if !edge.invisible && edge.curved {
            issues.incomplete = true;
            return Ok(issues);
        }
    }
    validate(graph)?;
    let mut work = Work::new(cancelled, EVALUATION_LIMIT)?;
    run_inspection(graph, nodes, edges, issues, &mut work)
}

pub(crate) fn inspect_source_loop_clearance(
    arena: &GraphArena,
    view: ViewId,
    cancellation: Cancellation<'_>,
) -> Result<LoopInspection, Error> {
    let graph = arena.view(view);
    let cancelled = || cancellation.reason().is_some();
    let mut edges = Vec::with_capacity(graph.edges.len());
    for &slot in &graph.edges {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let edge = &arena.ordered_graph.edges[slot];
        let invisible = arena
            .sequence_edge_facts
            .get(&slot)
            .is_some_and(|state| state.invisible);
        if !invisible && edge.is_curve {
            return Ok(LoopInspection {
                incomplete: true,
                ..LoopInspection::default()
            });
        }
        edges.push(LoopEdge {
            id: edge.id,
            invisible,
            curved: edge.is_curve,
        });
    }
    arena.validate_source_positioned_selection(view, &[], "Inspect", cancellation)?;
    let stride = if matches!(cancellation, Cancellation::Signal(_)) {
        1024
    } else {
        64
    };
    let mut work = Work::new_with_stride(Some(&cancelled), EVALUATION_LIMIT, stride)
        .map_err(EvaluationError::into_layout_error)?;
    let (mut positioned, _) = arena.source_quality_layout(view)?;
    let nodes = graph
        .nodes
        .iter()
        .zip(&mut positioned.nodes)
        .map(|(&slot, node)| {
            let state = &arena.node_state[slot];
            if arena.label_position(slot) == Some(0) {
                node.label = None;
            }
            if arena
                .icon_position(slot)
                .is_some_and(|position| (1..=12).contains(&position))
            {
                node.outside_icon_reserve = node.icon;
            }
            LoopNode {
                id: arena.ordered_graph.nodes[slot].id,
                rectangular: arena.source_shape_kind(slot).is_rectangular(),
                invisible: state.invisible,
                has_loop_offsets: state.loop_offsets.is_some(),
            }
        })
        .collect::<Vec<_>>();
    run_inspection(
        &positioned,
        &nodes,
        &edges,
        LoopInspection::default(),
        &mut work,
    )
    .map_err(EvaluationError::into_layout_error)
}

fn run_inspection(
    graph: &PositionedGraph,
    nodes: &[LoopNode],
    edges: &[LoopEdge],
    mut issues: LoopInspection,
    work: &mut Work<'_>,
) -> Result<LoopInspection, EvaluationError> {
    measure_wires(graph, nodes, edges, work)?;
    let visible_edges: Vec<_> = edges
        .iter()
        .enumerate()
        .filter_map(|(index, edge)| (!edge.invisible).then_some(index))
        .collect();
    measure_crossings(graph, edges, &visible_edges, &mut issues, work)?;
    measure_geometry(graph, nodes, edges, &mut issues, work)?;
    measure_labels(graph, nodes, edges, &visible_edges, &mut issues, work)?;
    work.check()?;
    issues.work = work.used;
    Ok(issues)
}

fn measure_wires(
    graph: &PositionedGraph,
    nodes: &[LoopNode],
    edges: &[LoopEdge],
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    let mut scale = 0.0;
    let mut count = 0_u32;
    for (node, metadata) in graph.nodes.iter().zip(nodes) {
        work.step()?;
        if !node.is_container && !metadata.invisible {
            scale += (node.body.width + node.body.height) / 2.0;
            count += 1;
        }
    }
    let scale = (scale / f64::from(count.max(1))).max(1.0);
    let mut route_length = 0.0;
    let mut detour = 0.0;
    for (edge, metadata) in graph.edges.iter().zip(edges) {
        work.step()?;
        if metadata.invisible {
            continue;
        }
        let mut length = 0.0;
        for pair in edge.points.windows(2) {
            work.step()?;
            length += (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        }
        route_length += length / scale;
        if let [first, .., last] = edge.points.as_slice()
            && edge.source != edge.target
        {
            let direct = (last.x - first.x).abs() + (last.y - first.y).abs();
            detour += (length - direct).max(0.0) / scale.max(direct);
        }
    }
    if !route_length.is_finite() || !detour.is_finite() {
        return Err(EvaluationError::InvalidGeometry);
    }
    Ok(())
}

fn measure_crossings(
    graph: &PositionedGraph,
    edges: &[LoopEdge],
    visible: &[usize],
    issues: &mut LoopInspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    for (index, &first) in visible.iter().enumerate() {
        work.step()?;
        for &second in &visible[index + 1..] {
            work.step()?;
            let mut scored = 0;
            let mut interior = 0;
            for a in graph.edges[first].points.windows(2) {
                work.step()?;
                for b in graph.edges[second].points.windows(2) {
                    work.step()?;
                    let (crosses, through) = classify_crossing(a[0], a[1], b[0], b[1]);
                    scored += i64::from(crosses);
                    interior += i64::from(through);
                }
            }
            for (part, count) in [(Part::EdgeRoute, scored), (Part::InteriorRoute, interior)] {
                issues.add(
                    Item::new(edges[first].id, part),
                    Item::new(edges[second].id, part),
                    count,
                    false,
                );
            }
        }
    }
    Ok(())
}

fn measure_geometry(
    graph: &PositionedGraph,
    nodes: &[LoopNode],
    edges: &[LoopEdge],
    issues: &mut LoopInspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    for (index, (node, metadata)) in graph.nodes.iter().zip(nodes).enumerate() {
        work.step()?;
        if metadata.invisible {
            continue;
        }
        let body = Item::new(metadata.id, Part::NodeBody);
        for (other_index, (other, other_meta)) in
            graph.nodes.iter().zip(nodes).enumerate().skip(index + 1)
        {
            work.step()?;
            if !other_meta.invisible
                && overlaps(node.body, other.body, 0.0)
                && !is_descendant(graph, index, other_index, work)?
                && !is_descendant(graph, other_index, index, work)?
            {
                let trigger = metadata.rectangular
                    && other_meta.rectangular
                    && (metadata.has_loop_offsets || other_meta.has_loop_offsets);
                issues.add(body, Item::new(other_meta.id, Part::NodeBody), 1, trigger);
            }
        }
        for (edge, edge_meta) in graph.edges.iter().zip(edges) {
            work.step()?;
            if edge_meta.invisible
                || endpoint_ancestor(graph, edge, index, work)?
                    && index != edge.source
                    && index != edge.target
            {
                continue;
            }
            for (segment, pair) in edge.points.windows(2).enumerate() {
                work.step()?;
                if (segment == 0 && edge.source == index)
                    || (segment + 2 == edge.points.len() && edge.target == index)
                {
                    continue;
                }
                if enters(node.body, pair[0], pair[1]) {
                    let trigger = metadata.rectangular
                        && (edge.source == edge.target || metadata.has_loop_offsets);
                    issues.add(body, Item::new(edge_meta.id, Part::EdgeRoute), 1, trigger);
                    break;
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Owner {
    Node(usize),
    Edge(usize),
}

struct Caption {
    item: Item,
    owner: Owner,
    box_: Box,
    on_loop: bool,
}

fn measure_labels(
    graph: &PositionedGraph,
    nodes: &[LoopNode],
    edges: &[LoopEdge],
    visible: &[usize],
    issues: &mut LoopInspection,
    work: &mut Work<'_>,
) -> Result<(), EvaluationError> {
    work.step()?;
    let mut captions = Vec::new();
    for (index, (node, metadata)) in graph.nodes.iter().zip(nodes).enumerate() {
        work.step()?;
        if metadata.invisible {
            continue;
        }
        for (part, bounds, outside) in [
            (Part::NodeText, node.label, node.outside_label),
            (
                Part::NodeIcon,
                node.icon,
                node.outside_icon_reserve.is_some(),
            ),
        ] {
            if let Some(bounds) = bounds {
                if outside {
                    work.add(4 * nodes.len())?;
                }
                if bounds.width > 0.0 && bounds.height > 0.0 {
                    captions.push(Caption {
                        item: Item::new(metadata.id, part),
                        owner: Owner::Node(index),
                        box_: bounds,
                        on_loop: metadata.has_loop_offsets,
                    });
                }
            }
        }
    }
    for (index, (edge, metadata)) in graph.edges.iter().zip(edges).enumerate() {
        work.step()?;
        if metadata.invisible || edge.points.len() < 2 {
            continue;
        }
        for (part, bounds) in [
            (
                Part::EdgeText,
                edge.label.filter(|_| edge.label_is_positioned),
            ),
            (Part::SourceText, edge.source_arrowhead_label),
            (Part::TargetText, edge.target_arrowhead_label),
        ] {
            if let Some(bounds) = bounds {
                work.add(edge.points.len())?;
                if bounds.width > 0.0 && bounds.height > 0.0 {
                    captions.push(Caption {
                        item: Item::new(metadata.id, part),
                        owner: Owner::Edge(index),
                        box_: bounds,
                        on_loop: edge.source == edge.target,
                    });
                }
            }
        }
    }
    for (index, caption) in captions.iter().enumerate() {
        work.step()?;
        for other in &captions[..index] {
            work.step()?;
            if overlaps(caption.box_, other.box_, 0.0) {
                issues.add(
                    caption.item,
                    other.item,
                    1,
                    caption.on_loop || other.on_loop,
                );
            }
        }
        for (index, (node, metadata)) in graph.nodes.iter().zip(nodes).enumerate() {
            work.step()?;
            if metadata.invisible || !overlaps(caption.box_, node.body, 0.0) {
                continue;
            }
            let ancestor = match caption.owner {
                Owner::Node(owner) => is_descendant(graph, owner, index, work)?,
                Owner::Edge(owner) => {
                    let edge = &graph.edges[owner];
                    endpoint_ancestor(graph, edge, index, work)?
                        && index != edge.source
                        && index != edge.target
                }
            };
            if !ancestor || !covers(node.body, caption.box_) {
                let trigger =
                    metadata.rectangular && (caption.on_loop || metadata.has_loop_offsets);
                issues.add(
                    caption.item,
                    Item::new(metadata.id, Part::NodeBody),
                    1,
                    trigger,
                );
            }
        }
        for &index in visible {
            work.step()?;
            if matches!(caption.owner, Owner::Edge(owner) if owner == index) {
                continue;
            }
            let edge = &graph.edges[index];
            for pair in edge.points.windows(2) {
                work.step()?;
                if enters(caption.box_, pair[0], pair[1]) {
                    issues.add(
                        caption.item,
                        Item::new(edges[index].id, Part::EdgeRoute),
                        1,
                        caption.on_loop || edge.source == edge.target,
                    );
                    break;
                }
            }
        }
    }
    Ok(())
}

fn endpoint_ancestor(
    graph: &PositionedGraph,
    edge: &PositionedEdge,
    node: usize,
    work: &mut Work<'_>,
) -> Result<bool, EvaluationError> {
    Ok(is_descendant(graph, edge.source, node, work)?
        || is_descendant(graph, edge.target, node, work)?)
}

#[cfg(test)]
mod tests;
