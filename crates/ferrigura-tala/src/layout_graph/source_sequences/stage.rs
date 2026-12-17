// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/sequences.go.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use super::{
    StepGraph, StepNode, StepPresentation, StepTransition, build_sequence_geometry,
    compatible_step_geometry, identify_sequences,
};
use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::{
    Endpoint, GraphArena, NodeState, SequenceId, SequenceView, SnapshotError, SourceEdgeAbduction,
    ViewId,
};
use crate::layout_graph::{Direction, LayoutNode, Shape};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

#[cfg(test)]
mod edge_contract;

enum SequenceStageError {
    Snapshot(SnapshotError),
    Mutation(Error),
}

impl From<SnapshotError> for SequenceStageError {
    fn from(error: SnapshotError) -> Self {
        Self::Snapshot(error)
    }
}

type ChildIndex = HashMap<usize, Option<usize>>;

/// Executes AddSequences on the current graph view. The pipeline RNG and
/// consumed work intentionally outlive a rollback.
pub(crate) fn add_sequences(
    arena: &mut GraphArena,
    view: ViewId,
    random: &mut GoRand,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    arena
        .validate_source_view(view, cancellation, "AddSequences")
        .map_err(|error| error.into_layout_error())?;
    let mut work = WorkGuard::new(cancellation, "AddSequences", MAX_ENGINE_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    arena
        .topology_transaction(view, &mut work, |arena, work| {
            add_sequences_guarded(arena, view, random, work).map_err(SequenceStageError::Mutation)
        })
        .map_err(|error| match error {
            SequenceStageError::Snapshot(error) => error.into_layout_error(),
            SequenceStageError::Mutation(error) => error,
        })
}

fn add_sequences_guarded(
    arena: &mut GraphArena,
    view: ViewId,
    random: &mut GoRand,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut active = HashSet::with_capacity(arena.view(view).nodes.len());
    let mut reserved = HashSet::new();
    for &node in &arena.view(view).nodes {
        tick(work)?;
        active.insert(node);
        reserved.insert(arena.ordered_graph.nodes[node].id);
    }
    for (&vessel, &cluster) in arena.clusters(view) {
        tick(work)?;
        reserved.insert(arena.ordered_graph.nodes[vessel].id);
        for &node in &arena.cluster_records[cluster.0].nodes {
            tick(work)?;
            reserved.insert(arena.ordered_graph.nodes[node].id);
        }
    }
    for (&vessel, &sequence) in arena.sequences(view) {
        tick(work)?;
        reserved.insert(arena.ordered_graph.nodes[vessel].id);
        for &node in &arena.sequence_records[sequence.0].nodes {
            tick(work)?;
            reserved.insert(arena.ordered_graph.nodes[node].id);
        }
    }

    let mut remembered = HashMap::<Option<usize>, Vec<Vec<usize>>>::new();
    let mut remembered_ids = HashMap::new();
    let mut indices = HashMap::new();
    let mut ordered_vessels: Vec<_> = arena
        .sequences(view)
        .iter()
        .map(|(&vessel, &id)| (vessel, id))
        .collect();
    ordered_vessels.sort_by_key(|&(vessel, _)| arena.ordered_graph.nodes[vessel].id);
    for (vessel, id) in ordered_vessels {
        tick(work)?;
        let sequence = &arena.sequence_records[id.0];
        let child_index = index_children(arena, view, sequence.container, &mut indices, work)?;
        if valid_remembered(arena, view, (vessel, id), &active, child_index, work)? {
            remembered
                .entry(sequence.container)
                .or_default()
                .push(sequence.nodes.to_vec());
            remembered_ids.insert(sequence.nodes[0], arena.ordered_graph.nodes[vessel].id);
        } else {
            for &node in &sequence.nodes {
                tick(work)?;
                if arena.node_state[node].sequence == Some(id) {
                    arena.node_state[node].sequence = None;
                }
            }
        }
    }
    arena.replace_sequences(view, Default::default());
    #[cfg(test)]
    tests::guard_tests::checkpoint(tests::guard_tests::Phase::Cleared);

    let containers = arena.container_rdfs_order(view, None, || tick(work))?;
    for container in containers
        .into_iter()
        .map(Some)
        .chain(std::iter::once(None))
    {
        tick(work)?;
        let graph = Discovery {
            arena,
            active: &active,
        };
        let mut groups = identify_sequences(
            &graph,
            children(arena, view, container),
            work,
            &|steps, work| compatible_step_geometry(&presentations(arena, steps), work),
        )?;
        groups.extend(remembered.remove(&container).unwrap_or_default());
        if groups.is_empty() {
            continue;
        }
        let child_index = index_children(arena, view, container, &mut indices, work)?;
        groups.sort_by_key(|steps| child_index[&steps[0]].unwrap_or(usize::MAX));
        install_groups(
            arena,
            view,
            container,
            groups,
            (&remembered_ids, &mut reserved),
            random,
            work,
        )?;
    }
    work.finish().map_err(WorkError::into_layout_error)
}

fn presentations(arena: &GraphArena, steps: &[usize]) -> Vec<StepPresentation> {
    steps
        .iter()
        .map(|&node| {
            StepPresentation::from_layout(&arena.ordered_graph.nodes[node], &arena.node_state[node])
        })
        .collect()
}

pub(crate) fn sequence_defining_edges(
    original: &GraphArena,
    result: &GraphArena,
    cancellation: Cancellation<'_>,
) -> Result<HashSet<i64>, Error> {
    let view = original.root();
    let result_view = result.root();
    original
        .validate_source_view(view, cancellation, "GetSequenceDefiningEdges")
        .map_err(|error| error.into_layout_error())?;
    let mut edges = HashSet::new();
    if result.sequences(result_view).is_empty() {
        return if cancellation.reason().is_some() {
            Err(Error::Cancelled)
        } else {
            Ok(edges)
        };
    }
    let mut work = WorkGuard::new(
        cancellation,
        "GetSequenceDefiningEdges",
        MAX_ENGINE_WORK_UNITS,
    )
    .map_err(WorkError::into_layout_error)?;
    let containers = original.container_rdfs_order(view, None, || {
        #[cfg(test)]
        tests::guard_tests::checkpoint(tests::guard_tests::Phase::Traversal);
        tick(&mut work)
    })?;
    let mut active = HashSet::with_capacity(original.view(view).nodes.len());
    for &node in &original.view(view).nodes {
        tick(&mut work)?;
        active.insert(node);
    }
    let mut result_nodes = HashMap::with_capacity(result.view(result_view).nodes.len());
    for &node in &result.view(result_view).nodes {
        tick(&mut work)?;
        let measured = result
            .ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        if result_nodes.insert(measured.id, node).is_some() {
            return Err(Error::InvalidGraph);
        }
    }
    let discovery = Discovery {
        arena: original,
        active: &active,
    };
    let fused = |steps: &[usize], work: &mut WorkGuard<'_>| -> Result<bool, Error> {
        let actual_node = |slot| {
            let node: &LayoutNode = &original.ordered_graph.nodes[slot];
            result_nodes.get(&node.id).copied()
        };
        let Some(id) = actual_node(steps[0]).and_then(|node| result.node_state[node].sequence)
        else {
            return Ok(false);
        };
        let sequence = &result.sequence_records[id.0];
        if sequence
            .vessel
            .and_then(|vessel| result.sequences(result_view).get(&vessel))
            != Some(&id)
            || sequence.owner != Some(result_view)
            || sequence.nodes.len() != steps.len()
        {
            return Ok(false);
        }
        for (&step, &member) in steps.iter().zip(&sequence.nodes) {
            tick(work)?;
            if actual_node(step) != Some(member) || result.node_state[member].sequence != Some(id) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    for container in containers
        .into_iter()
        .map(Some)
        .chain(std::iter::once(None))
    {
        tick(&mut work)?;
        let sequences = identify_sequences(
            &discovery,
            children(original, view, container),
            &mut work,
            &fused,
        )?;
        for sequence in sequences {
            for pair in sequence.windows(2) {
                let mut connection = None;
                for &slot in discovery.incidence(pair[0]) {
                    tick(&mut work)?;
                    let edge = &original.ordered_graph.edges[slot];
                    if [edge.from, edge.to] == pair || [edge.to, edge.from] == pair {
                        connection = Some(edge.id);
                        break;
                    }
                }
                edges.insert(connection.ok_or(Error::InvalidGraph)?);
            }
        }
    }
    work.finish().map_err(WorkError::into_layout_error)?;
    Ok(edges)
}

struct Discovery<'a> {
    arena: &'a GraphArena,
    active: &'a HashSet<usize>,
}

impl StepGraph for Discovery<'_> {
    fn step_node(&self, node: usize) -> Option<StepNode> {
        let state = self.arena.node_state.get(node)?;
        let measured = self.arena.ordered_graph.nodes.get(node)?;
        Some(StepNode {
            id: measured.id,
            active: self.active.contains(&node),
            is_step: state.is_sequence_step,
            invisible: state.invisible,
            container: state.is_container,
            fixed: measured.fixed_top_left.is_some(),
            remembered: state
                .sequence
                .is_some_and(|id| !sequence_active(self.arena, id)),
        })
    }

    fn step_edge(&self, edge: usize) -> Option<StepTransition> {
        let facts = self
            .arena
            .sequence_edge_facts
            .get(&edge)
            .copied()
            .unwrap_or_default();
        let measured = self.arena.ordered_graph.edges.get(edge)?;
        Some(StepTransition {
            from: measured.from,
            to: measured.to,
            source_arrow: measured.source_arrow,
            target_arrow: measured.target_arrow,
            ordinary_arrowheads: !facts.nonstandard_arrowhead,
            keep_explicit: facts.keep_explicit,
            invisible: facts.invisible,
            curved: measured.is_curve,
            table_column: facts.table_column,
            captioned: measured.label.is_some() || facts.arrow_captioned,
            styled: facts.styled || measured.border_radius.is_some(),
        })
    }

    fn incidence(&self, node: usize) -> &[usize] {
        &self.arena.ordered_graph.nodes[node].incident_edges
    }

    fn rightward_row(&self, first: usize) -> bool {
        rightward_row(self.arena, first)
    }
}

fn rightward_row(arena: &GraphArena, first: usize) -> bool {
    arena.node_state[first].graph.is_some_and(|owner| {
        let parent = arena.ordered_graph.nodes[first].parent;
        matches!(
            arena.directions(owner).get(&parent),
            None | Some(Direction::Right)
        )
    })
}

fn children(arena: &GraphArena, view: ViewId, parent: Option<usize>) -> &[usize] {
    arena
        .containers(view)
        .get(&parent)
        .map_or(&[], Vec::as_slice)
}

fn index_children<'a>(
    arena: &GraphArena,
    view: ViewId,
    parent: Option<usize>,
    cache: &'a mut HashMap<Option<usize>, ChildIndex>,
    work: &mut WorkGuard<'_>,
) -> Result<&'a ChildIndex, Error> {
    Ok(match cache.entry(parent) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => {
            let mut indexing = ChildIndex::new();
            for (index, &node) in children(arena, view, parent).iter().enumerate() {
                tick(work)?;
                indexing
                    .entry(node)
                    .and_modify(|position| *position = None)
                    .or_insert(Some(index));
            }
            entry.insert(indexing)
        }
    })
}

fn sequence_active(arena: &GraphArena, id: SequenceId) -> bool {
    arena.sequence_records[id.0]
        .vessel
        .is_some_and(|vessel| arena.node_state[vessel].graph.is_some())
}

fn valid_remembered(
    arena: &GraphArena,
    view: ViewId,
    (vessel, id): (usize, SequenceId),
    active: &HashSet<usize>,
    child_index: &ChildIndex,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    let sequence = &arena.sequence_records[id.0];
    if sequence.vessel != Some(vessel)
        || sequence.owner != Some(view)
        || sequence_active(arena, id)
        || sequence.nodes.len() < 2
        || sequence
            .container
            .is_some_and(|parent| !active.contains(&parent))
    {
        return Ok(false);
    }
    let mut seen = HashSet::new();
    let mut previous = None;
    for &node in &sequence.nodes {
        tick(work)?;
        let state = &arena.node_state[node];
        let measured = &arena.ordered_graph.nodes[node];
        if !seen.insert(node)
            || !active.contains(&node)
            || state.graph != Some(view)
            || !state.is_sequence_step
            || state.invisible
            || measured.fixed_top_left.is_some()
            || state.sequence != Some(id)
            || measured.parent != sequence.container
        {
            return Ok(false);
        }
        let Some(index) = child_index.get(&node).copied().flatten() else {
            return Ok(false);
        };
        if previous.is_some_and(|previous| index != previous + 1) {
            return Ok(false);
        }
        previous = Some(index);
    }
    for &node in &sequence.nodes {
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            tick(work)?;
            let edge = &arena.ordered_graph.edges[edge];
            if edge.from == node && seen.contains(&edge.to) {
                return Ok(false);
            }
        }
    }
    Ok(rightward_row(arena, sequence.nodes[0])
        && compatible_step_geometry(&presentations(arena, &sequence.nodes), work)?)
}

fn install_groups(
    arena: &mut GraphArena,
    view: ViewId,
    container: Option<usize>,
    groups: Vec<Vec<usize>>,
    (remembered, reserved): (&HashMap<usize, i64>, &mut HashSet<i64>),
    random: &mut GoRand,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    let mut ids = Vec::with_capacity(groups.len());
    let mut by_id = HashMap::new();
    for slot in 0..groups.len() {
        tick(work)?;
        let id = i64::try_from(random.int63()).map_err(|_| Error::InvalidGraph)?;
        ids.push(id);
        by_id.insert(id, slot);
    }
    let mut assigned = vec![None; groups.len()];
    let mut ordered = vec![None; groups.len()];
    for (index, steps) in groups.into_iter().enumerate() {
        tick(work)?;
        if let Some(&slot) = remembered.get(&steps[0]).and_then(|id| by_id.get(id))
            && ordered[slot].is_none()
        {
            ordered[slot] = Some(steps);
        } else {
            assigned[index] = Some(steps);
        }
    }
    let mut next = 0;
    for entry in &mut ordered {
        tick(work)?;
        if entry.is_none() {
            while assigned[next].is_none() {
                tick(work)?;
                next += 1;
            }
            *entry = assigned[next].take();
            next += 1;
        }
    }
    for (generated, steps) in ids.into_iter().zip(ordered) {
        tick(work)?;
        let steps = steps.ok_or(Error::InvalidGraph)?;
        let id = if let Some(&remembered) = remembered.get(&steps[0]) {
            remembered
        } else {
            let id = available_id(arena, view, generated, reserved);
            reserved.insert(id);
            id
        };
        let sequence = build_sequence(arena, view, container, id, steps);
        add_sequence(arena, view, sequence)?;
        #[cfg(test)]
        tests::guard_tests::checkpoint(tests::guard_tests::Phase::Installed);
    }
    Ok(())
}

fn available_id(arena: &GraphArena, view: ViewId, mut id: i64, reserved: &HashSet<i64>) -> i64 {
    let tree_has_id = |id: i64| {
        let mut pending = Vec::new();
        for (&sentinel, roots) in arena.trees(view) {
            if sentinel.is_some_and(|slot| arena.ordered_graph.nodes[slot].id == id) {
                return true;
            }
            pending.extend(roots.iter().copied());
        }
        while let Some(tree) = pending.pop() {
            let record = &arena.tree_records[tree.0];
            if arena.ordered_graph.nodes[record.node].id == id {
                return true;
            }
            pending.extend(record.children.iter().copied());
        }
        false
    };
    while reserved.contains(&id) || tree_has_id(id) {
        id = if id == i64::MAX { 0 } else { id + 1 };
    }
    id
}

fn build_sequence(
    arena: &mut GraphArena,
    view: ViewId,
    container: Option<usize>,
    id: i64,
    steps: Vec<usize>,
) -> SequenceView {
    let mut measured = presentations(arena, &steps)
        .into_iter()
        .map(|step| step.body)
        .collect::<Vec<_>>();
    let body = build_sequence_geometry(&mut measured);
    for (&slot, step) in steps.iter().zip(measured) {
        arena.ordered_graph.nodes[slot].width = step.width;
        arena.ordered_graph.nodes[slot].height = step.height;
    }
    for pair in steps.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let connection = arena.ordered_graph.nodes[a]
            .incident_edges
            .iter()
            .copied()
            .find(|&edge| {
                let edge = &arena.ordered_graph.edges[edge];
                (edge.from == a && edge.to == b) || (edge.from == b && edge.to == a)
            });
        if let Some(connection) = connection {
            let from = arena.ordered_graph.edges[connection].from;
            let to = arena.ordered_graph.edges[connection].to;
            arena.remove_edge_incidence(from, connection);
            arena.remove_edge_incidence(to, connection);
            arena.view_mut(view).edges.retain(|&old| old != connection);
        }
    }

    let vessel = arena.ordered_graph.nodes.len();
    arena.ordered_graph.nodes.push(LayoutNode {
        id,
        input_index: usize::MAX,
        absolute_id: String::new(),
        parent: None,
        children: Vec::new(),
        incident_edges: Vec::new(),
        direction: None,
        shape: Shape::Square,
        width: body.width,
        height: body.height,
        label: None,
        desired_width: None,
        desired_height: None,
        fixed_top_left: None,
        packing_decoration: Default::default(),
    });
    arena.node_state.push(NodeState {
        top_left: body.top_left,
        source_shape_is_unset: true,
        ..NodeState::default()
    });
    let abductions = abduct_edges(arena, view, vessel, &steps);
    SequenceView {
        vessel: Some(vessel),
        nodes: steps.into(),
        container,
        owner: Some(view),
        abductions: abductions.into(),
    }
}

fn add_sequence(arena: &mut GraphArena, view: ViewId, sequence: SequenceView) -> Result<(), Error> {
    let vessel = sequence.vessel.ok_or(Error::InvalidGraph)?;
    let container = sequence.container;
    arena.node_state[vessel].graph = Some(view);
    arena.ordered_graph.nodes[vessel].parent = container;
    arena.view_mut(view).nodes.push(vessel);
    arena
        .containers_mut(view)
        .entry(container)
        .or_default()
        .push(vessel);
    if let Some(parent) = container {
        arena.node_state[parent].is_container = true;
    }
    let id = SequenceId(arena.sequence_records.len());
    for &step in &sequence.nodes {
        arena.node_state[step].sequence = Some(id);
    }
    let members: HashSet<_> = sequence.nodes.iter().copied().collect();
    arena
        .containers_mut(view)
        .entry(container)
        .or_default()
        .retain(|node| !members.contains(node));
    arena
        .view_mut(view)
        .nodes
        .retain(|node| !members.contains(node));
    for &step in &sequence.nodes {
        arena.ordered_graph.nodes[step].parent = None;
    }
    arena.sequence_records.push(sequence);
    arena.sequences_mut(view).insert(vessel, id);
    Ok(())
}

fn abduct_edges(
    arena: &mut GraphArena,
    view: ViewId,
    vessel: usize,
    steps: &[usize],
) -> Vec<SourceEdgeAbduction> {
    let steps: HashSet<_> = steps
        .iter()
        .copied()
        .filter(|&node| !arena.ordered_graph.nodes[node].incident_edges.is_empty())
        .collect();
    if steps.is_empty() {
        return Vec::new();
    }
    let mut abductions = Vec::new();
    for slot in arena.view(view).edges.clone() {
        let edge = &arena.ordered_graph.edges[slot];
        let (from, to) = (edge.from, edge.to);
        match (steps.contains(&from), steps.contains(&to)) {
            (true, false) => {
                abductions.push(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: slot,
                    original_from: Some(from),
                    original_to: None,
                    current_from: Some(vessel),
                    current_to: Some(to),
                });
                arena.reconnect_edge(slot, vessel, Endpoint::From);
            }
            (false, true) => {
                abductions.push(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: slot,
                    original_from: None,
                    original_to: Some(to),
                    current_from: Some(from),
                    current_to: Some(vessel),
                });
                arena.reconnect_edge(slot, vessel, Endpoint::To);
            }
            _ => (),
        }
    }
    abductions
}

fn tick(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
