// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{ovg,ovg_edge_router,cluster_route_guard}.go.

use super::super::RouteScan;
use super::{FlatSearch, Rectangle};
use crate::ovg_seed::{LinkedVisibility, slingshot::step};
use crate::{Error, NodeGeometry, Point};

pub(super) struct FrameRouting<'a> {
    parents: &'a [Option<usize>],
    vertex_container: Vec<Option<usize>>,
}

impl<'a> FrameRouting<'a> {
    pub(super) fn new(
        graph: &LinkedVisibility,
        nodes: &[NodeGeometry],
        parents: &'a [Option<usize>],
        containers: &[bool],
        order: &[usize],
    ) -> Result<Self, Error> {
        if parents.len() != nodes.len() || containers.len() != nodes.len() {
            return Err(Error::InvalidGraph);
        }
        for parent in parents {
            let mut current = *parent;
            for _ in 0..nodes.len() {
                let Some(index) = current else { break };
                if containers.get(index) != Some(&true) {
                    return Err(Error::InvalidGraph);
                }
                current = parents[index];
            }
            if current.is_some() {
                return Err(Error::InvalidGraph);
            }
        }
        let mut seen = vec![false; nodes.len()];
        for &index in order {
            if containers.get(index) != Some(&true) || std::mem::replace(&mut seen[index], true) {
                return Err(Error::InvalidGraph);
            }
        }
        if seen != containers {
            return Err(Error::InvalidGraph);
        }
        let vertex_container = graph
            .vertices
            .iter()
            .map(|vertex| {
                order
                    .iter()
                    .copied()
                    .find(|&index| contains(Rectangle::from(&nodes[index]), vertex.point))
            })
            .collect();
        Ok(Self {
            parents,
            vertex_container,
        })
    }

    fn is_inside(
        &self,
        mut node: Option<usize>,
        frame: usize,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        loop {
            step(work)?;
            let Some(index) = node else { return Ok(false) };
            if index == frame {
                return Ok(true);
            }
            node = self.parents[index];
        }
    }

    pub(super) fn route(
        &self,
        [source, target]: [usize; 2],
        work: &mut impl RouteScan,
    ) -> Result<RouteFrames<'_>, Error> {
        let same_parent =
            self.parents[source].filter(|&parent| self.parents[target] == Some(parent));
        let source_inside = self.is_inside(Some(source), target, work)?;
        let target_inside = self.is_inside(Some(target), source, work)?;
        let internal = if source_inside || target_inside {
            None
        } else {
            same_parent
        };
        Ok(RouteFrames {
            routing: self,
            internal,
            ancestors: [self.parents[source], self.parents[target]],
        })
    }
}

fn contains(rectangle: Rectangle, point: Point) -> bool {
    (rectangle.x..=rectangle.x + rectangle.width).contains(&point.x)
        && (rectangle.y..=rectangle.y + rectangle.height).contains(&point.y)
}

pub(super) struct RouteFrames<'a> {
    routing: &'a FrameRouting<'a>,
    internal: Option<usize>,
    ancestors: [Option<usize>; 2],
}

impl RouteFrames<'_> {
    pub(super) fn can_enter(
        &self,
        vertex: usize,
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        let Some(container) = self.routing.vertex_container[vertex] else {
            return Ok(true);
        };
        let source_inside = self.routing.is_inside(self.ancestors[0], container, work)?;
        let target_inside = self.routing.is_inside(self.ancestors[1], container, work)?;
        Ok(source_inside || target_inside)
    }

    pub(super) fn leaves_internal_scope(&self, from: usize, to: usize) -> bool {
        let scope = self.routing.vertex_container[to];
        self.internal.is_some_and(|parent| {
            Some(parent) != scope && self.routing.vertex_container[from] != scope
        })
    }
}

impl FlatSearch<'_> {
    pub(super) fn is_route_obstacle(
        &self,
        node: usize,
        owners: [usize; 2],
        work: &mut impl RouteScan,
    ) -> Result<bool, Error> {
        if owners.contains(&node) {
            return Ok(false);
        }
        if let Some(frames) = &self.frames {
            for owner in owners {
                if frames.is_inside(Some(owner), node, work)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}
