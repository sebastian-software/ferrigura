// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{layout,preprocess_helpers}.go and
// internal/layoutgraph/node.go (table reachability).

use super::{EdgeDirection, Error, Preprocessing, TreeId, TreeMaps};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::layout_graph::Shape;

impl Preprocessing<'_, '_, '_> {
    pub(super) fn extract_trees(&mut self) -> Result<FastHashMap<usize, Vec<TreeId>>, Error> {
        let order = self.container_order()?;
        for &edge in &self.arena.view(self.view).edges {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            let record = self
                .arena
                .ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            if record.from >= self.arena.node_state.len()
                || record.to >= self.arena.node_state.len()
            {
                return Err(Error::InvalidGraph);
            }
        }

        let mut trees = FastHashMap::default();
        for container in order {
            self.step()?;
            let hierarchy = container
                .map_or(self.arena.view(self.view).is_root_hierarchy, |node| {
                    self.arena.node_state[node].force_hierarchy
                });
            if hierarchy {
                continue;
            }
            for (sentinel, roots) in self.extract_trees_in_container(container)? {
                self.step()?;
                trees.insert(sentinel, roots);
            }
        }
        Ok(trees)
    }

    fn extract_trees_in_container(
        &mut self,
        container: Option<usize>,
    ) -> Result<FastHashMap<usize, Vec<TreeId>>, Error> {
        let nodes = self.children(container).to_vec();
        let mut records = FastHashMap::with_capacity_and_hasher(nodes.len(), FastBuildHasher);
        let mut tables = Vec::new();
        for &node in &nodes {
            self.step()?;
            if self.arena.ordered_graph.nodes[node].shape == Shape::Table {
                tables.push(node);
            }
            records.insert(node, self.create_tree(node));
        }

        let mut terminals = self.find_terminals(&tables, &records)?;
        let mut found = TreeMaps::default();
        loop {
            let mut fringe = Vec::new();
            for candidate in self.fringe_nodes(&nodes)? {
                self.step()?;
                if !terminals.contains(&candidate) {
                    fringe.push(candidate);
                }
            }
            if fringe.is_empty() {
                break;
            }

            for &node in &fringe {
                self.step()?;
                if !terminals.contains(&node) {
                    self.attach_fringe_node(node, &records, &mut terminals, &mut found)?;
                }
            }
            for node in fringe {
                self.step()?;
                if !terminals.contains(&node) {
                    self.remove_node_from_graph(node)?;
                    let edge = self
                        .tree(records[&node])
                        .sentinel_edge
                        .ok_or(Error::InvalidGraph)?;
                    self.disconnect_tree_edge(edge)?;
                    self.remove_node_from_container(container, node)?;
                }
            }
        }

        let mut trees = FastHashMap::default();
        for node in self.arena.view(self.view).nodes.clone() {
            self.step()?;
            let Some(roots) = found.roots.get(&node) else {
                continue;
            };
            let roots = self.filter_terminal_trees(roots, &terminals)?;
            if roots.is_empty() {
                continue;
            }
            let (sentinel, roots) = if self.arena.sequences(self.view).contains_key(&node) {
                (node, roots)
            } else {
                self.handle_tree_subgraph(node, container, roots)?
            };
            trees.insert(sentinel, roots);
        }
        self.check()?;
        Ok(trees)
    }

    fn fringe_nodes(&mut self, nodes: &[usize]) -> Result<Vec<usize>, Error> {
        let mut in_set = FastHashSet::with_capacity_and_hasher(nodes.len(), FastBuildHasher);
        for &node in nodes {
            self.step()?;
            in_set.insert(node);
        }

        let mut fringe = Vec::new();
        for &node in nodes {
            self.step()?;
            if let [edge] = self.incident(node)
                && in_set.contains(&self.adjacent(node, *edge)?)
            {
                fringe.push(node);
            }
        }
        Ok(fringe)
    }

    fn find_terminals(
        &mut self,
        tables: &[usize],
        records: &FastHashMap<usize, TreeId>,
    ) -> Result<FastHashSet<usize>, Error> {
        let mut terminals = FastHashSet::default();
        for &table in tables {
            self.step()?;
            if !terminals.contains(&table) {
                for node in self.table_component(table, records)? {
                    self.step()?;
                    terminals.insert(node);
                }
            }
        }
        for &container in self.arena.containers(self.view).keys() {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            terminals.extend(container);
        }
        for &vessel in self.arena.sequences(self.view).keys() {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            terminals.insert(vessel);
        }
        for &node in &self.arena.view(self.view).nodes {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            if !self.arena.node_state[node].nears.is_empty()
                || self.arena.ordered_graph.nodes[node]
                    .fixed_top_left
                    .is_some()
            {
                terminals.insert(node);
            }
        }
        Ok(terminals)
    }

    fn attach_fringe_node(
        &mut self,
        node: usize,
        records: &FastHashMap<usize, TreeId>,
        terminals: &mut FastHashSet<usize>,
        found: &mut TreeMaps,
    ) -> Result<(), Error> {
        let [edge] = self.incident(node) else {
            return Err(Error::InvalidGraph);
        };
        let (edge, sentinel) = (*edge, self.adjacent(node, *edge)?);
        if let [other_edge] = self.incident(sentinel)
            && self.adjacent(sentinel, *other_edge)? == node
            && !terminals.contains(&sentinel)
        {
            terminals.insert(node);
            return Ok(());
        }
        let tree = *records.get(&node).ok_or(Error::InvalidGraph)?;
        self.tree_mut(tree).sentinel_edge = Some(edge);
        found.roots.entry(sentinel).or_default().push(tree);
        found
            .arrowheads
            .entry(sentinel)
            .or_default()
            .insert(self.arrowhead_to(edge, sentinel).into());

        let Some(roots) = found.roots.get(&node) else {
            return Ok(());
        };
        let roots = self.filter_terminal_trees(roots, terminals)?;
        if roots.is_empty() {
            return Ok(());
        }
        let mut directions = FastHashSet::default();
        for &root in &roots {
            self.step()?;
            directions.insert(self.dominant_direction(root, true)?);
        }
        if directions.len() > 1 || found.arrowheads[&node].len() > 1 {
            terminals.insert(node);
        } else {
            for child in roots {
                self.add_child(tree, child)?;
            }
            let direction = self.direction(tree)?;
            if !directions.contains(&EdgeDirection::Undirected)
                && direction != EdgeDirection::Undirected
                && !directions.contains(&direction)
            {
                terminals.insert(sentinel);
            }
        }
        Ok(())
    }

    pub(super) fn arrowhead_to(&self, edge: usize, sentinel: usize) -> &str {
        let record = &self.arena.ordered_graph.edges[edge];
        let from = sentinel == record.from;
        if let Some(names) = self.arena.edge_arrowheads.get(&edge) {
            return &names[usize::from(!from)];
        }
        let present = if from {
            record.source_arrow
        } else {
            record.target_arrow
        };
        if present { "triangle" } else { "" }
    }

    fn filter_terminal_trees(
        &mut self,
        roots: &[TreeId],
        terminals: &FastHashSet<usize>,
    ) -> Result<Vec<TreeId>, Error> {
        let mut output = Vec::new();
        for &root in roots {
            self.step()?;
            if !terminals.contains(&self.tree(root).node) {
                output.push(root);
            }
        }
        Ok(output)
    }

    fn table_component(
        &mut self,
        start: usize,
        scope: &FastHashMap<usize, TreeId>,
    ) -> Result<Vec<usize>, Error> {
        let start_parent = self.arena.ordered_graph.nodes[start].parent;
        let start_graph = self.arena.node_state[start]
            .graph
            .ok_or(Error::InvalidGraph)?;
        let mut reachable = vec![start];
        let mut seen = FastHashSet::from_iter([start]);
        let mut visit = |node, reachable: &mut Vec<_>| {
            if scope.contains_key(&node) && seen.insert(node) {
                reachable.push(node);
            }
        };
        for index in 0.. {
            let Some(&current) = reachable.get(index) else {
                break;
            };
            self.step()?;
            for &edge in &self.arena.ordered_graph.nodes[current].incident_edges {
                self.work
                    .step()
                    .map_err(super::WorkError::into_layout_error)?;
                visit(self.adjacent(current, edge)?, &mut reachable);
            }

            let mut nears = self.ordered_nears(current);
            if self.arena.node_state[current].is_cluster_vessel {
                let cluster = *self
                    .arena
                    .clusters(start_graph)
                    .get(&current)
                    .ok_or(Error::InvalidGraph)?;
                for &member in &self.arena.cluster_records[cluster.0].nodes {
                    nears.extend(self.ordered_nears(member));
                }
            }
            for near in nears {
                self.step()?;
                let effective = self.active_vessel(near).unwrap_or(near);
                if self.arena.ordered_graph.nodes[effective].parent == start_parent {
                    visit(effective, &mut reachable);
                }
            }
        }
        Ok(reachable)
    }

    fn ordered_nears(&self, node: usize) -> Vec<usize> {
        let mut nears: Vec<_> = self.arena.node_state[node].nears.iter().copied().collect();
        nears.sort_by_key(|&slot| self.arena.ordered_graph.nodes[slot].id);
        nears
    }

    fn active_vessel(&self, node: usize) -> Option<usize> {
        let state = &self.arena.node_state[node];
        let active = |vessel: &usize| self.arena.node_state[*vessel].graph.is_some();
        state
            .cluster
            .and_then(|id| self.arena.cluster_records[id.0].vessel)
            .filter(active)
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| self.arena.sequence_records[id.0].vessel)
                    .filter(active)
            })
    }
}
