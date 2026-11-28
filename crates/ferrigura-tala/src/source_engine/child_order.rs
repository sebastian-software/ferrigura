// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/placement/node_placement.go.

//! Determines the order in which the source placer visits a container's children.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::Error;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

/// Current owners of both endpoints of an edge temporarily rebound for placement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChildAbduction {
    pub current_from: Option<usize>,
    pub current_to: Option<usize>,
}

/// Failure while calculating child recursion order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChildOrderError {
    Cancelled(WorkError),
    MissingChild,
    DuplicateChild(usize),
    MissingAbduction,
    IncompleteOrder,
}

impl ChildOrderError {
    /// Converts source child-order failures into engine errors.
    pub fn into_layout_error(self) -> Error {
        match self {
            Self::Cancelled(error) => error.into_layout_error(),
            Self::MissingChild
            | Self::DuplicateChild(_)
            | Self::MissingAbduction
            | Self::IncompleteOrder => Error::InvalidGraph,
        }
    }
}

/// Places independent children first, then walks each connected run of
/// children by processing rebound endpoints in the source's input order.
///
/// # Errors
/// Returns cancellation or a malformed child or abduction invariant.
pub fn place_children_order(
    children: &[Option<usize>],
    abductions: &[Option<ChildAbduction>],
    cancellation: Cancellation<'_>,
) -> Result<Vec<usize>, ChildOrderError> {
    let guard = WorkGuard::new(cancellation, "PlaceChildrenOrder", MAX_ENGINE_WORK_UNITS)
        .map_err(ChildOrderError::Cancelled)?;
    let check = || guard.check().map_err(ChildOrderError::Cancelled);

    let mut expected = HashSet::with_capacity(children.len());
    let mut connected = HashMap::with_capacity(children.len());
    let mut authored = Vec::with_capacity(children.len());
    for &child in children {
        check()?;
        let child = child.ok_or(ChildOrderError::MissingChild)?;
        if !expected.insert(child) {
            return Err(ChildOrderError::DuplicateChild(child));
        }
        authored.push(child);
        connected.insert(child, HashSet::new());
    }

    for &abduction in abductions {
        check()?;
        let abduction = abduction.ok_or(ChildOrderError::MissingAbduction)?;
        let (Some(from), Some(to)) = (abduction.current_from, abduction.current_to) else {
            continue;
        };
        if expected.contains(&from) && expected.contains(&to) {
            connected
                .get_mut(&from)
                .expect("validated child")
                .insert(to);
            connected
                .get_mut(&to)
                .expect("validated child")
                .insert(from);
        }
    }

    let mut order = Vec::with_capacity(children.len());
    let mut ordered = HashSet::with_capacity(children.len());
    for &child in &authored {
        check()?;
        if connected[&child].is_empty() {
            append_child(child, &mut order, &mut ordered, &mut connected);
        }
    }

    while order.len() < children.len() {
        check()?;
        let mut start = None;
        let mut least_degree = children.len() + 1;
        for &child in &authored {
            if let Some(adjacent) = connected.get(&child)
                && adjacent.len() < least_degree
            {
                least_degree = adjacent.len();
                start = Some(child);
            }
        }
        let start = start.ok_or(ChildOrderError::IncompleteOrder)?;
        let mut visited = HashSet::new();
        let mut queue = VecDeque::from([start]);
        while let Some(child) = queue.pop_front() {
            check()?;
            if !visited.insert(child) || ordered.contains(&child) {
                continue;
            }
            append_child(child, &mut order, &mut ordered, &mut connected);
            for abduction in abductions.iter().flatten() {
                let adjacent = if abduction.current_from == Some(child) {
                    abduction.current_to
                } else if abduction.current_to == Some(child) {
                    abduction.current_from
                } else {
                    None
                };
                if let Some(adjacent) = adjacent.filter(|adjacent| expected.contains(adjacent)) {
                    queue.push_back(adjacent);
                }
            }
        }
    }
    check()?;
    Ok(order)
}

fn append_child(
    child: usize,
    order: &mut Vec<usize>,
    ordered: &mut HashSet<usize>,
    connected: &mut HashMap<usize, HashSet<usize>>,
) {
    order.push(child);
    ordered.insert(child);
    connected.remove(&child);
}

#[cfg(test)]
mod tests;
