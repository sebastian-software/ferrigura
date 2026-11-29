// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphbounds/bounds.go and internal/packing/bounds.go.

use crate::layout_graph::bounds::{
    BoundsError, BoundsNode, Corners, EMPTY_CORNERS, INITIAL_CORNERS, Measure, fixed_origin,
    include_body, include_corners, node_bounds_with_peers,
};
use crate::limits::{WorkError, WorkGuard};

/// Bounds charge each scan to the caller's existing work guard.
pub(crate) trait BoundsWork {
    fn step(&mut self) -> Result<(), WorkError>;
    fn finish(&mut self) -> Result<(), WorkError>;
}

impl BoundsWork for WorkGuard<'_> {
    fn step(&mut self) -> Result<(), WorkError> {
        WorkGuard::step(self)
    }

    fn finish(&mut self) -> Result<(), WorkError> {
        WorkGuard::finish(self)
    }
}

pub(crate) fn bounding_box(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
    work: &mut impl BoundsWork,
) -> Measure {
    if indices.is_empty() {
        work.finish()?;
        return Ok(EMPTY_CORNERS);
    }
    let mut bounds = INITIAL_CORNERS;
    let mut extrema = None;
    for &index in indices {
        let corners = node_bounds(index, Some(indices), &node_at, &mut extrema, work)?;
        include_corners(&mut bounds, corners);
    }
    work.finish()?;
    Ok(bounds)
}

pub(crate) fn fixed_bounding_box(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
    work: &mut impl BoundsWork,
) -> Measure {
    let (mut min, max) = bounding_box(indices, &node_at, work)?;
    if let Some(origin) = fixed_origin(indices, &node_at, || work.step().map_err(Into::into))? {
        min = origin;
    } else {
        work.finish()?;
    }
    work.finish()?;
    Ok((min, max))
}

pub(crate) fn source_packing_bounds(
    indices: &[usize],
    node_at: impl Fn(usize) -> Option<BoundsNode>,
    fixed: bool,
    work: &mut WorkGuard<'_>,
) -> Measure {
    if fixed {
        fixed_bounding_box(indices, node_at, work)
    } else {
        bounding_box(indices, node_at, work)
    }
}

pub(crate) fn source_packing_body_bounds(node: BoundsNode, work: &mut WorkGuard<'_>) -> Measure {
    node_bounds(0, None, &|_| Some(node), &mut None, work)
}

fn node_bounds(
    index: usize,
    peers: Option<&[usize]>,
    node_at: &impl Fn(usize) -> Option<BoundsNode>,
    extrema: &mut Option<Corners>,
    work: &mut impl BoundsWork,
) -> Measure {
    work.step()?;
    let node = node_at(index).ok_or(BoundsError::Unplaced)?;
    node_bounds_with_peers(
        node,
        peers.map(|peers| {
            move || {
                if let Some(extrema) = *extrema {
                    return Ok(extrema);
                }
                let mut bounds = INITIAL_CORNERS;
                for &peer in peers {
                    work.step()?;
                    if let Some(node) = node_at(peer) {
                        include_body(&mut bounds, node);
                    }
                }
                *extrema = Some(bounds);
                Ok(bounds)
            }
        }),
        true,
    )
}

#[cfg(test)]
mod tests;
