// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{coordinator,standalone_route_guard}.go.

use std::collections::HashMap;

use crate::{Error, Point};

use super::super::grid::{charge, charge_sort};
use super::{OrdinaryEdge, step};

mod go_sort;

/// Places a labeled route on a free outside lane in its straight bundle.
/// `edges` and `paths` use the routing orientation and share one closed inventory.
pub(crate) fn reorder_duplicate_routes(
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    labeled: &[bool],
    work: &mut usize,
) -> Result<(), Error> {
    if edges.len() > crate::MAX_EDGES {
        return Err(Error::WorkLimit);
    }
    if edges.len() != paths.len() || edges.len() != labeled.len() {
        return Err(Error::InvalidGraph);
    }
    let mut incident = HashMap::<_, Vec<_>>::new();
    for (index, edge) in edges.iter().enumerate() {
        let [from, to] = edge.owners;
        incident.entry(from).or_default().push(index);
        if from != to {
            incident.entry(to).or_default().push(index);
        }
    }
    let mut staged = paths.to_vec();
    for (index, edge) in edges.iter().enumerate() {
        step(work)?;
        if !labeled[index] || !straight(&staged[index], work)? {
            continue;
        }
        let overlap = overlapping_end(edges, &incident, &staged, index, work)?;
        let [from, to] = edge.owners;
        let mut ordered = vec![index];
        for (other_index, other) in edges.iter().enumerate() {
            step(work)?;
            if other_index == index
                || (other.owners != [from, to] && other.owners != [to, from])
                || !straight(&staged[other_index], work)?
            {
                continue;
            }
            if overlap || overlapping_end(edges, &incident, &staged, other_index, work)? {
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
        charge(work, ordered.len() - 1)?;
        let mut from_order = ordered.clone();
        charge_sort(work, from_order.len())?;
        charge_sort(work, ordered.len())?;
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
            step(work)?;
            if *first != last {
                consistent = false;
                break;
            }
        }
        if !consistent {
            continue;
        }
        let shared_position = from_order.iter().position(|&next| next == index).unwrap();
        charge(work, shared_position + 1)?;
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
        step(work)?;
        staged.swap(index, outside);
        if edges[outside].owners[0] == to {
            for route in [index, outside] {
                charge(work, staged[route].len() / 2)?;
                staged[route].reverse();
            }
        }
    }
    paths.clone_from_slice(&staged);
    Ok(())
}

fn straight(path: &[Point], work: &mut usize) -> Result<bool, Error> {
    if path.len() < 2 {
        step(work)?;
        return Ok(false);
    }
    for leg in path.windows(3) {
        step(work)?;
        let [first, second, third] = [leg[0], leg[1], leg[2]];
        let orientation =
            (second.y - first.y) * (third.x - first.x) - (second.x - first.x) * (third.y - first.y);
        if orientation != 0.0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn endpoints(path: &[Point]) -> Option<[Point; 2]> {
    Some([*path.first()?, *path.last()?])
}

fn overlapping_end(
    edges: &[OrdinaryEdge],
    incident: &HashMap<usize, Vec<usize>>,
    paths: &[Vec<Point>],
    index: usize,
    work: &mut usize,
) -> Result<bool, Error> {
    let points = endpoints(&paths[index]).ok_or(Error::InvalidGraph)?;
    for (&owner, point) in edges[index].owners.iter().zip(points) {
        for &neighbor in &incident[&owner] {
            step(work)?;
            if index != neighbor
                && endpoints(&paths[neighbor]).is_some_and(|ends| ends.contains(&point))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
