// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{proximity/herding,layoutgraph/herding}.go.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use super::{GraphArena, SourceEdgeAbduction, ViewId};
use crate::Error;
use crate::layout_graph::{HerdSide, leaf_clusters::Arrangement};
use crate::limits::{Cancellation, WorkError, WorkErrorKind};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct HerdId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum HerdOrientation {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Side(HerdSide),
    None,
}

impl HerdOrientation {
    pub(crate) const fn side(self) -> Option<HerdSide> {
        match self {
            Self::Side(side) => Some(side),
            _ => None,
        }
    }
}

impl GraphArena {
    /// Source SyncHerdFences sets one coordinate against the rounded graph box.
    pub(crate) fn sync_source_herd_fences(&mut self, view: ViewId) -> Result<(), Error> {
        if !self.view(view).nodes.iter().any(|&node| {
            self.node_state[node].herd.is_some()
                && self.ordered_graph.nodes[node].fixed_top_left.is_none()
        }) {
            return Ok(());
        }
        let [minimum, maximum] = self.source_graph_bounds(view, true)?;
        for index in 0..self.view(view).nodes.len() {
            let node = self.view(view).nodes[index];
            if self.ordered_graph.nodes[node].fixed_top_left.is_some() {
                continue;
            }
            let Some(assignment) = self.node_state[node].herd else {
                continue;
            };
            let record = &mut self.herd_records[assignment.0];
            record.value = match record.orientation.side() {
                Some(HerdSide::Top) => minimum.y,
                Some(HerdSide::Right) => maximum.x,
                Some(HerdSide::Bottom) => maximum.y,
                Some(HerdSide::Left) => minimum.x,
                None => continue,
            };
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct HerdAssignment {
    pub(crate) orientation: HerdOrientation,
    pub(crate) value: f64,
    pub(crate) opposite_side_paired: HashSet<usize>,
    pub(crate) same_side_paired: HashSet<usize>,
}

impl HerdAssignment {
    fn pair(&mut self, uncle: usize, same: bool) {
        if same {
            self.same_side_paired.insert(uncle);
        } else {
            self.opposite_side_paired.insert(uncle);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AssignHerdsError {
    Cancelled(WorkError),
    MissingAbduction,
    MissingUncleChildren(usize),
    InvalidCousinSide(usize),
    InconsistentSide(usize, HerdOrientation, HerdOrientation),
    MissingCousinAncestor(usize),
}

impl AssignHerdsError {
    pub(crate) fn into_layout_error(self) -> crate::Error {
        match self {
            Self::Cancelled(error) => error.into_layout_error(),
            _ => crate::Error::InvalidGraph,
        }
    }
}

#[derive(Default)]
struct Group {
    members: Vec<usize>,
    cousins: HashMap<usize, Vec<usize>>,
}

struct Component {
    members: Vec<usize>,
    uncles: Vec<usize>,
}

fn check(cancellation: Cancellation<'_>) -> Result<(), AssignHerdsError> {
    cancellation.reason().map_or(Ok(()), |reason| {
        Err(AssignHerdsError::Cancelled(WorkError {
            location: "AssignHerds",
            kind: WorkErrorKind::Cancelled(reason),
        }))
    })
}

impl GraphArena {
    pub(crate) fn herd_assignment(&self, node: usize) -> Option<&HerdAssignment> {
        self.node_state[node]
            .herd
            .map(|id| &self.herd_records[id.0])
    }

    pub(crate) fn assign_herds(
        &mut self,
        view: ViewId,
        root: Option<usize>,
        abductions: &[SourceEdgeAbduction],
        cancellation: Cancellation<'_>,
    ) -> Result<(), AssignHerdsError> {
        check(cancellation)?;
        let mut groups = self.group_sheep(view, root, abductions.iter().map(Some), cancellation)?;
        groups.retain(|_, group| group.members.len() > 1);
        let mut order: Vec<_> = groups.keys().copied().collect();
        order.sort_unstable_by_key(|&node| self.ordered_graph.nodes[node].id);
        let components = connected_herds(&order, &groups, cancellation)?;
        let mut unbiased = 0;
        for component in components {
            self.assign_herd_component(view, &groups, &component, &mut unbiased, cancellation)?;
        }
        self.apply_herd_virally(&order, &groups, cancellation)?;
        for uncle in order {
            for &node in &groups[&uncle].members {
                if self.node_state[node].is_cluster_vessel
                    && let Some(side) = self
                        .herd_assignment(node)
                        .and_then(|record| record.orientation.side())
                {
                    let cluster = self.clusters(view)[&node];
                    let arrangement = &mut self.cluster_records[cluster.0].arrangement;
                    match (side, *arrangement) {
                        (HerdSide::Top | HerdSide::Bottom, Some(Arrangement::Column)) => {
                            *arrangement = Some(Arrangement::Row);
                        }
                        (HerdSide::Left | HerdSide::Right, Some(Arrangement::Row)) => {
                            *arrangement = Some(Arrangement::Column);
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    fn group_sheep<'a>(
        &self,
        view: ViewId,
        root: Option<usize>,
        abductions: impl ExactSizeIterator<Item = Option<&'a SourceEdgeAbduction>> + Clone,
        cancellation: Cancellation<'_>,
    ) -> Result<HashMap<usize, Group>, AssignHerdsError> {
        let mut groups = HashMap::<usize, Group>::new();
        let mut used = vec![false; abductions.len()];
        let children = self
            .containers(view)
            .get(&root)
            .map_or(&[][..], Vec::as_slice);
        for &node in children {
            check(cancellation)?;
            for (index, abduction) in abductions.clone().enumerate() {
                check(cancellation)?;
                if used[index] {
                    continue;
                }
                let edge = abduction.ok_or(AssignHerdsError::MissingAbduction)?;
                let from = edge
                    .original_from
                    .and_then(|node| self.near_group_vessel(node));
                let to = edge
                    .original_to
                    .and_then(|node| self.near_group_vessel(node));
                let pair = if edge.original_to.is_some() && self.herd_contains(node, from) {
                    (to, edge.current_to)
                } else if edge.original_from.is_some() && self.herd_contains(node, to) {
                    (from, edge.current_from)
                } else {
                    continue;
                };
                let (Some(mut cousin), current) = pair else {
                    continue;
                };
                if current.is_some_and(|node| !self.node_state[node].is_container)
                    || self.owning_container(cousin).is_none()
                {
                    continue;
                }

                used[index] = true;
                while self.owning_container(cousin) != current {
                    let parent = self.node_state[cousin].cluster.is_some()
                        || self.node_state[cousin].sequence.is_some();
                    cousin = if parent {
                        self.near_group_vessel(cousin)
                    } else {
                        self.owning_container(cousin)
                    }
                    .ok_or(AssignHerdsError::MissingCousinAncestor(cousin))?;
                }
                let Some(uncle) = self
                    .owning_container(cousin)
                    .filter(|&node| self.node_state[node].is_container)
                else {
                    continue;
                };
                let group = groups.entry(uncle).or_default();
                match group.cousins.entry(node) {
                    Entry::Occupied(mut entry) => entry.get_mut().push(cousin),
                    Entry::Vacant(entry) => {
                        group.members.push(node);
                        entry.insert(vec![cousin]);
                    }
                }
            }
        }
        Ok(groups)
    }

    fn herd_contains(&self, ancestor: usize, mut node: Option<usize>) -> bool {
        while let Some(slot) = node {
            if slot == ancestor {
                return true;
            }
            node = self.ancestry_parent(slot);
        }
        false
    }

    fn placed_herd_uncle(&self, view: ViewId, uncle: usize) -> Result<bool, AssignHerdsError> {
        let first = self
            .containers(view)
            .get(&Some(uncle))
            .and_then(|children| children.first())
            .ok_or(AssignHerdsError::MissingUncleChildren(uncle))?;
        Ok(self.node_state[*first].top_left.is_some())
    }

    fn assign_herd_component(
        &mut self,
        view: ViewId,
        groups: &HashMap<usize, Group>,
        component: &Component,
        unbiased: &mut usize,
        cancellation: Cancellation<'_>,
    ) -> Result<(), AssignHerdsError> {
        let mut sides = HerdSide::ORDERED.to_vec();
        let mut preferred = None;
        for &uncle in &component.uncles {
            check(cancellation)?;
            if !self.placed_herd_uncle(view, uncle)? {
                continue;
            }
            let container = &self.ordered_graph.nodes[uncle];
            let group = &groups[&uncle];
            for &node in &group.members {
                for &cousin in &group.cousins[&node] {
                    let Some(assignment) = self.herd_assignment(cousin) else {
                        continue;
                    };
                    let side = assignment
                        .orientation
                        .side()
                        .ok_or(AssignHerdsError::InvalidCousinSide(cousin))?;
                    let opposite = side.opposite();
                    let both = side.can_use_both([container.width, container.height]);
                    sides.retain(|&candidate| candidate == opposite || both && candidate == side);
                    if preferred.is_none() {
                        preferred = Some(
                            if both
                                && assignment.same_side_paired.len()
                                    < assignment.opposite_side_paired.len()
                            {
                                side
                            } else {
                                opposite
                            },
                        );
                    }
                }
            }
        }
        if sides.is_empty() {
            for &node in &component.members {
                self.node_state[node].herd = None;
            }
            return Ok(());
        }
        let side = preferred.map_or_else(
            || {
                let side = sides[*unbiased % sides.len()];
                *unbiased += 1;
                side
            },
            |candidate| {
                if sides.contains(&candidate) {
                    candidate
                } else {
                    sides[0]
                }
            },
        );
        for &node in &component.members {
            self.replace_herd_assignment(
                node,
                HerdAssignment {
                    orientation: HerdOrientation::Side(side),
                    ..HerdAssignment::default()
                },
            );
        }

        for &uncle in &component.uncles {
            if !self.placed_herd_uncle(view, uncle)? {
                continue;
            }
            let group = &groups[&uncle];
            for &node in &group.members {
                for &cousin in &group.cousins[&node] {
                    let Some(cousin_herd) = self.node_state[cousin].herd else {
                        continue;
                    };
                    let own_herd = self.node_state[node].herd.expect("assigned herd member");
                    let same =
                        self.herd_records[cousin_herd.0].orientation == HerdOrientation::Side(side);
                    self.herd_records[own_herd.0].pair(uncle, same);
                    self.herd_records[cousin_herd.0].pair(uncle, same);
                }
            }
        }
        Ok(())
    }

    fn replace_herd_assignment(&mut self, node: usize, assignment: HerdAssignment) {
        let slot = self.herd_records.len();
        self.herd_records.push(assignment);
        self.node_state[node].herd = Some(HerdId(slot));
    }

    fn apply_herd_virally(
        &mut self,
        order: &[usize],
        groups: &HashMap<usize, Group>,
        cancellation: Cancellation<'_>,
    ) -> Result<(), AssignHerdsError> {
        loop {
            check(cancellation)?;
            let mut changed = false;
            for uncle in order {
                check(cancellation)?;
                let members = &groups[uncle].members;
                let known = members
                    .iter()
                    .filter_map(|&node| self.node_state[node].herd)
                    .find_map(|id| {
                        let side = self.herd_records[id.0].orientation;
                        (side != HerdOrientation::None).then_some((id, side))
                    });
                if let Some((source, expected)) = known {
                    for &node in members {
                        if let Some(current) = self.herd_assignment(node) {
                            let actual = current.orientation;
                            if actual != HerdOrientation::None && actual != expected {
                                return Err(AssignHerdsError::InconsistentSide(
                                    node, actual, expected,
                                ));
                            }
                        } else {
                            self.replace_herd_assignment(node, self.herd_records[source.0].clone());
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }
}

fn connected_herds(
    order: &[usize],
    groups: &HashMap<usize, Group>,
    cancellation: Cancellation<'_>,
) -> Result<Vec<Component>, AssignHerdsError> {
    let mut by_node = HashMap::<usize, Vec<usize>>::new();
    for &uncle in order {
        for &node in &groups[&uncle].members {
            by_node.entry(node).or_default().push(uncle);
        }
    }
    let mut seen_uncles = HashSet::new();
    let mut seen_nodes = HashSet::new();
    let mut components = Vec::new();
    for &uncle in order {
        if !seen_uncles.insert(uncle) {
            continue;
        }
        let mut component = Component {
            members: Vec::new(),
            uncles: vec![uncle],
        };
        let mut index = 0;
        while let Some(group) = component.uncles.get(index) {
            check(cancellation)?;
            for &node in &groups[group].members {
                if seen_nodes.insert(node) {
                    component.members.push(node);
                    component.uncles.extend(
                        by_node[&node]
                            .iter()
                            .copied()
                            .filter(|&related| seen_uncles.insert(related)),
                    );
                }
            }
            index += 1;
        }
        components.push(component);
    }
    Ok(components)
}

#[cfg(test)]
mod tests;
