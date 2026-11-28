// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{coordinator,standalone_route_guard}.go.

use std::collections::HashMap;

use crate::limits::Cancellation;
use crate::{Error, Point};

use super::OrdinaryEdge;

mod go_sort;

/// Places a labeled route on a free outside lane in its straight bundle.
/// `edges` and `paths` use the routing orientation and share one closed inventory.
pub(crate) fn reorder_duplicate_routes(
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    work: &mut usize,
) -> Result<(), Error> {
    reorder_duplicate_routes_with_cancellation(
        edges,
        paths,
        labeled,
        None,
        work,
        Cancellation::None,
    )
}

pub(crate) fn reorder_duplicate_routes_with_cancellation(
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    incidence: Option<&[Vec<usize>]>,
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    reorder_duplicate_routes_for_selection(
        edges,
        paths,
        labeled,
        incidence,
        None,
        remaining,
        cancellation,
    )
}

pub(crate) fn reorder_duplicate_routes_for_selection(
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    incidence: Option<&[Vec<usize>]>,
    selected: Option<&[usize]>,
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let mut work = DuplicateWork {
        remaining,
        cancellation,
    };
    work.check()?;
    if edges.len() > crate::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if edges.len() != paths.len() || edges.len() != labeled.len() {
        return Err(Error::InvalidGraph);
    }
    let all;
    let selected = if let Some(selected) = selected {
        if selected.iter().any(|&index| index >= edges.len()) {
            return Err(Error::InvalidGraph);
        }
        selected
    } else {
        all = (0..edges.len()).collect::<Vec<_>>();
        &all
    };
    if selected.iter().all(|&index| !labeled[index]) {
        for _ in selected {
            work.add(1)?;
        }
        return work.check();
    }
    let mut derived = HashMap::<_, Vec<_>>::new();
    if incidence.is_none() {
        for (index, edge) in edges.iter().enumerate() {
            let [from, to] = edge.owners;
            derived.entry(from).or_default().push(index);
            if from != to {
                derived.entry(to).or_default().push(index);
            }
        }
    }
    let incident = |node: usize| match incidence {
        Some(incidence) => incidence.get(node).map(Vec::as_slice),
        None => derived.get(&node).map(Vec::as_slice),
    };
    let mut staged = paths.to_vec();
    for &index in selected {
        let edge = &edges[index];
        work.add(1)?;
        if !labeled[index] || !straight(&staged[index], &mut work)? {
            continue;
        }
        let overlap = overlapping_end(edges, &incident, &staged, index, &mut work)?;
        let [from, to] = edge.owners;
        let mut ordered = vec![index];
        for &other_index in selected {
            let other = &edges[other_index];
            work.add(1)?;
            if other_index == index
                || (other.owners != [from, to] && other.owners != [to, from])
                || !straight(&staged[other_index], &mut work)?
            {
                continue;
            }
            if overlap || overlapping_end(edges, &incident, &staged, other_index, &mut work)? {
                let [mut source, mut target] = edge.arrowheads.each_ref();
                if other.owners[0] == to {
                    std::mem::swap(&mut source, &mut target);
                }
                if &other.arrowheads[0] != source || &other.arrowheads[1] != target {
                    continue;
                }
            }
            ordered.push(other_index);
        }
        if ordered.len() < 3 {
            continue;
        }
        for _ in &ordered[1..] {
            work.add(1)?;
        }
        let mut from_order = ordered.clone();
        work.reserve_sort(from_order.len())?;
        work.reserve_sort(ordered.len())?;
        let [start, end] = endpoints(&staged[index]).ok_or(Error::InvalidGraph)?;
        let coordinate = |p: Point| {
            if end.y - start.y > end.x - start.x {
                p.x
            } else {
                p.y
            }
        };
        go_sort::sort(&mut from_order, |a, b| {
            coordinate(staged[a][0]) < coordinate(staged[b][0])
        });
        go_sort::sort(&mut ordered, |a, b| {
            coordinate(*staged[a].last().unwrap()) < coordinate(*staged[b].last().unwrap())
        });
        let mut consistent = true;
        for (first, last) in from_order.iter().zip(ordered) {
            work.add(1)?;
            if *first != last {
                consistent = false;
                break;
            }
        }
        if !consistent {
            continue;
        }
        let mut shared_position = 0;
        for (position, &edge) in from_order.iter().enumerate() {
            work.add(1)?;
            if edge == index {
                shared_position = position;
                break;
            }
        }
        if shared_position == 0 || shared_position + 1 == from_order.len() {
            continue;
        }
        let [first, last] = [from_order[0], *from_order.last().unwrap()];
        let outside = if !labeled[last] {
            last
        } else if !labeled[first] {
            first
        } else {
            continue;
        };
        work.add(1)?;
        staged.swap(index, outside);
        if edges[outside].owners[0] == to {
            for route in [index, outside] {
                let route = &mut staged[route];
                let length = route.len();
                for start in 0..length / 2 {
                    work.add(1)?;
                    route.swap(start, length - 1 - start);
                }
            }
        }
    }
    work.check()?;
    paths.clone_from_slice(&staged);
    Ok(())
}

fn straight(path: &[Point], work: &mut DuplicateWork<'_, '_>) -> Result<bool, Error> {
    if path.len() < 2 {
        work.add(1)?;
        return Ok(false);
    }
    for leg in path.windows(3) {
        work.add(1)?;
        let [first, second, third] = [leg[0], leg[1], leg[2]];
        let first_second_x = second.x - first.x;
        let first_third_y = third.y - first.y;
        let clockwise = (second.y - first.y) * (third.x - first.x);
        let orientation = if cfg!(target_arch = "aarch64") {
            // Go's arm64 routing orientation fuses the second product with the subtraction.
            (-first_second_x).mul_add(first_third_y, clockwise)
        } else {
            clockwise - first_second_x * first_third_y
        };
        if orientation != 0.0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn endpoints(path: &[Point]) -> Option<[Point; 2]> {
    Some([*path.first()?, *path.last()?])
}

fn overlapping_end<'a>(
    edges: &[OrdinaryEdge],
    incident: &impl Fn(usize) -> Option<&'a [usize]>,
    paths: &[Vec<Point>],
    index: usize,
    work: &mut DuplicateWork<'_, '_>,
) -> Result<bool, Error> {
    let points = endpoints(&paths[index]).ok_or(Error::InvalidGraph)?;
    for (&owner, point) in edges[index].owners.iter().zip(points) {
        for &neighbor in incident(owner).ok_or(Error::InvalidGraph)? {
            work.add(1)?;
            let route = paths.get(neighbor).ok_or(Error::InvalidGraph)?;
            if index != neighbor && endpoints(route).is_some_and(|ends| ends.contains(&point)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

struct DuplicateWork<'budget, 'context> {
    remaining: &'budget mut usize,
    cancellation: Cancellation<'context>,
}

impl DuplicateWork<'_, '_> {
    fn check(&self) -> Result<(), Error> {
        let cancelled = match self.cancellation {
            Cancellation::None => false,
            Cancellation::Signal(check) | Cancellation::Poll(check) => check().is_some(),
        };
        if cancelled {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn add(&mut self, units: usize) -> Result<(), Error> {
        if let Some(next) = self.remaining.checked_sub(units) {
            *self.remaining = next;
            return self.check();
        }
        self.check()?;
        Err(Error::WorkLimit)
    }

    fn reserve_sort(&mut self, length: usize) -> Result<(), Error> {
        if length < 2 {
            return self.add(1);
        }
        for _ in 0..usize::BITS - (length - 1).leading_zeros() {
            self.add(length)?;
        }
        self.check()
    }
}

#[cfg(test)]
mod tests;
