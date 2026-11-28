// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/proximity/herding.go.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::layout_graph::LayoutGraph;
use crate::{Error, valid_dimension};

use super::{Abduction, Scope};

use super::FittedContainer;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HerdSide {
    Top,
    Right,
    Bottom,
    Left,
}

impl HerdSide {
    pub(crate) const ORDERED: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    pub(crate) const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }

    pub(crate) fn can_use_both(self, [width, height]: [f64; 2]) -> bool {
        match self {
            Self::Top | Self::Bottom => width >= 2.0 * height,
            Self::Left | Self::Right => height >= 2.0 * width,
        }
    }
}

struct Assignment {
    side: HerdSide,
    same: HashSet<i64>,
    opposite: HashSet<i64>,
}

impl Assignment {
    fn new(side: HerdSide) -> Self {
        Self {
            side,
            same: HashSet::new(),
            opposite: HashSet::new(),
        }
    }

    fn pair(&mut self, uncle: i64, same: bool) {
        if same {
            self.same.insert(uncle);
        } else {
            self.opposite.insert(uncle);
        }
    }
}

#[derive(Default)]
struct Group {
    members: Vec<i64>,
    cousins: HashMap<i64, Vec<i64>>,
}

pub(super) struct Herds<'a> {
    graph: &'a LayoutGraph,
    node_slots: &'a HashMap<i64, usize>,
    fitted: HashMap<i64, [f64; 2]>,
    completed: HashSet<i64>,
    assignments: HashMap<i64, Assignment>,
}

impl<'a> Herds<'a> {
    pub(super) fn new(
        graph: &'a LayoutGraph,
        node_slots: &'a HashMap<i64, usize>,
        containers: &[FittedContainer],
    ) -> Result<Self, Error> {
        let mut fitted = HashMap::new();
        for entry in containers {
            let slot = *node_slots.get(&entry.id).ok_or(Error::InvalidGraph)?;
            if graph.nodes[slot].children.is_empty()
                || !valid_dimension(entry.width)
                || !valid_dimension(entry.height)
                || fitted
                    .insert(entry.id, [entry.width, entry.height])
                    .is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
        Ok(Self {
            graph,
            node_slots,
            fitted,
            completed: HashSet::new(),
            assignments: HashMap::new(),
        })
    }

    pub(super) fn complete(&mut self, container: Option<i64>) -> Result<(), Error> {
        if let Some(id) = container {
            if !self.fitted.contains_key(&id) {
                return Err(Error::InvalidGraph);
            }
            self.completed.insert(id);
        }
        Ok(())
    }

    pub(super) fn complete_fitted(&mut self, container: &FittedContainer) {
        self.fitted
            .insert(container.id, [container.width, container.height]);
        self.completed.insert(container.id);
    }

    pub(super) fn side(&self, node: i64) -> Option<HerdSide> {
        self.assignments.get(&node).map(|a| a.side)
    }

    pub(super) fn assign(
        &mut self,
        scope: &Scope,
        inherited: &[Abduction],
        work: &mut usize,
    ) -> Result<(), Error> {
        let groups = self.group_sheep(scope, inherited, work)?;
        let mut unbiased = 0;
        for (uncles, members) in connected_groups(&groups) {
            let mut possible = HerdSide::ORDERED.to_vec();
            let mut preferred = None;
            for &uncle in &uncles {
                if !self.completed.contains(&uncle) {
                    continue;
                }
                let group = &groups[&uncle];
                let cousins = group.members.iter().flat_map(|node| &group.cousins[node]);
                for assignment in cousins.filter_map(|node| self.assignments.get(node)) {
                    let both = assignment.side.can_use_both(self.fitted[&uncle]);
                    let opposite = assignment.side.opposite();
                    possible.retain(|&side| side == opposite || both && side == assignment.side);
                    preferred.get_or_insert({
                        if both && assignment.same.len() < assignment.opposite.len() {
                            assignment.side
                        } else {
                            opposite
                        }
                    });
                }
            }
            if possible.is_empty() {
                for node in members {
                    self.assignments.remove(&node);
                }
                continue;
            }
            let preferred = preferred.map_or_else(
                || {
                    let selected = possible[unbiased % possible.len()];
                    unbiased += 1;
                    selected
                },
                |side| {
                    if possible.contains(&side) {
                        side
                    } else {
                        possible[0]
                    }
                },
            );
            for node in members {
                self.assignments.insert(node, Assignment::new(preferred));
            }
            for uncle in uncles {
                if !self.completed.contains(&uncle) {
                    continue;
                }
                let group = &groups[&uncle];
                for &node in &group.members {
                    for cousin in &group.cousins[&node] {
                        let Some(side) = self.side(*cousin) else {
                            continue;
                        };
                        let same = side == preferred;
                        if let Some(assignment) = self.assignments.get_mut(&node) {
                            assignment.pair(uncle, same);
                        }
                        if let Some(assignment) = self.assignments.get_mut(cousin) {
                            assignment.pair(uncle, same);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn group_sheep(
        &self,
        scope: &Scope,
        inherited: &[Abduction],
        work: &mut usize,
    ) -> Result<HashMap<i64, Group>, Error> {
        let mut groups = HashMap::<_, Group>::new();
        let mut used = vec![false; inherited.len()];
        for &member in &scope.nodes {
            for (used, rebound) in used.iter_mut().zip(inherited) {
                if *used {
                    continue;
                }
                *work = work.checked_sub(1).ok_or(Error::WorkLimit)?;
                let endpoints = [rebound.original_from, rebound.original_to];
                let peer = if self.descends_from(endpoints[0], member) {
                    (endpoints[1], rebound.current_to)
                } else if self.descends_from(endpoints[1], member) {
                    (endpoints[0], rebound.current_from)
                } else {
                    continue;
                };
                let (Some(mut cousin), Some(uncle)) = peer else {
                    continue;
                };
                if self.graph.nodes[self.node_slots[&uncle]]
                    .children
                    .is_empty()
                    || self.parent(cousin).is_none()
                {
                    continue;
                }
                *used = true;
                while self.parent(cousin) != Some(uncle) {
                    cousin = self.parent(cousin).ok_or(Error::InvalidGraph)?;
                }
                let group = groups.entry(uncle).or_default();
                let relatives = group.cousins.entry(member).or_insert_with(|| {
                    group.members.push(member);
                    Vec::new()
                });
                relatives.push(cousin);
            }
        }
        groups.retain(|_, group| group.members.len() > 1);
        Ok(groups)
    }

    fn descends_from(&self, node: Option<i64>, ancestor: i64) -> bool {
        let mut node = node;
        while let Some(id) = node {
            if id == ancestor {
                return true;
            }
            node = self.parent(id);
        }
        false
    }

    fn parent(&self, node: i64) -> Option<i64> {
        self.graph.nodes[self.node_slots[&node]]
            .parent
            .map(|parent| self.graph.nodes[parent].id)
    }
}

fn connected_groups(groups: &HashMap<i64, Group>) -> Vec<(Vec<i64>, Vec<i64>)> {
    let mut order: Vec<_> = groups.keys().copied().collect();
    order.sort_unstable();
    let mut by_member = HashMap::<_, Vec<_>>::new();
    for &uncle in &order {
        for &node in &groups[&uncle].members {
            by_member.entry(node).or_default().push(uncle);
        }
    }
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_members = HashSet::new();
    for uncle in order {
        if !seen.insert(uncle) {
            continue;
        }
        let mut uncles = vec![uncle];
        let mut members = Vec::new();
        let mut cursor = 0;
        while let Some(related) = uncles.get(cursor).copied() {
            cursor += 1;
            for &member in &groups[&related].members {
                if seen_members.insert(member) {
                    members.push(member);
                    uncles.extend(
                        by_member[&member]
                            .iter()
                            .copied()
                            .filter(|id| seen.insert(*id)),
                    );
                }
            }
        }
        result.push((uncles, members));
    }
    result
}

#[cfg(test)]
mod tests;
