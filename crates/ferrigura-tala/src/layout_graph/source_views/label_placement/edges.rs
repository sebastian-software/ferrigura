// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,edge_placement,guard}.go.

use std::collections::HashMap;

use super::*;
use crate::label_geometry::route::source_label_route_length;
use crate::labeling::{
    LabelCandidate, LabelSelection, NodeObstacle, SourceEdgeLabelSearch, best_clear_pair, unlocked,
};
use crate::layout_graph::source_views::EdgeLabelState;
use crate::limits::{MAX_TOPOLOGY_DEPTH, sort_checked};
use crate::quality::routes::guarded_shared_obstacles;

impl LabelPlacement<'_> {
    pub(super) fn edge_label_plan(
        &self,
        obstacles: Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<Vec<(usize, EdgeLabelState)>, Error> {
        self.edge_label_plan_for(obstacles, None, work)
    }

    pub(super) fn edge_label_plan_for(
        &self,
        mut obstacles: Vec<Box>,
        requested: Option<&[usize]>,
        work: &mut LabelWork<'_>,
    ) -> Result<Vec<(usize, EdgeLabelState)>, Error> {
        let graph = self.arena.view(self.view);
        let routes: Vec<_> = graph.edges.iter().map(|&slot| self.route(slot)).collect();
        let shared = guarded_shared_obstacles(&routes, || work.add(1))?;
        let indices: Vec<_> = if let Some(requested) = requested {
            let slots: HashMap<_, _> = graph
                .edges
                .iter()
                .enumerate()
                .map(|(index, &edge)| (edge, index))
                .collect();
            requested
                .iter()
                .map(|slot| slots.get(slot).copied().ok_or(Error::InvalidGraph))
                .collect::<Result<_, _>>()?
        } else {
            (0..graph.edges.len()).collect()
        };
        let mut order = Vec::new();
        for index in indices {
            let slot = graph.edges[index];
            work.add(1)?;
            let edge = &self.arena.ordered_graph.edges[slot];
            let state = self
                .arena
                .edge_labels
                .get(&slot)
                .copied()
                .unwrap_or_default();
            if edge.label.is_some() && edge.from != edge.to && !state.fixed {
                order.push(index);
            }
        }
        let order = sorted_selection(&routes, &order, work)?;
        let selection = EdgeSelection {
            placement: self,
            edges: &graph.edges,
            routes: &routes,
            order,
            shared: &shared,
        };
        let selected = selection.place(&mut obstacles, work)?;
        Ok(selection
            .order
            .into_iter()
            .zip(selected)
            .map(|(index, chosen)| {
                let slot = graph.edges[index];
                (
                    slot,
                    EdgeLabelState {
                        anchor: Some(chosen.anchor),
                        percentage: chosen.percentage,
                        fixed: false,
                    },
                )
            })
            .collect())
    }
}

fn sorted_selection(
    routes: &[&[Point]],
    requested: &[usize],
    work: &mut LabelWork<'_>,
) -> Result<Vec<usize>, Error> {
    let mut result = Vec::with_capacity(requested.len());
    for &index in requested {
        work.add(1)?;
        let length = source_label_route_length(routes[index], || work.add(1))?;
        result.push((index, routes[index].len() == 2, length));
    }
    sort_checked(
        &mut result,
        |a, b| if a.1 == b.1 { a.2 < b.2 } else { !a.1 },
        || work.add(1),
    )?;
    work.finish()?;
    Ok(result.into_iter().map(|entry| entry.0).collect())
}

struct EdgeSelection<'a, 'graph> {
    placement: &'a LabelPlacement<'graph>,
    edges: &'a [usize],
    routes: &'a [&'a [Point]],
    order: Vec<usize>,
    shared: &'a [Box],
}

impl EdgeSelection<'_, '_> {
    fn search(
        &self,
        index: usize,
        labels: &[Box],
        repair_conflicts: Option<u32>,
        work: &mut LabelWork<'_>,
    ) -> Result<LabelSelection, Error> {
        let route = self.order[index];
        let slot = self.edges[route];
        let arena = self.placement.arena;
        let graph = arena.view(self.placement.view);
        let edge = &arena.ordered_graph.edges[slot];
        let measured = edge.label.as_ref().ok_or(Error::InvalidGraph)?;
        let hint = arena.edge_labels.get(&slot).copied().unwrap_or_default();
        for _ in self.edges {
            work.add(1)?;
        }
        let cluster = self.placement.cluster_search(
            slot,
            self.edges,
            !hint.anchor.is_some_and(unlocked),
            work,
        )?;
        let mut ancestors = Vec::new();
        let mut others = Vec::new();
        for &node in &graph.nodes {
            work.add(1)?;
            let from = descendant(arena, edge.from, node, work)?;
            let to = descendant(arena, edge.to, node, work)?;
            let obstacle = NodeObstacle {
                body: arena.node_box(node)?.ok_or(Error::InvalidGraph)?,
                is_container: arena.node_state[node].is_container,
            };
            if (from || to) && node != edge.from && node != edge.to {
                ancestors.push(obstacle);
            } else {
                others.push(obstacle);
            }
        }
        SourceEdgeLabelSearch {
            route,
            routes: self.routes,
            hint: hint.anchor,
            percentage: hint.percentage,
            width: measured.width,
            height: measured.height,
            ancestors: &ancestors,
            others: &others,
            labels,
            shared: self.shared,
            repair_conflicts,
            cluster: cluster.as_ref(),
        }
        .pick(work)
    }

    fn place(
        &self,
        obstacles: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<Vec<LabelCandidate>, Error> {
        let fixed = obstacles.len();
        let mut chosen = Vec::with_capacity(self.order.len());
        let mut collisions = Vec::new();
        for index in 0..self.order.len() {
            work.add(1)?;
            let best = self.search(index, obstacles, None, work)?.best;
            obstacles.push(best.body);
            chosen.push(best);
            if best.conflicts != 0 {
                collisions.push(index);
            }
        }
        if !collisions.is_empty() {
            let mut repair_work = work.repair_scope();
            let mut repair = Repair {
                selection: self,
                fixed,
                obstacles,
                chosen: &mut chosen,
            };
            for index in collisions {
                match repair.resolve(index, &mut repair_work) {
                    Err(Error::WorkLimit) => break,
                    value => value?,
                }
            }
            work.accept_repair(repair_work);
        }
        work.finish()?;
        Ok(chosen)
    }
}

struct Repair<'a, 'graph> {
    selection: &'a EdgeSelection<'a, 'graph>,
    fixed: usize,
    obstacles: &'a mut [Box],
    chosen: &'a mut [LabelCandidate],
}

impl Repair<'_, '_> {
    fn alternatives(
        &self,
        index: usize,
        partner: Option<usize>,
        conflicts: u32,
        work: &mut LabelWork<'_>,
    ) -> Result<LabelSelection, Error> {
        let mut remaining = Vec::new();
        let mut owners = Vec::new();
        for (slot, &obstacle) in self.obstacles.iter().enumerate() {
            work.add(1)?;
            if slot != self.fixed + index
                && Some(slot) != partner.map(|partner| self.fixed + partner)
            {
                remaining.push(obstacle);
                owners.push(slot);
            }
        }
        let mut choices = self
            .selection
            .search(index, &remaining, Some(conflicts), work)?;
        for selection in &mut choices.choices {
            selection.blocker = selection.blocker.map(|position| owners[position]);
        }
        Ok(choices)
    }

    fn resolve(&mut self, index: usize, work: &mut LabelWork<'_>) -> Result<(), Error> {
        let choices = self.alternatives(index, None, 1, work)?;
        if choices.best.conflicts == 0 {
            self.update(index, choices.best);
            return Ok(());
        }
        if choices.choices.is_empty() {
            return Ok(());
        }
        let mut blocked = HashMap::<usize, Vec<LabelCandidate>>::new();
        for choice in choices.choices {
            if let Some(position) = choice.blocker {
                blocked.entry(position).or_default().push(choice);
            }
        }
        for partner in (0..self.selection.order.len()).rev() {
            work.add(1)?;
            let Some(options) = blocked.get(&(self.fixed + partner)) else {
                continue;
            };
            let other = self.alternatives(partner, Some(index), 0, work)?;
            if let Some((a, b)) = best_clear_pair(options, &other.choices, work)? {
                self.update(index, a);
                self.update(partner, b);
                break;
            }
        }
        Ok(())
    }

    fn update(&mut self, index: usize, candidate: LabelCandidate) {
        self.chosen[index] = candidate;
        self.obstacles[self.fixed + index] = candidate.body;
    }
}

fn descendant(
    arena: &GraphArena,
    start: usize,
    ancestor: usize,
    work: &mut LabelWork<'_>,
) -> Result<bool, Error> {
    let mut current = Some(start);
    let mut depth = 0;
    while let Some(node) = current {
        if node == ancestor {
            return Ok(true);
        }
        if depth >= MAX_TOPOLOGY_DEPTH {
            return Err(Error::WorkLimit);
        }
        work.add(1)?;
        current = arena.ancestry_parent(node);
        depth += 1;
    }
    Ok(false)
}
