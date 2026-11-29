// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{placement,crossing}.go.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::super::Shape;
use super::super::source_views::{GraphArena, ViewId};
use crate::Error;
use crate::go_rand::GoRand;

mod alignment;
mod crossing;
pub(super) mod inner;
#[cfg(test)]
mod named;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
mod rows;

type RankSlot = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    Node(usize),
    TableColumn,
    Chain(i64),
}

struct RankNode {
    body: Body,
    level: usize,
    rank: usize,
    above: HashSet<RankSlot>,
    below: HashSet<RankSlot>,
    parent: Option<RankSlot>,
    children: Vec<RankSlot>,
    optimize_children: bool,
    is_container: bool,
    dummy_position: Option<crate::Point>,
}

impl RankNode {
    fn new(body: Body, level: usize) -> Self {
        Self {
            body,
            level,
            rank: 0,
            above: HashSet::new(),
            below: HashSet::new(),
            parent: None,
            children: Vec::new(),
            optimize_children: true,
            is_container: false,
            dummy_position: None,
        }
    }
    fn degree(&self, arena: &GraphArena) -> usize {
        match self.body {
            Body::Node(node) => arena.ordered_graph.nodes[node]
                .incident_edges
                .iter()
                .filter(|&&edge| super::is_structural_edge(&arena.ordered_graph.edges[edge]))
                .count(),
            Body::TableColumn | Body::Chain(_) => 2,
        }
    }
}

#[derive(Default)]
pub(super) struct PlacementGraph {
    items: Vec<RankNode>,
    levels: BTreeMap<usize, Vec<RankSlot>>,
}

impl PlacementGraph {
    /// Builds the same per-sibling shuffled placement graph as Go, with a
    /// separate identity for columns and each chained long connection.
    pub(super) fn from_component(
        arena: &GraphArena,
        view: ViewId,
        mut random: Option<&mut GoRand>,
    ) -> Result<Self, Error> {
        let mut graph = Self::default();
        let nodes = graph.create_nodes(arena, view, &arena.view(view).nodes, &mut random)?;
        graph.connect_placement_nodes(arena, view, &nodes)?;
        graph.group_levels(&nodes);
        graph.initialize_ranks();
        graph.break_long_connections(&nodes)?;
        Ok(graph)
    }

    fn insert(&mut self, body: Body, level: usize) -> RankSlot {
        let slot = self.items.len();
        self.items.push(RankNode::new(body, level));
        slot
    }

    fn create_nodes(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        nodes: &[usize],
        random: &mut Option<&mut GoRand>,
    ) -> Result<Vec<RankSlot>, Error> {
        let mut sequence = Vec::with_capacity(nodes.len());
        for &node in nodes {
            let state = &arena.node_state[node];
            let hierarchy = state.hierarchy.ok_or(Error::InvalidGraph)?;
            let level = arena.hierarchy_records[hierarchy.0]
                .levels
                .get(&node)
                .copied()
                .unwrap_or(0);
            let slot = self.insert(Body::Node(node), level);
            sequence.push(slot);
            let children = if arena.ordered_graph.nodes[node].shape == Shape::Table {
                self.items[slot].optimize_children = false;
                (0..state.table_columns)
                    .map(|_| self.insert(Body::TableColumn, level))
                    .collect()
            } else if let Some(children) = arena.containers(view).get(&Some(node)) {
                let children = self.create_nodes(arena, view, children, random)?;
                self.items[slot].is_container = !children.is_empty();
                children
            } else {
                Vec::new()
            };
            for &child in &children {
                self.items[child].parent = Some(slot);
            }
            self.items[slot].children = children;
        }
        if let Some(random) = random {
            random.shuffle(&mut sequence, || Ok::<_, Error>(()))?;
        }
        Ok(sequence)
    }

    fn connect_placement_nodes(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        nodes: &[RankSlot],
    ) -> Result<(), Error> {
        let mut queue = nodes.to_vec();
        let mut placement_slots = HashMap::new();
        for index in 0.. {
            let Some(&slot) = queue.get(index) else {
                break;
            };
            let item = &self.items[slot];
            if let Body::Node(node) = item.body {
                placement_slots.insert(node, slot);
            }
            queue.extend(item.children.iter().copied());
        }
        for &edge in &arena.view(view).edges {
            let record = &arena.ordered_graph.edges[edge];
            let from = *placement_slots
                .get(&record.from)
                .ok_or(Error::InvalidGraph)?;
            let to = *placement_slots.get(&record.to).ok_or(Error::InvalidGraph)?;
            self.connect(from, to);
            if let Some(&[Some(a), Some(b)]) = arena.edge_columns.get(&edge) {
                let a = *self.items[from]
                    .children
                    .get(a)
                    .ok_or(Error::InvalidGraph)?;
                let b = *self.items[to].children.get(b).ok_or(Error::InvalidGraph)?;
                self.connect(a, b);
            }
        }
        Ok(())
    }

    fn connect(&mut self, mut above: RankSlot, mut below: RankSlot) {
        let a = self.items[above].level;
        let b = self.items[below].level;
        if a == b {
            return;
        }
        if a > b {
            std::mem::swap(&mut above, &mut below);
        }
        self.items[above].below.insert(below);
        self.items[below].above.insert(above);
    }

    fn group_levels(&mut self, nodes: &[RankSlot]) {
        for &node in nodes {
            let level = self.items[node].level;
            self.levels.entry(level).or_default().push(node);
        }
    }

    fn initialize_ranks(&mut self) {
        for level in 0..self.levels.len() {
            self.rank_level(level);
        }
    }

    fn rank_level(&mut self, level: usize) {
        let mut pending = self
            .levels
            .get(&level)
            .into_iter()
            .flatten()
            .rev()
            .copied()
            .collect::<Vec<_>>();
        for rank in 0.. {
            let Some(slot) = pending.pop() else {
                break;
            };
            let item = &mut self.items[slot];
            item.rank = rank;
            pending.extend(item.children.iter().rev().copied());
        }
    }

    fn remove_table_columns(&mut self) -> Result<(), Error> {
        let mut level = 0;
        while level < self.levels.len() {
            let row = self.levels.remove(&level).unwrap_or_default();
            let filtered = self.filter_non_columns(row)?;
            self.levels.insert(level, filtered);
            level += 1;
        }
        Ok(())
    }

    fn filter_non_columns(&mut self, entries: Vec<RankSlot>) -> Result<Vec<RankSlot>, Error> {
        let mut retained = Vec::with_capacity(entries.len());
        for slot in entries {
            let omit = match self.items[slot].body {
                Body::TableColumn => true,
                Body::Node(_) => false,
                Body::Chain(_) => {
                    let start = self.find_non_chain(slot, true)?;
                    let end = self.find_non_chain(slot, false)?;
                    self.items[start].body == Body::TableColumn
                        || self.items[end].body == Body::TableColumn
                }
            };
            if !omit {
                let children = std::mem::take(&mut self.items[slot].children);
                self.items[slot].children = self.filter_non_columns(children)?;
                retained.push(slot);
            }
        }
        Ok(retained)
    }

    fn find_non_chain(&self, mut slot: RankSlot, above: bool) -> Result<RankSlot, Error> {
        while let Body::Chain(_) = self.items[slot].body {
            let node = &self.items[slot];
            let adjacent = if above { &node.above } else { &node.below };
            slot = *adjacent.iter().next().ok_or(Error::InvalidGraph)?;
        }
        Ok(slot)
    }

    fn break_long_connections(&mut self, nodes: &[RankSlot]) -> Result<usize, Error> {
        let mut dummies = 0;
        for &node in nodes {
            let level = self.items[node].level;
            let mut long: Vec<_> = self.items[node]
                .below
                .iter()
                .copied()
                .filter(|&below| self.items[below].level > level + 1)
                .collect();
            long.sort_by_key(|&below| (self.items[below].rank, self.items[below].level));
            for below in long {
                self.items[node].below.remove(&below);
                self.items[below].above.remove(&node);
                let mut above = node;
                for l in level + 1..self.items[below].level {
                    dummies += 1;
                    let id = i64::try_from(dummies).map_err(|_| Error::WorkLimit)?;
                    let slot = self.insert(Body::Chain(-id), l);
                    let row = self.levels.entry(l).or_default();
                    self.items[slot].rank = row.len();
                    row.push(slot);
                    self.connect(above, slot);
                    above = slot;
                }
                self.connect(above, below);
            }
            let children = self.items[node].children.clone();
            dummies += self.break_long_connections(&children)?;
        }
        Ok(dummies)
    }
}
