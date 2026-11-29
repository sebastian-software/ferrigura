// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/{nudge_channels,balance_route_guard,port_interior_balance}.go.

use std::collections::{BTreeMap, HashMap};

use crate::limits::{Cancellation, WorkError, WorkGuard, sort_checked};
use crate::quality::EVALUATION_LIMIT;
use crate::{Error, NodeGeometry, Point};

use super::work::{GuardedScan, RouteInventory, RouteScan, RouteStageFailure, optional_stage};
use super::{OrdinaryEdge, PortShape, Rectangle, shape_for};

mod constraints;
pub(crate) mod source;
use constraints::{Arc, Bounds, Limits, find_limits, spacing};
use safety::RouteObstacles;
pub(super) mod safety;
pub use safety::{PositionedText, TextOwner, count_text_occlusions};

const ADMISSION_LIMIT: usize = 256;
const EPSILON: f64 = 1e-6;
const SPACING: f64 = 40.0;
const INSPECTION_LIMIT: i64 = EVALUATION_LIMIT as i64;

#[derive(Clone, Copy)]
enum MoveAxis {
    X,
    Y,
}

impl MoveAxis {
    fn coordinate(self, point: Point) -> f64 {
        match self {
            Self::X => point.x,
            Self::Y => point.y,
        }
    }

    fn projection(self, point: Point) -> f64 {
        match self {
            Self::X => point.y,
            Self::Y => point.x,
        }
    }

    fn replace(self, mut point: Point, value: f64) -> Point {
        match self {
            Self::X => point.x = value,
            Self::Y => point.y = value,
        }
        point
    }

    fn walls(self, node: &NodeGeometry) -> [Wall; 2] {
        let rectangle = Rectangle::from(node);
        let [x, y] = rectangle.limits();
        let (positions, run) = match self {
            Self::X => (x, y),
            Self::Y => (y, x),
        };
        positions.map(|position| Wall { position, run })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RoutePoint {
    route: usize,
    point: usize,
}

struct Segment {
    ends: [RoutePoint; 2],
    wall: Wall,
    locked: bool,
}

#[derive(Clone, Copy)]
struct Wall {
    position: f64,
    run: [f64; 2],
}

impl Wall {
    fn overlaps(self, other: Self, buffer: f64) -> bool {
        self.run[0] - other.run[1] < buffer && other.run[0] - self.run[1] < buffer
    }

    fn bounds(self, walls: &[Self], work: &mut impl RouteScan) -> Result<Bounds, Error> {
        let mut result = Bounds::UNBOUNDED;
        if self.run[0] == self.run[1] {
            work.step()?;
            return Ok(result);
        }
        for wall in walls {
            work.step()?;
            if wall.run[1] < self.run[0] - SPACING || wall.run[0] > self.run[1] + SPACING {
                continue;
            }
            if wall.position <= self.position {
                result.lower = result.lower.max(wall.position);
            } else {
                result.upper = result.upper.min(wall.position);
            }
        }
        Ok(result)
    }
}

struct Group {
    position: f64,
    segments: Vec<Segment>,
    limits: Limits,
    fixed: bool,
}

#[derive(Default)]
struct Problem {
    groups: Vec<Group>,
    arcs: Vec<Arc>,
}

struct UnionFind {
    parents: Vec<usize>,
}

impl UnionFind {
    fn new(size: usize) -> Self {
        Self {
            parents: (0..size).collect(),
        }
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.parents[index] != index {
            self.parents[index] = self.parents[self.parents[index]];
            index = self.parents[index];
        }
        index
    }

    fn connect(&mut self, index: usize, parent: usize) {
        let index = self.root(index);
        self.parents[index] = self.root(parent);
    }
}

/// Nudges the interior channels of a positioned ordinary rectangular drawing.
/// The callback inspects authored captions at their retained positions.
/// Route-stage exhaustion leaves paths unchanged.
///
/// # Errors
/// Returns invalid graph for mismatched input and propagates inspection
/// errors. Route mutations publish atomically.
pub fn nudge_edge_channels(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    remaining: &mut usize,
    text_occlusions: impl Fn(&[Vec<Point>], &mut usize) -> Result<usize, Error>,
) -> Result<(), Error> {
    nudge_edge_channels_with_obstacles(
        RouteObstacles::flat(nodes, edges),
        paths,
        RouteInventory::default(),
        remaining,
        |paths, work| {
            let available = INSPECTION_LIMIT - work.used();
            let mut remaining = usize::try_from(available).map_err(|_| Error::WorkLimit)?;
            let result = text_occlusions(paths, &mut remaining)?;
            let used = available - i64::try_from(remaining).map_err(|_| Error::InvalidGraph)?;
            work.add(used).map_err(WorkError::into_layout_error)?;
            Ok(result)
        },
    )
}

/// Metadata and fixed caption geometry for a positioned nudge pass.
pub struct NudgeRoutes<'a> {
    pub nodes: &'a [NodeGeometry],
    pub edges: &'a [OrdinaryEdge],
    pub texts: &'a [PositionedText],
    pub inventory: RouteInventory<'a>,
}

/// Runs the bounded nudge pass with cooperative cancellation.
///
/// # Errors
/// Rejects malformed inventory, cancellation, and failed quality inspection
/// before publishing any routes.
pub fn nudge_edge_channels_with_cancellation(
    inputs: NudgeRoutes<'_>,
    paths: &mut [Vec<Point>],
    remaining: &mut usize,
    cancellation: Cancellation<'_>,
) -> Result<(), Error> {
    let obstacles = RouteObstacles::flat(inputs.nodes, inputs.edges);
    let mut work = GuardedScan::new(remaining, cancellation);
    optional_stage(nudge_stage(
        obstacles,
        paths,
        inputs.inventory,
        &mut work,
        INSPECTION_LIMIT,
        |paths, work| obstacles.count_text_occlusions(paths, inputs.texts, work),
    ))
}

pub(crate) fn nudge_edge_channels_with_obstacles(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    inventory: RouteInventory<'_>,
    remaining: &mut usize,
    text_occlusions: impl Fn(&[Vec<Point>], &mut WorkGuard<'_>) -> Result<usize, Error>,
) -> Result<(), Error> {
    let mut work = GuardedScan::new(remaining, Cancellation::None);
    optional_stage(nudge_stage(
        obstacles,
        paths,
        inventory,
        &mut work,
        INSPECTION_LIMIT,
        text_occlusions,
    ))
}

fn channel_input_is_too_large(nodes: usize, edges: usize, paths: &[Vec<Point>]) -> bool {
    if nodes > ADMISSION_LIMIT || edges > ADMISSION_LIMIT || paths.len() > ADMISSION_LIMIT {
        return true;
    }
    let mut remaining = ADMISSION_LIMIT;
    for path in paths {
        if path.len() > remaining {
            return true;
        }
        remaining -= path.len();
    }
    false
}

fn nudge_stage(
    obstacles: RouteObstacles<'_>,
    paths: &mut [Vec<Point>],
    inventory: RouteInventory<'_>,
    work: &mut GuardedScan<'_, '_>,
    inspection_limit: i64,
    text_occlusions: impl Fn(&[Vec<Point>], &mut WorkGuard<'_>) -> Result<usize, Error>,
) -> Result<(), RouteStageFailure> {
    work.check()?;
    let RouteObstacles { nodes, edges, .. } = obstacles;
    if channel_input_is_too_large(nodes.len(), edges.len(), paths) {
        work.check()?;
        return Ok(());
    }
    if edges.len() != paths.len()
        || !obstacles.has_valid_inventory()
        || !inventory.matches(nodes.len(), edges.len())
        || edges
            .iter()
            .flat_map(|edge| edge.owners)
            .any(|index| index >= nodes.len())
        || nodes.iter().any(|node| {
            ![
                node.x,
                node.y,
                node.width,
                node.height,
                node.x + node.width,
                node.y + node.height,
            ]
            .into_iter()
            .all(f64::is_finite)
        })
        || paths.iter().any(|path| path.len() == 1)
        || paths
            .iter()
            .flatten()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Err(Error::InvalidGraph.into());
    }
    let inspect = |paths: &[Vec<Point>], cancellation| {
        let mut inspection = WorkGuard::new(cancellation, "Inspect", inspection_limit)
            .map_err(WorkError::into_layout_error)?;
        let metrics = obstacles.inspect(paths, &mut inspection)?;
        let occlusions = text_occlusions(paths, &mut inspection)?;
        inspection.finish().map_err(WorkError::into_layout_error)?;
        Ok((metrics, occlusions))
    };
    let mut staged = paths.to_vec();
    for axis in [MoveAxis::X, MoveAxis::Y] {
        let problem = build_problem(obstacles, &staged, inventory, axis, work)?;
        if problem.groups.is_empty() {
            continue;
        }
        if !inventory.is_closed(edges.len(), work)? {
            break;
        }
        let baseline = staged.clone();
        let (before, before_occlusions) =
            inspect(&staged, work.cancellation()).map_err(RouteStageFailure::Inspection)?;
        if !apply_problem(
            &mut staged,
            &problem,
            axis,
            work,
            &safety::Policy::Pilot(obstacles),
        )? {
            continue;
        }
        let (after, after_occlusions) =
            inspect(&staged, work.cancellation()).map_err(RouteStageFailure::Inspection)?;
        if after.obstructions > before.obstructions
            || after.crossings > before.crossings
            || after.length > before.length + EPSILON
            || after_occlusions > before_occlusions
        {
            staged = baseline;
            continue;
        }
        for (path, original) in staged.iter_mut().zip(&baseline) {
            if path != original {
                work.add(path.len().saturating_sub(1))?;
                path.dedup();
                if let [only] = path.as_slice() {
                    path.push(Point {
                        x: only.x + 1.0,
                        y: only.y,
                    });
                }
            }
        }
    }
    work.check()?;
    paths.clone_from_slice(&staged);
    Ok(())
}

fn build_problem(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    inventory: RouteInventory<'_>,
    axis: MoveAxis,
    work: &mut impl RouteScan,
) -> Result<Problem, Error> {
    let segments = route_segments(obstacles, paths, inventory, axis, work)?;
    build_channel_groups(obstacles.nodes, segments, axis, work)
}

fn build_channel_groups(
    nodes: &[NodeGeometry],
    segments: Vec<Segment>,
    axis: MoveAxis,
    work: &mut impl RouteScan,
) -> Result<Problem, Error> {
    let groups = group_segments(
        nodes,
        segments,
        axis,
        work,
        |_, _| Ok(()),
        |order, groups, work| {
            sort_checked(
                order,
                |a, b| groups[a].position < groups[b].position,
                || work.step(),
            )
        },
    )?;
    let arcs = channel_arcs(&groups, work)?;
    Ok(Problem { groups, arcs })
}

fn group_segments<W: RouteScan>(
    nodes: &[NodeGeometry],
    segments: Vec<Segment>,
    axis: MoveAxis,
    work: &mut W,
    adjust: impl Fn(&mut Segment, &mut W) -> Result<(), Error>,
    sort: impl Fn(&mut Vec<usize>, &[Group], &mut W) -> Result<(), Error>,
) -> Result<Vec<Group>, Error> {
    let mut parents = UnionFind::new(segments.len());
    for (i, segment) in segments.iter().enumerate() {
        for (j, other) in segments[..i].iter().enumerate() {
            work.step()?;
            if segment.wall.position == other.wall.position
                && segment.wall.overlaps(other.wall, SPACING)
            {
                parents.connect(i, j);
            }
        }
    }
    let mut root_indices = HashMap::new();
    let mut groups = Vec::new();
    for (index, mut segment) in segments.into_iter().enumerate() {
        work.step()?;
        let root = parents.root(index);
        let slot = *root_indices.entry(root).or_insert_with(|| {
            let slot = groups.len();
            groups.push(Group {
                position: segment.wall.position,
                segments: Vec::new(),
                limits: Limits {
                    corridor: Bounds::UNBOUNDED,
                    clearance: Bounds::UNBOUNDED,
                },
                fixed: false,
            });
            slot
        });
        adjust(&mut segment, work)?;
        groups[slot].fixed |= segment.locked;
        groups[slot].segments.push(segment);
    }
    let mut walls = Vec::with_capacity(nodes.len() * 2);
    for node in nodes {
        work.step()?;
        walls.extend(axis.walls(node));
    }
    apply_clearance(&mut groups, &walls, work)?;
    for group in &groups {
        if group.fixed {
            walls.extend(group.segments.iter().map(|segment| segment.wall));
        }
    }
    mark_unbounded(&mut groups, &mut walls, work)?;
    groups.retain(|group| !group.fixed);
    if groups.len() < 2 {
        work.step()?;
    } else {
        let mut order: Vec<_> = (0..groups.len()).collect();
        sort(&mut order, &groups, work)?;
        let mut by_slot: Vec<_> = groups.into_iter().map(Some).collect();
        groups = order
            .into_iter()
            .map(|slot| by_slot[slot].take().unwrap())
            .collect();
    }
    Ok(groups)
}

fn route_segments(
    obstacles: RouteObstacles<'_>,
    paths: &[Vec<Point>],
    inventory: RouteInventory<'_>,
    axis: MoveAxis,
    work: &mut impl RouteScan,
) -> Result<Vec<Segment>, Error> {
    let RouteObstacles {
        nodes,
        edges,
        shapes,
        ..
    } = obstacles;
    let mut segments = Vec::new();
    for (route, (edge, path)) in edges.iter().zip(paths).enumerate() {
        work.step()?;
        if path.len() < 2 {
            continue;
        }
        let [start, end] = [path[0], *path.last().unwrap()];
        let has_fixed_port = edge
            .owners
            .iter()
            .any(|&node| shape_for(shapes, node) == PortShape::Diamond);
        let locked_edge = inventory.curved(route)
            || inventory.touches_tree(edge.owners)
            || edge.owners[0] == edge.owners[1]
            || (!has_fixed_port
                && ((start.x - end.x).abs() == 1.0 || (start.y - end.y).abs() == 1.0))
            || path
                .windows(2)
                .any(|pair| pair[0] == pair[1] || pair[0].x != pair[1].x && pair[0].y != pair[1].y);
        for (first, pair) in path.windows(2).enumerate() {
            work.step()?;
            if axis.coordinate(pair[0]) != axis.coordinate(pair[1]) {
                continue;
            }
            let second = first + 1;
            let run = [axis.projection(pair[0]), axis.projection(pair[1])];
            let (ordered, run) = if run[0] < run[1] {
                ([first, second], run)
            } else {
                ([second, first], [run[1], run[0]])
            };
            let mut locked = locked_edge || first == 0 || second + 1 == path.len();
            for obstacle in nodes {
                work.step()?;
                if obstacle.width == 1.0
                    && obstacle.height == 1.0
                    && pair.iter().any(|point| {
                        (point.x == obstacle.x || point.x == obstacle.x + 1.0)
                            && (point.y == obstacle.y || point.y == obstacle.y + 1.0)
                    })
                {
                    locked = true;
                }
            }
            segments.push(Segment {
                ends: ordered.map(|point| RoutePoint { route, point }),
                wall: Wall {
                    position: axis.coordinate(pair[0]),
                    run,
                },
                locked,
            });
        }
    }
    Ok(segments)
}

fn apply_clearance(
    groups: &mut [Group],
    walls: &[Wall],
    work: &mut impl RouteScan,
) -> Result<(), Error> {
    for group in groups {
        if group.fixed {
            continue;
        }
        for segment in &group.segments {
            let bounds = segment.wall.bounds(walls, work)?;
            let lower = bounds.lower + (group.position - bounds.lower).min(SPACING);
            let upper = bounds.upper - (bounds.upper - group.position).min(SPACING);
            group.limits.clearance.intersect(Bounds { lower, upper });
        }
    }
    Ok(())
}

fn mark_unbounded(
    groups: &mut [Group],
    walls: &mut Vec<Wall>,
    work: &mut impl RouteScan,
) -> Result<(), Error> {
    for _ in 0..2 {
        for group in groups.iter_mut() {
            if group.fixed {
                continue;
            }
            group.limits.corridor = Bounds::UNBOUNDED;
            for segment in &group.segments {
                group
                    .limits
                    .corridor
                    .intersect(segment.wall.bounds(walls, work)?);
            }
            let Bounds { lower, upper } = group.limits.corridor;
            if !lower.is_finite()
                || !upper.is_finite()
                || lower > group.position
                || upper < group.position
                || lower >= upper
            {
                group.fixed = true;
                walls.extend(group.segments.iter().map(|segment| segment.wall));
            }
        }
    }
    Ok(())
}

fn channel_arcs(groups: &[Group], work: &mut impl RouteScan) -> Result<Vec<Arc>, Error> {
    let mut arcs = Vec::new();
    for (from, first) in groups.iter().enumerate() {
        for (to, second) in groups.iter().enumerate().skip(from + 1) {
            let owner = first.segments[0].ends[0].route;
            let same_owner = first
                .segments
                .iter()
                .chain(&second.segments)
                .all(|segment| segment.ends[0].route == owner);
            let buffer = if same_owner { 0.0 } else { SPACING };
            let mut linked = false;
            for first in &first.segments {
                for second in &second.segments {
                    work.step()?;
                    linked |= first.wall.overlaps(second.wall, buffer);
                }
            }
            if linked {
                arcs.push(Arc {
                    from,
                    to,
                    separate: !same_owner,
                });
            }
        }
    }
    Ok(arcs)
}

fn components(problem: &Problem) -> Vec<Vec<usize>> {
    let mut parents = UnionFind::new(problem.groups.len());
    for arc in &problem.arcs {
        parents.connect(arc.to, arc.from);
    }
    let mut slots = HashMap::new();
    let mut groups = Vec::new();
    for index in 0..problem.groups.len() {
        let root = parents.root(index);
        let slot = *slots.entry(root).or_insert_with(|| {
            let slot = groups.len();
            groups.push(Vec::new());
            slot
        });
        groups[slot].push(index);
    }
    groups
}

type Proposal = BTreeMap<RoutePoint, Point>;

fn apply_problem<W: RouteScan>(
    paths: &mut [Vec<Point>],
    problem: &Problem,
    axis: MoveAxis,
    work: &mut W,
    policy: &safety::Policy<'_, W>,
) -> Result<bool, Error> {
    let mut changed = false;
    for component in components(problem) {
        let indices: HashMap<_, _> = component
            .iter()
            .enumerate()
            .map(|(new, &old)| (old, new))
            .collect();
        let groups: Vec<_> = component
            .iter()
            .map(|&index| &problem.groups[index])
            .collect();
        let arcs = problem
            .arcs
            .iter()
            .filter_map(|arc| {
                indices.get(&arc.from).map(|&from| Arc {
                    from,
                    to: indices[&arc.to],
                    separate: arc.separate,
                })
            })
            .collect::<Vec<_>>();
        if let Some(proposal) = best_proposal(paths, &groups, &arcs, axis, work, policy)? {
            for (position, point) in proposal {
                work.step()?;
                paths[position.route][position.point] = point;
            }
            changed = true;
        }
    }
    Ok(changed)
}

fn best_proposal<W: RouteScan>(
    paths: &[Vec<Point>],
    groups: &[&Group],
    arcs: &[Arc],
    axis: MoveAxis,
    work: &mut W,
    policy: &safety::Policy<'_, W>,
) -> Result<Option<Proposal>, Error> {
    let limits: Vec<_> = groups.iter().map(|group| group.limits).collect();
    let positions: Vec<_> = groups.iter().map(|group| group.position).collect();
    let old_gap = spacing(&limits, arcs, &positions).max(0.0);
    let mut left = old_gap;
    let mut right = limits
        .iter()
        .map(|limit| (limit.corridor.upper - limit.corridor.lower) / 2.0)
        .fold(f64::INFINITY, f64::min);
    for _ in 0..32 {
        if right - left <= EPSILON {
            break;
        }
        let mid = (left + right) / 2.0;
        if find_limits(&limits, arcs, mid, work)?.is_some() {
            left = mid;
        } else {
            right = mid;
        }
    }

    let mut best = None;
    let mut best_length = wire_length(paths, &Proposal::new(), policy.distance(), work)?;
    let mut best_gap = old_gap;
    for gap in [old_gap, left] {
        let Some(ranges) = find_limits(&limits, arcs, gap, work)? else {
            continue;
        };
        for fraction in [0.0, 1.0, 0.5] {
            let candidate: Vec<_> = ranges
                .iter()
                .map(|range| policy.interpolate(*range, fraction))
                .collect();
            let Some(proposal) = propose_points(paths, groups, &candidate, axis, work)? else {
                continue;
            };
            let length = wire_length(paths, &proposal, policy.distance(), work)?;
            let gap = spacing(&limits, arcs, &candidate);
            if length > best_length + EPSILON
                || (length - best_length).abs() <= EPSILON && gap < best_gap + 1.0
            {
                continue;
            }
            if policy.proposal_safe(paths, &proposal, work)? {
                best = Some(proposal);
                best_length = length;
                best_gap = gap;
            }
        }
    }
    Ok(best)
}

fn propose_points(
    paths: &[Vec<Point>],
    groups: &[&Group],
    positions: &[f64],
    axis: MoveAxis,
    work: &mut impl RouteScan,
) -> Result<Option<Proposal>, Error> {
    let mut proposal = Proposal::new();
    for (group, &position) in groups.iter().zip(positions) {
        for segment in &group.segments {
            for end in segment.ends {
                work.step()?;
                let old = paths[end.route][end.point];
                let next = axis.replace(old, position);
                if proposal
                    .insert(end, next)
                    .is_some_and(|known| known != next)
                {
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(proposal))
}

fn wire_length(
    paths: &[Vec<Point>],
    proposal: &Proposal,
    distance: fn(Point, Point) -> f64,
    work: &mut impl RouteScan,
) -> Result<f64, Error> {
    let mut length = 0.0;
    for (route, path) in paths.iter().enumerate() {
        for (point, pair) in path.windows(2).enumerate() {
            work.step()?;
            let a = *proposal
                .get(&RoutePoint { route, point })
                .unwrap_or(&pair[0]);
            let b = *proposal
                .get(&RoutePoint {
                    route,
                    point: point + 1,
                })
                .unwrap_or(&pair[1]);
            length += distance(a, b);
        }
    }
    Ok(length)
}

#[cfg(test)]
mod tests;
