// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/compaction.go.

use std::collections::HashSet;

use super::{
    AxisGeometry, GraphArena, GuardedOptimizerError, ViewId, candidates::CandidateMoves, guard,
    source_mul_add,
};
use crate::{
    Error, Point,
    layout_graph::source_views::{SourceEdgeAbduction, SourcePositionSnapshot},
    limits::Cancellation,
};

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum CompactionCost {
    /// Ordered NodesEdgeLength with minimum gap disabled and direction enabled.
    EdgeLength {
        include_sizes: bool,
    },
    Symmetry,
    /// Single-node length with minimum gap disabled and direction enabled.
    NodeEdgeLength {
        include_sizes: bool,
    },
    ColumnCrossing,
    NodeSymmetry,
}

#[derive(Clone, Copy)]
pub(crate) struct CompactionScoreRequest<'a> {
    pub(crate) view: ViewId,
    pub(crate) nodes: &'a [usize],
    /// None preserves Go nil, distinct from an explicit empty slice.
    pub(crate) edge_abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(crate) cost: CompactionCost,
}

pub(crate) trait ScoreCompaction {
    fn score(
        &mut self,
        arena: &mut GraphArena,
        request: CompactionScoreRequest<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, GuardedOptimizerError>;
}

impl<F> ScoreCompaction for F
where
    F: FnMut(
        &mut GraphArena,
        CompactionScoreRequest<'_>,
        Cancellation<'_>,
    ) -> Result<f64, GuardedOptimizerError>,
{
    fn score(
        &mut self,
        arena: &mut GraphArena,
        request: CompactionScoreRequest<'_>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, GuardedOptimizerError> {
        self(arena, request, cancellation)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ShiftOptions<'a, 'c> {
    pub(super) geometry: AxisGeometry,
    pub(super) factor: f64,
    pub(super) behind: &'a [Vec<usize>],
    pub(super) edge_abductions: Option<&'a [SourceEdgeAbduction]>,
    pub(super) cancellation: Cancellation<'c>,
}

struct ShiftGroup<'a> {
    root: usize,
    members: &'a [usize],
    obstacles: &'a [usize],
}

impl GraphArena {
    /// Attempts the source visibility groups in coordinate and entity order.
    /// Each root's group includes its immediate visibility children.
    pub(super) fn shift_compaction_subgraphs(
        &mut self,
        view: ViewId,
        options: ShiftOptions<'_, '_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<bool, Error> {
        let geometry = options.geometry;
        let order = self.ordered_compaction_nodes(view, geometry)?;
        let fixed: Vec<_> = self
            .view(view)
            .nodes
            .iter()
            .copied()
            .filter(|&node| self.ordered_graph.nodes[node].fixed_top_left.is_some())
            .collect();

        let mut roots = Vec::new();
        let mut groups = vec![Vec::new(); self.node_state.len()];
        for node in order {
            if let Some(anchor) =
                self.nearest_compaction_predecessor(geometry, &options.behind[node])?
            {
                groups[anchor].push(node);
            } else {
                roots.push(node);
                groups[node] = vec![node];
            }
        }
        let furthest = self.furthest_behind_compaction(view, geometry)?;
        let mut changed = false;
        let mut obstacles = Vec::new();
        for root in roots {
            let members = &groups[root];
            if members.iter().any(|node| fixed.contains(node)) {
                continue;
            }
            let member_slots: HashSet<_> = members.iter().copied().collect();
            obstacles.clear();
            obstacles.extend_from_slice(&fixed);
            obstacles.extend(
                self.view(view)
                    .nodes
                    .iter()
                    .filter(|node| !member_slots.contains(node))
                    .copied(),
            );
            let group = ShiftGroup {
                root,
                members,
                obstacles: &obstacles,
            };
            changed |= self.shift_compaction_group(view, &group, furthest, options, score)?;
        }
        Ok(changed)
    }

    fn shift_compaction_group(
        &mut self,
        view: ViewId,
        group: &ShiftGroup<'_>,
        furthest: usize,
        options: ShiftOptions<'_, '_>,
        score: &mut dyn ScoreCompaction,
    ) -> Result<bool, Error> {
        let geom = options.geometry;
        let original = self.node_state[group.root]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let trailing = self.node_state[furthest]
            .top_left
            .ok_or(Error::InvalidGraph)?;
        let floor_decrease = if geom.axis.coordinate(original) == geom.axis.coordinate(trailing) {
            2
        } else {
            0
        };
        let mut targets = self.compaction_candidates(
            view,
            group.root,
            floor_decrease,
            CandidateMoves {
                geometry: geom,
                factor: options.factor,
                incoming: &options.behind[group.root],
                cancellation: options.cancellation,
            },
        )?;
        targets.push(original);
        let adjacency: usize = group
            .members
            .iter()
            .map(|&node| self.ordered_graph.nodes[node].incident_edges.len())
            .sum();
        let symmetry_cost = (if geom.include_sizes {
            self.view(view).cell_size
        } else {
            1.0
        }) * adjacency as f64;
        let mut request = CompactionScoreRequest {
            view,
            nodes: group.members,
            edge_abductions: options.edge_abductions,
            cost: CompactionCost::EdgeLength {
                include_sizes: geom.include_sizes,
            },
        };
        let base_edge_distance = score
            .score(self, request, options.cancellation)
            .map_err(GuardedOptimizerError::into_layout_error)?;

        let mut work = guard(options.cancellation, "Compaction")?;
        let snapshot = self.snapshot_source_positions(group.members, &mut work)?;
        let zero_is_base = self.snapshot_covers_moves(group.members, &snapshot);
        let has_fixed = self.compaction_has_fixed(view);

        // After the last target that moves the group, a zero shift can only confirm itself.
        let moving = if self.compaction_scores_are_pure(view, options.cancellation) {
            targets
                .iter()
                .rposition(|&target| geom.axis.coordinate(target) != geom.axis.coordinate(original))
                .map_or(0, |index| index + 1)
        } else {
            targets.len()
        };
        let mut best = (0.0, base_edge_distance);
        let mut last_zero = None;
        for (index, target) in targets.into_iter().enumerate() {
            if index >= moving && best.0 == 0.0 {
                break;
            }
            let delta = geom.axis.coordinate(original) - geom.axis.coordinate(target);
            if delta == 0.0
                && let Some(distance) = last_zero
            {
                if distance < best.1 {
                    best = (delta, distance);
                }
                continue;
            }
            last_zero = None;
            if self.shift_compaction_overlaps(group, delta, geom, has_fixed)? {
                continue;
            }
            let candidate = (|| {
                self.shift_compaction_members(group.members, geom, delta)?;
                let mut distance = base_edge_distance;
                if delta != 0.0 || !zero_is_base {
                    request.cost = CompactionCost::EdgeLength {
                        include_sizes: geom.include_sizes,
                    };
                    distance = score
                        .score(self, request, options.cancellation)
                        .map_err(GuardedOptimizerError::into_layout_error)?;
                }
                if geom.include_sizes {
                    request.cost = CompactionCost::Symmetry;
                    let symmetry = score
                        .score(self, request, options.cancellation)
                        .map_err(GuardedOptimizerError::into_layout_error)?;
                    distance = source_mul_add(-symmetry, symmetry_cost, distance);
                }
                Ok(distance)
            })();
            self.restore_compaction_positions(&snapshot);
            let distance = candidate?;
            if delta == 0.0 {
                last_zero = Some(distance);
            }
            if distance < best.1 {
                best = (delta, distance);
            }
        }
        if best.0 == 0.0 {
            return Ok(false);
        }
        self.shift_compaction_members(group.members, geom, best.0)?;
        Ok(true)
    }

    fn shift_compaction_overlaps(
        &self,
        group: &ShiftGroup<'_>,
        delta: f64,
        geom: AxisGeometry,
        has_fixed: bool,
    ) -> Result<bool, Error> {
        for &member in group.members {
            let origin = self.node_state[member]
                .top_left
                .ok_or(Error::InvalidGraph)?;
            let proposed = geom
                .axis
                .with_coordinate(origin, geom.axis.coordinate(origin) - delta);
            if has_fixed
                && self.compaction_past_fixed_origin(member, proposed, geom.include_sizes)?
            {
                return Ok(true);
            }
            for &obstacle in group.obstacles {
                let collides = if geom.include_sizes {
                    self.node_overlaps_at(member, obstacle, proposed)?
                } else {
                    self.node_state[obstacle]
                        .top_left
                        .ok_or(Error::InvalidGraph)?
                        == proposed
                };
                if collides {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn compaction_past_fixed_origin(
        &self,
        node: usize,
        proposed: Point,
        include_sizes: bool,
    ) -> Result<bool, Error> {
        let view = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let container = self.owning_container(node);
        for &fixed in &self.view(view).nodes {
            if self.owning_container(fixed) != container {
                continue;
            }
            let body = &self.ordered_graph.nodes[fixed];
            if let Some(position) = self.node_state[fixed]
                .top_left
                .and_then(|point| body.fixed_origin(point))
            {
                let cell = self.view(view).cell_size;
                let fixed_origin = if include_sizes {
                    position
                } else {
                    Point {
                        x: (position.x / cell).round(),
                        y: (position.y / cell).round(),
                    }
                };
                return Ok(proposed.x < fixed_origin.x || proposed.y < fixed_origin.y);
            }
        }
        Ok(false)
    }

    fn shift_compaction_members(
        &mut self,
        members: &[usize],
        geom: AxisGeometry,
        delta: f64,
    ) -> Result<(), Error> {
        let shift = geom.axis.with_coordinate(Point { x: 0.0, y: 0.0 }, -delta);
        for &member in members {
            self.move_node_with_children(member, shift)?;
        }
        Ok(())
    }

    fn snapshot_covers_moves(
        &self,
        members: &[usize],
        snapshot: &[SourcePositionSnapshot],
    ) -> bool {
        let holds = SourcePositionSnapshot::holds(snapshot);
        members.iter().all(|&member| {
            holds(member)
                && self.node_state[member].graph.is_some_and(|view| {
                    self.all_descendants(view, Some(member), true)
                        .iter()
                        .all(|&descendant| holds(descendant))
                })
        })
    }
}
