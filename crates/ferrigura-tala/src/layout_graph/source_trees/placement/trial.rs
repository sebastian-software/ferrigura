// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/layout.go.

use std::collections::HashSet;

use super::{Direction, EdgeDirection, Error, PARENT_SPACING, Point, Preprocessing, TreeId};
use crate::layout_graph::source_views::{PlacementCandidate, PlacementTransactionOptions};
use crate::layout_graph::tree_preprocess::edge_direction;
use crate::limits::Cancellation;

const DIRECTION_ORDER: [Direction; 4] = [
    Direction::Bottom,
    Direction::Top,
    Direction::Left,
    Direction::Right,
];

pub(super) struct TrialPositions {
    pub root: f64,
    pub border: f64,
    pub distance: f64,
    pub obstacles: Vec<f64>,
}

impl Preprocessing<'_, '_, '_> {
    pub(super) fn place_at_orientation(
        &mut self,
        tree: TreeId,
        orientation: Direction,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Error> {
        let trial = self.prepare_trial_positions(tree, orientation)?;
        let mut best_position = trial.border;
        let mut best_distance = trial.distance;
        let view = self.view;
        let mut transaction = self.arena.begin_placement_transaction(
            view,
            PlacementTransactionOptions::default(),
            self.work,
        )?;
        for obstacle in trial.obstacles {
            self.step()?;
            let outcome =
                transaction.commit(self.arena, cancellation, self.work, |arena, work| {
                    Preprocessing { arena, view, work }.move_tree_to_side(
                        tree,
                        orientation,
                        best_position,
                        obstacle,
                    )?;
                    Ok(PlacementCandidate::Accepted)
                })?;
            if outcome == PlacementCandidate::Rejected {
                continue;
            }
            self.check()?;
            let distance = (obstacle - trial.root).abs();
            if distance < best_distance {
                best_position = obstacle;
                best_distance = distance;
                transaction.update_state(self.arena, self.work)?;
            } else {
                transaction.rollback(self.arena);
            }
        }
        self.check()?;
        Ok(best_distance)
    }

    pub(super) fn place_tree(
        &mut self,
        tree: TreeId,
        container: Option<usize>,
        existing: &[Direction],
        cancellation: Cancellation<'_>,
    ) -> Result<Direction, Error> {
        let sentinel = self.tree(tree).node;
        let isolated = self.is_isolated(sentinel)?;
        let best = if let [only] = existing {
            opposite(*only)
        } else {
            // With four occupied sides, the isolated search falls back to
            // the same candidate order as an attached branch.
            let order: Vec<_> = DIRECTION_ORDER
                .into_iter()
                .filter(|side| !isolated || !existing.contains(side))
                .collect();
            let order = if order.is_empty() {
                &DIRECTION_ORDER[..]
            } else {
                &order
            };
            let preferred = self.preferred_direction(tree, container, isolated)?;
            let mut winner = None;
            let mut best_distance = f64::INFINITY;
            let mut best_ratio = f64::INFINITY;
            for &orientation in order {
                self.step()?;
                self.construct_to_orientation(tree, orientation)?;
                let mut distance = self.place_at_orientation(tree, orientation, cancellation)?;
                let ratio = self.normalized_aspect_ratio()?;
                if Some(orientation) != preferred {
                    distance += 2.0 * PARENT_SPACING;
                }
                if distance < best_distance {
                    winner = Some(orientation);
                    best_distance = distance;
                    best_ratio = ratio;
                } else if distance == best_distance && ratio < best_ratio {
                    winner = Some(orientation);
                    best_ratio = ratio;
                }
            }
            winner.ok_or(Error::InvalidGraph)?
        };

        self.step()?;
        self.construct_to_orientation(tree, best)?;
        self.place_at_orientation(tree, best, cancellation)?;
        self.position_tree_edge_labels(tree, isolated)?;
        Ok(best)
    }

    fn preferred_direction(
        &mut self,
        tree: TreeId,
        container: Option<usize>,
        isolated: bool,
    ) -> Result<Option<Direction>, Error> {
        let direction = self.arena.direction(self.view, container);
        let sentinel = self.tree(tree).node;
        if direction.is_none()
            || !isolated
            || self.arena.ordered_graph.nodes[sentinel]
                .fixed_top_left
                .is_none()
        {
            return Ok(direction);
        }
        let count = self.tree(tree).children.len();
        for index in 0..count {
            self.step()?;
            let member = self.tree(tree).children[index];
            let edge = self.tree(member).sentinel_edge.ok_or(Error::InvalidGraph)?;
            if edge_direction(sentinel, &self.arena.ordered_graph.edges[edge])
                != EdgeDirection::Inwards
            {
                return Ok(direction);
            }
        }
        Ok(if count == 0 {
            direction
        } else {
            direction.map(opposite)
        })
    }

    pub(super) fn normalized_aspect_ratio(&mut self) -> Result<f64, Error> {
        let graph = self.arena.view(self.view);
        for &node in &graph.nodes {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            self.point(node)?;
            for _ in &graph.nodes {
                self.work
                    .step()
                    .map_err(super::WorkError::into_layout_error)?;
            }
        }
        for &edge in &graph.edges {
            self.work
                .step()
                .map_err(super::WorkError::into_layout_error)?;
            self.arena
                .ordered_graph
                .edges
                .get(edge)
                .ok_or(Error::InvalidGraph)?;
            if let Some(points) = self.arena.edge_routes.get(&edge) {
                for _ in points {
                    self.work
                        .step()
                        .map_err(super::WorkError::into_layout_error)?;
                }
            }
        }
        let [min, max] = self.arena.source_graph_bounds(self.view, true)?;
        self.check()?;
        let width = max.x - min.x;
        let height = max.y - min.y;
        Ok(if width >= height {
            width / height
        } else {
            height / width
        })
    }

    pub(super) fn prepare_trial_positions(
        &mut self,
        tree: TreeId,
        orientation: Direction,
    ) -> Result<TrialPositions, Error> {
        let sentinel = self.tree(tree).node;
        self.point(sentinel)?;
        self.check()?;
        let root = self.body_side(sentinel, orientation)?;
        let descendants = self.tree_descendants(tree)?;
        let mut members = HashSet::with_capacity(descendants.len() + 1);
        members.insert(sentinel);
        for &descendant in &descendants {
            self.step()?;
            members.insert(self.tree(descendant).node);
        }
        let mut border = root;
        for index in 0..self.arena.view(self.view).nodes.len() {
            self.step()?;
            let node = self.arena.view(self.view).nodes[index];
            self.point(node)?;
            if !members.contains(&node) {
                let position = self.body_side(node, orientation)?;
                if further_out(orientation, position, border) {
                    border = position;
                }
            }
        }

        let mut distance = (border - root).abs();
        self.move_tree_to_side(tree, orientation, 0.0, border)?;
        let container = self.arena.owning_container(sentinel);
        if let Some(fixed) = self.tree_placement_fixed_origin(container)? {
            for member in std::iter::once(tree).chain(descendants) {
                self.step()?;
                let point = self.point(self.tree(member).node)?;
                if point.x < fixed.x || point.y < fixed.y {
                    distance = f64::INFINITY;
                    break;
                }
            }
        }
        let mut obstacles = Vec::new();
        for index in 0..self.arena.view(self.view).nodes.len() {
            self.step()?;
            let node = self.arena.view(self.view).nodes[index];
            if !members.contains(&node) {
                let position = self.body_side(node, orientation)?;
                if further_out(orientation, border, position)
                    && further_out(orientation, position, root)
                {
                    obstacles.push(position);
                }
            }
        }
        obstacles.push(root);
        Ok(TrialPositions {
            root,
            border,
            distance,
            obstacles,
        })
    }

    fn tree_placement_fixed_origin(
        &mut self,
        container: Option<usize>,
    ) -> Result<Option<Point>, Error> {
        for index in 0..self.arena.view(self.view).nodes.len() {
            self.step()?;
            let node = self.arena.view(self.view).nodes[index];
            if self.arena.owning_container(node) == container
                && let Some(point) = self.arena.node_state[node].top_left
                && let Some(origin) = self.arena.ordered_graph.nodes[node].fixed_origin(point)
            {
                return Ok(Some(origin));
            }
        }
        Ok(None)
    }

    pub(super) fn move_tree_to_side(
        &mut self,
        tree: TreeId,
        orientation: Direction,
        from: f64,
        to: f64,
    ) -> Result<(), Error> {
        let shift = (to - from).round();
        let delta = match orientation {
            Direction::Left | Direction::Right => Point { x: shift, y: 0.0 },
            Direction::Top | Direction::Bottom => Point { x: 0.0, y: shift },
        };
        for index in 0..self.tree(tree).children.len() {
            self.step()?;
            self.offset_subtree(self.tree(tree).children[index], delta)?;
        }
        self.check()
    }

    fn body_side(&self, node: usize, orientation: Direction) -> Result<f64, Error> {
        let point = self.point(node)?;
        let body = &self.arena.ordered_graph.nodes[node];
        Ok(match orientation {
            Direction::Left => point.x,
            Direction::Right => point.x + body.width,
            Direction::Top => point.y,
            Direction::Bottom => point.y + body.height,
        })
    }
}

fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Top => Direction::Bottom,
        Direction::Right => Direction::Left,
        Direction::Bottom => Direction::Top,
        Direction::Left => Direction::Right,
    }
}

fn further_out(direction: Direction, first: f64, second: f64) -> bool {
    if matches!(direction, Direction::Top | Direction::Left) {
        first < second
    } else {
        first > second
    }
}
