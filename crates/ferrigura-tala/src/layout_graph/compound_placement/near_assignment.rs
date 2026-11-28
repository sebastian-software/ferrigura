// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/proximity/nears.go.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::Error;
use crate::limits::{Cancellation, WorkError, WorkGuard};

use super::super::reachability::Nears;
use super::{Abduction, LayoutGraph, NodeNears, Scope};

const MAX_NEAR_REFERENCES: usize = 1_000_000;

pub(super) fn assign_nears(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    scope: &Scope,
    inherited: &[Abduction],
    remaining: &mut usize,
) -> Result<Vec<NodeNears>, Error> {
    assign_nears_with_cancellation(
        graph,
        node_slots,
        scope,
        inherited,
        remaining,
        Cancellation::None,
    )
}

fn assign_nears_with_cancellation(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    scope: &Scope,
    inherited: &[Abduction],
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<Vec<NodeNears>, Error> {
    let bound = i64::try_from(*remaining).map_err(|_| Error::WorkLimit)?;
    let mut work =
        WorkGuard::new(cancellation, "AssignNears", bound).map_err(WorkError::into_layout_error)?;
    let result = stage_nears(graph, node_slots, scope, inherited, &mut work);
    let used = usize::try_from(work.used()).map_err(|_| Error::WorkLimit)?;
    *remaining = remaining.saturating_sub(used);
    result
}

fn stage_nears(
    graph: &LayoutGraph,
    node_slots: &HashMap<i64, usize>,
    scope: &Scope,
    inherited: &[Abduction],
    work: &mut WorkGuard<'_>,
) -> Result<Vec<NodeNears>, Error> {
    let mut by_uncle = BTreeMap::<i64, BTreeSet<i64>>::new();
    let resolve = |id| node_slots.get(&id).copied().ok_or(Error::InvalidGraph);
    let parent = scope.container.map(resolve).transpose()?;
    for edge in inherited {
        step(work)?;
        if scope.nodes.len() < 2 || inherited.len() < 2 {
            continue;
        }
        let from = edge.original_from.map(resolve).transpose()?;
        let to = edge.original_to.map(resolve).transpose()?;
        let is_shallow = |slot: Option<usize>| {
            slot.and_then(|slot| graph.nodes[slot].parent)
                .is_none_or(|candidate| Some(candidate) == parent)
        };
        let shallow = is_shallow(from) && is_shallow(to);
        for &node in &scope.nodes {
            step(work)?;
            let slot = resolve(node)?;
            let (from_child, to_child) = if shallow {
                (from == Some(slot), to == Some(slot))
            } else {
                (
                    reaches_child(graph, from, slot, work)?,
                    reaches_child(graph, to, slot, work)?,
                )
            };
            let uncle = if from_child {
                edge.current_to
            } else if to_child {
                edge.current_from
            } else {
                continue;
            };
            if let Some(uncle) = uncle {
                by_uncle.entry(uncle).or_default().insert(node);
            }
            break;
        }
    }

    // A solver scope contains the already rebound edges. Retain adjacency
    // order and charge only the incident edges the connection check visits.
    let mut incident = HashMap::<i64, Vec<i64>>::new();
    for edge in &scope.edges {
        incident.entry(edge.from).or_default().push(edge.to);
        if edge.from != edge.to {
            incident.entry(edge.to).or_default().push(edge.from);
        }
    }

    let mut nears = Nears::new();
    let mut touched = BTreeSet::new();
    let mut remaining_references = MAX_NEAR_REFERENCES;
    for _ in &by_uncle {
        step(work)?;
    }
    for siblings in by_uncle.values() {
        for _ in siblings {
            step(work)?;
        }
        let mut pending = siblings.iter();
        while let Some(&first) = pending.next() {
            for &second in pending.clone() {
                step(work)?;
                let incident = incident.get(&first).map_or(&[][..], Vec::as_slice);
                if has_connection(incident, second, work)? {
                    continue;
                }
                if nears.add(Some(first), Some(second)) {
                    remaining_references = remaining_references
                        .checked_sub(2)
                        .ok_or(Error::WorkLimit)?;
                    touched.extend([first, second]);
                }
            }
        }
    }

    work.finish().map_err(WorkError::into_layout_error)?;
    for _ in touched {
        work.finish().map_err(WorkError::into_layout_error)?;
    }
    Ok(scope
        .nodes
        .iter()
        .map(|&id| NodeNears {
            id,
            nears: nears.neighbors(id).collect(),
            herd: None,
        })
        .collect())
}

fn step(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}

fn reaches_child(
    graph: &LayoutGraph,
    mut endpoint: Option<usize>,
    child: usize,
    work: &mut WorkGuard<'_>,
) -> Result<bool, Error> {
    loop {
        step(work)?;
        let Some(slot) = endpoint else {
            return Ok(false);
        };
        if slot == child {
            return Ok(true);
        }
        endpoint = graph.nodes[slot].parent;
    }
}

fn has_connection(incident: &[i64], second: i64, work: &mut WorkGuard<'_>) -> Result<bool, Error> {
    for &neighbor in incident {
        step(work)?;
        if neighbor == second {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
