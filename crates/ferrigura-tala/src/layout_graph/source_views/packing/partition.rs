// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/packing/{binpack,guard}.go.

use std::collections::HashSet;

use super::{Error, GraphArena, ViewId, WorkError, WorkGuard, finish, step};
use crate::layout_graph::{MAX_NODES, source_views::SplitOptions};

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PackingComponents {
    pub(crate) fixed: Vec<usize>,
    pub(crate) crossing: Vec<Vec<usize>>,
    pub(crate) movable: Vec<Vec<usize>>,
}

impl GraphArena {
    pub(crate) fn source_packing_components(
        &self,
        view: ViewId,
        root: Option<usize>,
        routes_placed: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<PackingComponents, Error> {
        let children = self
            .containers(view)
            .get(&root)
            .map_or(&[][..], Vec::as_slice);
        let mut components = PackingComponents::default();
        let mut added = HashSet::new();
        let mut contained = HashSet::new();
        let options = SplitOptions {
            include_containers: true,
            include_nears: true,
            traverse_trees: false,
        };
        let ignore = root.as_slice();
        for &node in children {
            step(work)?;
            if self.ordered_graph.nodes[node].fixed_top_left.is_none() {
                continue;
            }
            let reachable = self
                .source_reachable(node, options, ignore, work)
                .map_err(crate::layout_graph::source_views::SplitError::into_layout_error)?;
            for node in reachable {
                step(work)?;
                if added.insert(node) {
                    components.fixed.push(node);
                }
            }
        }

        for &node in children {
            step(work)?;
            if added.contains(&node) {
                continue;
            }
            let mut visit_error = None;
            let mut admits = |candidate, work: &mut WorkGuard<'_>| {
                if visit_error.is_some() {
                    return false;
                }
                match self.source_packing_descends_from(candidate, root, work) {
                    Ok(inside) => inside,
                    Err(error) => {
                        visit_error = Some(error);
                        false
                    }
                }
            };
            let filter = root.map(|_| &mut admits as &mut _);
            let reachable = self
                .source_reachable_filtered(node, options, ignore, filter, work)
                .map_err(crate::layout_graph::source_views::SplitError::into_layout_error)?;
            if let Some(error) = visit_error {
                return Err(error);
            }
            if self.source_packing_crosses_scope(view, &reachable, root, routes_placed, work)? {
                continue;
            }
            for &member in &reachable {
                step(work)?;
                added.insert(member);
                contained.insert(member);
            }
            components.movable.push(reachable);
        }

        let without_nears = SplitOptions {
            include_nears: false,
            ..options
        };
        for &node in children {
            step(work)?;
            if added.contains(&node) {
                continue;
            }
            let reachable = self
                .source_reachable(node, without_nears, ignore, work)
                .map_err(crate::layout_graph::source_views::SplitError::into_layout_error)?;
            let mut filtered = Vec::new();
            for node in reachable {
                step(work)?;
                if !contained.contains(&node) {
                    filtered.push(node);
                }
            }
            for &member in &filtered {
                step(work)?;
                added.insert(member);
            }
            components.crossing.push(filtered);
        }
        Ok(components)
    }

    fn source_packing_crosses_scope(
        &self,
        view: ViewId,
        reachable: &[usize],
        root: Option<usize>,
        routes_placed: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &member in reachable {
            step(work)?;
            let state = &self.node_state[member];
            if state.hierarchy.is_some() {
                return Ok(true);
            }
            if !state.nears.is_empty() {
                let count = i64::try_from(state.nears.len()).map_err(|_| Error::WorkLimit)?;
                work.add(count).map_err(WorkError::into_layout_error)?;
                let owner = self.owning_container(member);
                if state
                    .nears
                    .iter()
                    .any(|&near| self.owning_container(near) != owner)
                {
                    return Ok(true);
                }
            }
            if let Some(container) = root
                && (self.source_packing_external(
                    view,
                    member,
                    container,
                    false,
                    routes_placed,
                    work,
                )? || self
                    .source_packing_external(view, member, container, true, false, work)?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn source_packing_external(
        &self,
        view: ViewId,
        member: usize,
        container: usize,
        near: bool,
        container_is_external: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let descendants = self
            .all_descendants_with_work(view, Some(member), true, work)
            .map_err(WorkError::into_layout_error)?;
        for _ in &descendants {
            step(work)?;
        }
        for node in std::iter::once(member).chain(descendants) {
            step(work)?;
            if near {
                for adjacent in self.source_packing_ordered_nears(node, work)? {
                    if !self.source_packing_descends_from(adjacent, Some(container), work)? {
                        return Ok(true);
                    }
                }
            } else {
                for &edge in &self.ordered_graph.nodes[node].incident_edges {
                    step(work)?;
                    let edge = &self.ordered_graph.edges[edge];
                    let adjacent = if edge.from == node {
                        edge.to
                    } else {
                        edge.from
                    };
                    if container_is_external && adjacent == container
                        || !self.source_packing_descends_from(adjacent, Some(container), work)?
                    {
                        return Ok(true);
                    }
                }
            }
        }
        finish(work)?;
        Ok(false)
    }

    pub(super) fn source_packing_descends_from(
        &self,
        node: usize,
        ancestor: Option<usize>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let mut seen = HashSet::new();
        let mut current = node;
        loop {
            step(work)?;
            if Some(current) == ancestor {
                return Ok(true);
            }
            if !seen.insert(current) {
                return Err(Error::InvalidGraph);
            }
            let Some(parent) = self.ancestry_parent(current) else {
                return Ok(ancestor.is_none());
            };
            current = parent;
        }
    }

    fn source_packing_ordered_nears(
        &self,
        node: usize,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let nears = &self.node_state[node].nears;
        if nears.len() > MAX_NODES {
            return Err(Error::WorkLimit);
        }
        let mut sorted = Vec::with_capacity(nears.len());
        for &near in nears {
            step(work)?;
            sorted.push(near);
        }
        let mut width = sorted.len();
        while width > 1 {
            for _ in &sorted {
                step(work)?;
            }
            width = width.div_ceil(2);
        }
        sorted.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        finish(work)?;
        Ok(sorted)
    }
}
