// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/grouping/step_paths.go.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::limits::{WorkError, WorkGuard};

/// The source membership and eligibility facts of a candidate step.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepNode {
    pub id: i64,
    pub active: bool,
    pub is_step: bool,
    pub invisible: bool,
    pub container: bool,
    pub fixed: bool,
    pub remembered: bool,
}

impl StepNode {
    fn eligible(self) -> bool {
        self.active
            && self.is_step
            && !self.invisible
            && !self.container
            && !self.fixed
            && !self.remembered
    }
}

/// Facts consulted before an explicit connector can be represented by a wedge.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepTransition {
    pub from: usize,
    pub to: usize,
    pub source_arrow: bool,
    pub target_arrow: bool,
    pub ordinary_arrowheads: bool,
    pub keep_explicit: bool,
    pub invisible: bool,
    pub curved: bool,
    pub table_column: bool,
    pub captioned: bool,
    pub styled: bool,
}

impl StepTransition {
    fn implicit(self) -> bool {
        !self.keep_explicit
            && self.from != self.to
            && !self.invisible
            && !self.curved
            && !self.table_column
            && !self.captioned
            && !self.styled
            && self.ordinary_arrowheads
            && !(self.source_arrow && self.target_arrow)
    }

    fn neighbor(self, node: usize) -> usize {
        if self.from == node {
            self.to
        } else {
            self.from
        }
    }

    pub(super) fn points_to(self, node: usize) -> bool {
        self.from == node && self.source_arrow || self.to == node && self.target_arrow
    }
}

/// The ordered source graph view used by step discovery and defining-edge validation.
pub trait StepGraph {
    fn step_node(&self, node: usize) -> Option<StepNode>;
    fn step_edge(&self, edge: usize) -> Option<StepTransition>;
    fn incidence(&self, node: usize) -> &[usize];
    fn rightward_row(&self, first: usize) -> bool;
}

type CheckPath<'a> = dyn Fn(&[usize], &mut WorkGuard<'_>) -> Result<bool, Error> + 'a;

/// Discovers complete step paths in one source container's ordered children.
///
/// # Errors
/// Returns malformed graph references, cancellation, and work limit errors.
pub fn identify_sequences(
    graph: &impl StepGraph,
    children: &[usize],
    work: &mut WorkGuard<'_>,
    check: &CheckPath<'_>,
) -> Result<Vec<Vec<usize>>, Error> {
    let mut steps = Vec::new();
    for &node in children {
        step(work)?;
        if graph.step_node(node).ok_or(Error::InvalidGraph)?.eligible() {
            steps.push(node);
        }
    }
    if steps.len() < 2 || !graph.rightward_row(steps[0]) {
        return Ok(Vec::new());
    }
    let network = StepNetwork::new(graph, &steps, work)?;
    let mut seen = HashSet::with_capacity(steps.len());
    let mut sequences = Vec::new();
    for node in steps {
        if !seen.contains(&node) {
            let component = network.collect(node, &mut seen, false, work)?;
            sequences.extend(network.paths(&component, work, check)?);
        }
    }
    Ok(sequences)
}

struct StepNetwork<'a, G> {
    graph: &'a G,
    links: HashMap<usize, Vec<usize>>,
    parallel: HashSet<usize>,
}

impl<'a, G: StepGraph> StepNetwork<'a, G> {
    fn new(graph: &'a G, steps: &[usize], work: &mut WorkGuard<'_>) -> Result<Self, Error> {
        let mut network = Self {
            graph,
            links: steps.iter().map(|&slot| (slot, Vec::new())).collect(),
            parallel: HashSet::new(),
        };
        let mut first = HashMap::new();
        for &node in steps {
            let id = graph.step_node(node).ok_or(Error::InvalidGraph)?.id;
            for &edge in graph.incidence(node) {
                step(work)?;
                let transition = network.edge(edge)?;
                if transition.from != node || !network.links.contains_key(&transition.to) {
                    continue;
                }
                network
                    .links
                    .get_mut(&node)
                    .ok_or(Error::InvalidGraph)?
                    .push(edge);
                network
                    .links
                    .get_mut(&transition.to)
                    .ok_or(Error::InvalidGraph)?
                    .push(edge);
                let target = graph
                    .step_node(transition.to)
                    .ok_or(Error::InvalidGraph)?
                    .id;
                let pair = (id.min(target), id.max(target));
                match first.entry(pair) {
                    Entry::Vacant(entry) => {
                        entry.insert(edge);
                    }
                    Entry::Occupied(entry) => {
                        network.parallel.insert(*entry.get());
                        network.parallel.insert(edge);
                    }
                }
            }
        }
        Ok(network)
    }

    fn edge(&self, edge: usize) -> Result<StepTransition, Error> {
        self.graph.step_edge(edge).ok_or(Error::InvalidGraph)
    }

    fn collect(
        &self,
        start: usize,
        seen: &mut HashSet<usize>,
        split: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        let mut nodes = vec![start];
        seen.insert(start);
        let mut next = 0;
        while let Some(&node) = nodes.get(next) {
            next += 1;
            for &edge in &self.links[&node] {
                step(work)?;
                let neighbor = self.edge(edge)?.neighbor(node);
                if !(split && self.parallel.contains(&edge)) && seen.insert(neighbor) {
                    nodes.push(neighbor);
                }
            }
        }
        Ok(nodes)
    }

    fn paths(
        &self,
        component: &[usize],
        work: &mut WorkGuard<'_>,
        check: &CheckPath<'_>,
    ) -> Result<Vec<Vec<usize>>, Error> {
        if component.len() < 2 {
            return Ok(Vec::new());
        }
        if self.parallel.is_empty() {
            return Ok(self
                .ordered_path(component, work, check)?
                .into_iter()
                .collect());
        }
        let mut seen = HashSet::new();
        let mut part = HashMap::new();
        let mut paths = Vec::new();
        for &node in component {
            step(work)?;
            if seen.contains(&node) {
                continue;
            }
            let group = self.collect(node, &mut seen, true, work)?;
            let Some(path) = self.ordered_path(&group, work, check)? else {
                return Ok(Vec::new());
            };
            for &member in &path {
                part.insert(member, paths.len());
            }
            paths.push(path);
        }
        for &node in component {
            for &edge in &self.links[&node] {
                step(work)?;
                if self.parallel.contains(&edge) {
                    let transition = self.edge(edge)?;
                    if part[&transition.from] == part[&transition.to] {
                        return Ok(Vec::new());
                    }
                }
            }
        }
        Ok(paths)
    }

    fn ordered_path(
        &self,
        group: &[usize],
        work: &mut WorkGuard<'_>,
        check: &CheckPath<'_>,
    ) -> Result<Option<Vec<usize>>, Error> {
        let mut ends = Vec::new();
        for &node in group {
            let mut degree = 0;
            for &edge in &self.links[&node] {
                step(work)?;
                if self.parallel.contains(&edge) {
                    continue;
                }
                if !self.edge(edge)?.implicit() {
                    return Ok(None);
                }
                degree += 1;
            }
            match degree {
                1 => ends.push(node),
                2 => (),
                _ => return Ok(None),
            }
        }
        let [first, last] = ends.as_slice() else {
            return Ok(None);
        };
        for &start in [first, last] {
            let mut path = Vec::new();
            let mut previous = None;
            let mut current = Some(start);
            while let Some(node) = current {
                path.push(node);
                current = None;
                for &edge in &self.links[&node] {
                    step(work)?;
                    if previous == Some(edge) || self.parallel.contains(&edge) {
                        continue;
                    }
                    let transition = self.edge(edge)?;
                    if !transition.points_to(node) {
                        current = Some(transition.neighbor(node));
                        previous = Some(edge);
                    }
                    break;
                }
            }
            if path.len() == group.len() {
                return Ok(check(&path, work)?.then_some(path));
            }
        }
        Ok(None)
    }
}

fn step(guard: &mut WorkGuard<'_>) -> Result<(), Error> {
    guard.step().map_err(WorkError::into_layout_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS};

    struct RememberedSteps;

    impl StepGraph for RememberedSteps {
        fn step_node(&self, node: usize) -> Option<StepNode> {
            Some(StepNode {
                id: i64::try_from(node).ok()? + 1,
                active: true,
                is_step: true,
                invisible: false,
                container: false,
                fixed: false,
                remembered: true,
            })
        }

        fn step_edge(&self, _: usize) -> Option<StepTransition> {
            Some(StepTransition {
                from: 0,
                to: 1,
                source_arrow: false,
                target_arrow: false,
                ordinary_arrowheads: true,
                keep_explicit: false,
                invisible: false,
                curved: false,
                table_column: false,
                captioned: false,
                styled: false,
            })
        }

        fn incidence(&self, _: usize) -> &[usize] {
            &[0]
        }

        fn rightward_row(&self, _: usize) -> bool {
            true
        }
    }

    #[test]
    fn remembered_inactive_steps_are_not_rediscovered() {
        let mut work = WorkGuard::acquire(
            Some(Cancellation::None),
            "IdentifySequences",
            MAX_ENGINE_WORK_UNITS,
        )
        .unwrap();
        let rows =
            identify_sequences(&RememberedSteps, &[0, 1], &mut work, &|_, _| Ok(true)).unwrap();
        assert!(rows.is_empty());
    }
}
