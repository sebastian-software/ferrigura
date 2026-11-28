// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/trees/{layout,geometry,traversal}.go.

use std::collections::HashMap;

use super::cluster_workspace::ClusterWorkspace;
use super::leaf_clusters::Endpoint;
use super::tree_preprocess::{EdgeDirection, TreePreprocess, edge_direction};
use super::{Direction, LayoutGraph, Shape};
use crate::limits::{Cancellation, MAX_PLACE_TREES_WORK_UNITS, WorkError, WorkGuard};
use crate::quality::{Box, labels::overlaps};
use crate::route_output::Anchor;
use crate::{Error, Point};

pub(super) mod proof;
#[cfg(test)]
mod tests;
mod tile;
use tile::{PARENT_SPACING, Tile, bottom_axes, horizontal, top_left};

const MAX_WORK: i64 = MAX_PLACE_TREES_WORK_UNITS;
const DIRECTIONS: [Direction; 4] = [
    Direction::Bottom,
    Direction::Top,
    Direction::Left,
    Direction::Right,
];
const NODE_GAP: f64 = 20.0;
const CONNECTED_NODE_GAP: f64 = 60.0;

pub(crate) struct TreePlacement {
    /// Append in this order when copying the placed subgraph to its owner.
    pub attachments: Vec<TreeAttachment>,
    pub trials: Vec<TreeTrial>,
}

#[derive(Clone, Copy)]
pub(crate) struct TreeAttachment {
    pub node: usize,
    pub edge: usize,
    pub orientation: Direction,
    pub hint: Option<Anchor>,
    pub percentage: f64,
}

impl TreeAttachment {
    pub(super) fn mirror(&mut self, axes: (bool, bool)) {
        match self.orientation {
            Direction::Left | Direction::Right if axes.0 => {
                self.orientation = opposite(self.orientation);
            }
            Direction::Top | Direction::Bottom if axes.1 => {
                self.orientation = opposite(self.orientation);
            }
            _ => {}
        }
    }
}

pub(crate) struct TreeTrial {
    pub sentinel: usize,
    pub orientation: Direction,
    pub distance: f64,
    pub ratio: f64,
    pub members: Vec<(usize, Point)>,
}

/// Places detached ordinary rectangular trees around the supplied component.
/// The component uses positioned bodies with centered captions. Local edges
/// reconnect in preorder. The returned journal preserves owning-graph order.
pub(crate) fn place_ordinary_trees(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    component: &mut ClusterWorkspace,
    container: Option<usize>,
    observe_trials: bool,
) -> Result<TreePlacement, Error> {
    place_ordinary_trees_with_work(
        graph,
        detached,
        component,
        container,
        observe_trials,
        &mut Work::new(Cancellation::None, MAX_WORK)?,
    )
}

fn place_ordinary_trees_with_work(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    component: &mut ClusterWorkspace,
    container: Option<usize>,
    observe_trials: bool,
    work: &mut Work<'_>,
) -> Result<TreePlacement, Error> {
    let mut tiles = make_tiles(graph, detached, component, work)?;
    tiles.sort_by_key(|tile| {
        (
            std::cmp::Reverse(tile.nodes.len()),
            graph.nodes[tile.nodes[1].node].id,
        )
    });
    let mut result = TreePlacement {
        attachments: Vec::new(),
        trials: Vec::new(),
    };
    if tiles.is_empty() {
        return Ok(result);
    }
    check_ordinary_component(graph, component, &tiles)?;
    let mut next = component.clone();
    let mut finished = HashMap::new();
    let mut used = HashMap::<usize, Vec<Direction>>::new();
    let direction = container.map_or(graph.direction, |index| graph.nodes[index].direction);
    for tile in &tiles {
        let sentinel = tile.nodes[0].node;
        let prior = used.entry(sentinel).or_default();
        let isolated = isolated_sentinel(detached, &next, sentinel);
        let mut placement = TrialPlacement {
            graph,
            component: &next,
            tile,
            authored: direction,
            used: prior,
            isolated,
            work,
        };
        let (orientation, bodies) = placement.choose(if observe_trials {
            Some(&mut result.trials)
        } else {
            None
        })?;
        prior.push(orientation);
        work.spend(tile.nodes.len())?;
        for (index, attachment) in caption_attachments(graph, tile, &bodies, orientation, isolated)?
        {
            restore_member(
                &mut next,
                attachment.node,
                attachment.edge,
                bodies[index],
                container,
            )?;
            finished.insert(attachment.node, attachment);
        }
    }
    for &endpoint in &component.nodes {
        let Endpoint::Node(sentinel) = endpoint else {
            continue;
        };
        for &root in &detached.tree_roots[sentinel] {
            let mut queue = vec![root];
            let mut index = 0;
            while index < queue.len() {
                work.spend(1)?;
                queue.extend(detached.members[queue[index]].children.iter().copied());
                index += 1;
            }
            for node in queue.into_iter().skip(1).chain(std::iter::once(root)) {
                result
                    .attachments
                    .push(finished.remove(&node).ok_or(Error::InvalidGraph)?);
            }
        }
    }
    if !finished.is_empty() {
        return Err(Error::InvalidGraph);
    }
    work.finish()?;
    *component = next;
    Ok(result)
}

fn check_ordinary_component(
    graph: &LayoutGraph,
    component: &ClusterWorkspace,
    tiles: &[Tile],
) -> Result<(), Error> {
    for &node in &component.nodes {
        let position = component.node(node).position.ok_or(Error::InvalidGraph)?;
        if !position.x.is_finite() || !position.y.is_finite() {
            return Err(Error::InvalidGraph);
        }
        if let Endpoint::Node(index) = node
            && !ordinary_box(graph, index)
        {
            return Err(Error::UnsupportedGraph);
        }
    }
    for child in tiles.iter().flat_map(|tile| tile.nodes.iter().skip(1)) {
        if !ordinary_box(graph, child.node) {
            return Err(Error::UnsupportedGraph);
        }
    }
    Ok(())
}

fn ordinary_box(graph: &LayoutGraph, index: usize) -> bool {
    graph.nodes[index].shape == Shape::Square && graph.nodes[index].children.is_empty()
}

fn make_tiles(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    component: &ClusterWorkspace,
    work: &mut Work<'_>,
) -> Result<Vec<Tile>, Error> {
    let mut result = Vec::new();
    for &endpoint in &component.nodes {
        work.spend(1)?;
        let Endpoint::Node(sentinel) = endpoint else {
            continue;
        };
        let roots = &detached.tree_roots[sentinel];
        if roots.is_empty() {
            continue;
        }
        if isolated_sentinel(detached, component, sentinel) {
            for roots in isolated_root_groups(graph, detached, sentinel, roots, work)? {
                result.push(Tile::new(sentinel, &roots, detached, work)?);
            }
        } else {
            for root in roots {
                result.push(Tile::new(
                    sentinel,
                    std::slice::from_ref(root),
                    detached,
                    work,
                )?);
            }
        }
    }
    Ok(result)
}

fn isolated_sentinel(
    detached: &TreePreprocess,
    component: &ClusterWorkspace,
    sentinel: usize,
) -> bool {
    component.authored[sentinel].incident.iter().all(|&edge| {
        detached.tree_roots[sentinel]
            .iter()
            .any(|&root| detached.members[root].sentinel_edge == Some(edge))
    })
}

fn isolated_root_groups(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    sentinel: usize,
    roots: &[usize],
    work: &mut Work<'_>,
) -> Result<Vec<Vec<usize>>, Error> {
    let mut by_direction = roots_by_tree_direction(graph, detached, roots, work)?;
    let mut groups = Vec::<(bool, Vec<usize>)>::new();
    for direction in PLACEMENT_DIRECTION_ORDER {
        let matching = &by_direction[direction as usize];
        let start = groups.len();
        for &root in matching {
            work.spend(1)?;
            let edge = &graph.edges[detached.members[root]
                .sentinel_edge
                .ok_or(Error::InvalidGraph)?];
            let arrow = if edge.from == sentinel {
                edge.source_arrow
            } else {
                edge.target_arrow
            };
            if let Some((_, group)) = groups[start..].iter_mut().find(|(key, _)| *key == arrow) {
                group.push(root);
            } else {
                groups.push((arrow, vec![root]));
            }
        }
    }
    let undirected = &mut by_direction[EdgeDirection::Undirected as usize];
    if !undirected.is_empty() {
        let mut longest = None;
        for (index, (arrow, roots)) in groups.iter().enumerate() {
            if !arrow && longest.is_none_or(|(_, count)| roots.len() > count) {
                longest = Some((index, roots.len()));
            }
        }
        let roots = std::mem::take(undirected);
        if let Some((index, _)) = longest {
            groups[index].1.extend(roots);
        } else {
            groups.push((false, roots));
        }
    }
    Ok(groups.into_iter().map(|(_, roots)| roots).collect())
}

const PLACEMENT_DIRECTION_ORDER: [EdgeDirection; 3] = [
    EdgeDirection::Outwards,
    EdgeDirection::Inwards,
    EdgeDirection::Bidirectional,
];

fn roots_by_tree_direction(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    roots: &[usize],
    work: &mut Work<'_>,
) -> Result<[Vec<usize>; 4], Error> {
    let mut groups: [Vec<usize>; 4] = std::array::from_fn(|_| Vec::new());
    for &root in roots {
        groups[dominant_direction(graph, detached, root, work)? as usize].push(root);
    }
    Ok(groups)
}

fn dominant_direction(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    root: usize,
    work: &mut Work<'_>,
) -> Result<EdgeDirection, Error> {
    let direction = |node: usize| {
        let edge = &graph.edges[detached.members[node]
            .sentinel_edge
            .ok_or(Error::InvalidGraph)?];
        Ok::<_, Error>(edge_direction(node, edge))
    };
    let mut pending: Vec<_> = detached.members[root]
        .children
        .iter()
        .rev()
        .copied()
        .collect();
    while let Some(node) = pending.pop() {
        work.spend(1)?;
        let code = direction(node)?;
        if code != EdgeDirection::Undirected {
            return Ok(code);
        }
        pending.extend(detached.members[node].children.iter().rev().copied());
    }
    direction(root)
}

struct TrialPlacement<'a, 'cancel> {
    graph: &'a LayoutGraph,
    component: &'a ClusterWorkspace,
    tile: &'a Tile,
    authored: Option<Direction>,
    used: &'a [Direction],
    isolated: bool,
    work: &'a mut Work<'cancel>,
}

impl TrialPlacement<'_, '_> {
    fn choose(
        &mut self,
        mut observe: Option<&mut Vec<TreeTrial>>,
    ) -> Result<(Direction, Vec<Box>), Error> {
        let mut preferred = Vec::new();
        let forced = self.used.len() == 1;
        if let [one] = self.used {
            preferred.push(opposite(*one));
        } else {
            preferred.extend(
                DIRECTIONS
                    .into_iter()
                    .filter(|side| !self.isolated || !self.used.contains(side)),
            );
            if preferred.is_empty() {
                preferred.extend(DIRECTIONS);
            }
        }
        let mut best = None;
        for direction in preferred {
            let (bodies, distance, ratio) = self.trial(direction, !forced)?;
            if let Some(observe) = &mut observe {
                observe.push(TreeTrial {
                    sentinel: self.tile.nodes[0].node,
                    orientation: direction,
                    distance,
                    ratio,
                    members: self
                        .tile
                        .nodes
                        .iter()
                        .skip(1)
                        .zip(&bodies[1..])
                        .map(|(node, &body)| (node.node, top_left(body)))
                        .collect(),
                });
            }
            let adjusted = distance
                + if self.authored == Some(direction) {
                    0.0
                } else {
                    2.0 * PARENT_SPACING
                };
            if best
                .as_ref()
                .is_none_or(|(_, _, best_distance, best_ratio)| {
                    adjusted < *best_distance || (adjusted <= *best_distance && ratio < *best_ratio)
                })
            {
                best = Some((direction, bodies, adjusted, ratio));
            }
        }
        best.map(|(side, bodies, _, _)| (side, bodies))
            .ok_or(Error::InvalidGraph)
    }

    fn trial(
        &mut self,
        direction: Direction,
        compare_aspect: bool,
    ) -> Result<(Vec<Box>, f64, f64), Error> {
        self.work.finish()?;
        let body_of = |endpoint| {
            let node = self.component.node(endpoint);
            let position = node.position.unwrap_or(Point { x: 0.0, y: 0.0 });
            Box {
                x: position.x,
                y: position.y,
                width: node.width,
                height: node.height,
            }
        };
        let core = self.tile.nodes[0].node;
        let shapes: Vec<_> = self
            .tile
            .nodes
            .iter()
            .map(|node| body_of(Endpoint::Node(node.node)))
            .collect();
        let mut shapes = self
            .tile
            .construct(self.graph, shapes, direction, self.work)?;
        let obstacles: Vec<_> = self
            .component
            .nodes
            .iter()
            .copied()
            .filter(|&node| node != Endpoint::Node(core))
            .map(|node| (node, body_of(node)))
            .collect();
        let outward = |left: f64, right: f64| {
            if matches!(direction, Direction::Top | Direction::Left) {
                left < right
            } else {
                left > right
            }
        };
        let root_position = side(shapes[0], direction);
        let mut border = root_position;
        for &(_, obstacle) in &obstacles {
            let position = side(obstacle, direction);
            if outward(position, border) {
                border = position;
            }
        }
        translate(&mut shapes[1..], direction, border.round());
        let mut best_position = border;
        let mut best_distance = (border - root_position).abs();
        let positions = obstacles
            .iter()
            .map(|&(_, body)| side(body, direction))
            .filter(|&pos| outward(border, pos) && outward(pos, root_position))
            .chain(std::iter::once(root_position));
        for position in positions {
            self.work.spend(1)?;
            let distance = (position - root_position).abs();
            if distance >= best_distance {
                continue;
            }
            let mut candidate = shapes.clone();
            translate(
                &mut candidate[1..],
                direction,
                (position - best_position).round(),
            );
            if self.clear_move(&shapes, &candidate, &obstacles)? {
                shapes = candidate;
                best_distance = distance;
                best_position = position;
            }
        }
        if compare_aspect {
            let nodes = shapes.len() + obstacles.len();
            let edges = self.component.edges.len() + self.tile.nodes.len() - 1;
            charge_aspect_ratio(nodes, edges, self.work)?;
        }
        let ratio = aspect_ratio(
            shapes
                .iter()
                .copied()
                .chain(obstacles.iter().map(|(_, body)| *body)),
        );
        Ok((shapes, best_distance, ratio))
    }

    fn clear_move(
        &mut self,
        before: &[Box],
        after: &[Box],
        obstacles: &[(Endpoint, Box)],
    ) -> Result<bool, Error> {
        let sentinel = Endpoint::Node(self.tile.nodes[0].node);
        for member in 1..after.len() {
            let node = &self.tile.nodes[member];
            for (other, body) in
                std::iter::once((sentinel, before[0])).chain(obstacles.iter().copied())
            {
                self.work.spend(1)?;
                let edge = node.edge.map(|edge| &self.graph.edges[edge]);
                let connected = edge.filter(|edge| {
                    Endpoint::Node(edge.from) == other || Endpoint::Node(edge.to) == other
                });
                let h = connected.map_or(NODE_GAP, |edge| CONNECTED_NODE_GAP.max(edge.min_width));
                let v = connected.map_or(NODE_GAP, |edge| CONNECTED_NODE_GAP.max(edge.min_height));
                let before_near =
                    overlaps(before[member], body, pair_gap(before[member], body, h, v));
                let after_near = overlaps(after[member], body, pair_gap(after[member], body, h, v));
                if after_near && !before_near {
                    return Ok(false);
                }
                if before_near
                    && !overlaps(before[member], body, 0.0)
                    && overlaps(after[member], body, 0.0)
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn restore_member(
    component: &mut ClusterWorkspace,
    node: usize,
    edge: usize,
    body: Box,
    container: Option<usize>,
) -> Result<(), Error> {
    let member = Endpoint::Node(node);
    if component.nodes.contains(&member) || component.edges.contains(&edge) {
        return Err(Error::InvalidGraph);
    }
    component.nodes.push(member);
    component.containers[container.map_or(0, |index| index + 1)].push(member);
    let node = &mut component.authored[node];
    node.position = Some(top_left(body));
    node.parent = container;
    component.edges.push(edge);
    let (source, target) = component.endpoints[edge];
    component.node_mut(source).incident.push(edge);
    component.node_mut(target).incident.push(edge);
    Ok(())
}

fn caption_attachments(
    graph: &LayoutGraph,
    tile: &Tile,
    bodies: &[Box],
    orientation: Direction,
    isolated: bool,
) -> Result<Vec<(usize, TreeAttachment)>, Error> {
    let bottom: Vec<_> = bodies
        .iter()
        .map(|&body| bottom_axes(body, orientation))
        .collect();
    validate_bottom_orientation(tile, &bottom, isolated)?;
    tile.preorder()
        .into_iter()
        .map(|index| {
            let placed = &tile.nodes[index];
            let edge = placed.edge.ok_or(Error::InvalidGraph)?;
            let (hint, percentage) =
                caption_hint(graph, tile, index, &bottom, orientation, isolated)?;
            Ok((
                index,
                TreeAttachment {
                    node: placed.node,
                    edge,
                    orientation,
                    hint,
                    percentage,
                },
            ))
        })
        .collect()
}

fn validate_bottom_orientation(tile: &Tile, bodies: &[Box], isolated: bool) -> Result<(), Error> {
    if tile.nodes.len() != bodies.len() {
        return Err(Error::InvalidGraph);
    }
    for (node, body) in tile.nodes.iter().zip(bodies).skip(1) {
        let parent = node.parent.ok_or(Error::InvalidGraph)?;
        // A non-isolated root routes through the ordinary caption path.
        if (parent != 0 || isolated) && body.y < bodies[parent].bottom() {
            return Err(Error::InvalidGraph);
        }
    }
    Ok(())
}

fn caption_hint(
    graph: &LayoutGraph,
    tile: &Tile,
    index: usize,
    bodies: &[Box],
    orientation: Direction,
    isolated: bool,
) -> Result<(Option<Anchor>, f64), Error> {
    let node = &tile.nodes[index];
    let parent_index = node.parent.ok_or(Error::InvalidGraph)?;
    let edge = &graph.edges[node.edge.ok_or(Error::InvalidGraph)?];
    if edge.label.is_none() || (parent_index == 0 && !isolated) {
        return Ok((None, 0.0));
    }
    let size = if horizontal(orientation) {
        edge.min_width
    } else {
        edge.min_height
    };
    if size == 0.0 {
        return Ok((None, 0.0));
    }
    if tile.nodes[parent_index].children.len() == 1 {
        return Ok((Some(Anchor::UnlockedMiddle), 0.5));
    }
    let parent = bodies[parent_index];
    let child = bodies[index];
    let dx = (child.x + child.width / 2.0) - (parent.x + parent.width / 2.0);
    let dy = child.y - parent.bottom();
    let length = dx.abs() + dy;
    let child_distance = (dy - PARENT_SPACING / 2.0) / 2.0;
    let reverse = edge.from == node.node;
    let position = (if reverse {
        child_distance
    } else {
        length - child_distance
    }) / length;
    let mut hint = if dx < 0.0 {
        Anchor::UnlockedBottom
    } else {
        Anchor::UnlockedTop
    };
    if reverse {
        hint = hint.mirrored();
    }
    if horizontal(orientation) {
        hint = hint.mirrored();
    }
    Ok((Some(hint), position))
}

fn pair_gap(node: Box, other: Box, horizontal: f64, vertical: f64) -> f64 {
    let separate_x = node.right() < other.x || other.right() < node.x;
    let separate_y = node.bottom() < other.y || other.bottom() < node.y;
    match (separate_x, separate_y) {
        (true, false) => horizontal,
        (false, true) => vertical,
        _ => horizontal.min(vertical),
    }
}

fn side(body: Box, direction: Direction) -> f64 {
    match direction {
        Direction::Left => body.x,
        Direction::Right => body.right(),
        Direction::Top => body.y,
        Direction::Bottom => body.bottom(),
    }
}

fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Left => Direction::Right,
        Direction::Right => Direction::Left,
        Direction::Top => Direction::Bottom,
        Direction::Bottom => Direction::Top,
    }
}

fn translate(bodies: &mut [Box], direction: Direction, offset: f64) {
    if offset == 0.0 {
        return;
    }
    let (dx, dy) = if horizontal(direction) {
        (offset, 0.0)
    } else {
        (0.0, offset)
    };
    for body in bodies {
        body.x += dx;
        body.y += dy;
    }
}

// The source charges each active node, all its possible caption peers, and
// each active edge before comparing aspect ratios. No prior routes exist in
// this measured pre-routing workspace, so the route-point contribution is zero.
fn charge_aspect_ratio(nodes: usize, edges: usize, work: &mut Work<'_>) -> Result<(), Error> {
    work.spend(
        nodes
            .saturating_mul(nodes.saturating_add(1))
            .saturating_add(edges),
    )
}

fn aspect_ratio(bodies: impl Iterator<Item = Box>) -> f64 {
    let (left, top, right, bottom) = bodies.fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |(left, top, right, bottom), body| {
            (
                left.min(body.x),
                top.min(body.y),
                right.max(body.right()),
                bottom.max(body.bottom()),
            )
        },
    );
    // Graph.bounds pixel-aligns the measured outer coordinates before the
    // tree orientation tie-break compares their aspect ratio.
    let (width, height) = (right.round() - left.round(), bottom.round() - top.round());
    width.max(height) / width.min(height)
}

pub(super) struct Work<'a>(WorkGuard<'a>);

impl<'a> Work<'a> {
    fn new(cancellation: Cancellation<'a>, limit: i64) -> Result<Self, Error> {
        WorkGuard::acquire(Some(cancellation), "PlaceTrees", limit)
            .map(Self)
            .map_err(WorkError::into_layout_error)
    }

    fn spend(&mut self, count: usize) -> Result<(), Error> {
        if count == 1 {
            return self.0.step().map_err(WorkError::into_layout_error);
        }
        let count = i64::try_from(count).map_err(|_| Error::WorkLimit)?;
        self.0.add(count).map_err(WorkError::into_layout_error)
    }

    fn finish(&self) -> Result<(), Error> {
        self.0.finish().map_err(WorkError::into_layout_error)
    }
}
