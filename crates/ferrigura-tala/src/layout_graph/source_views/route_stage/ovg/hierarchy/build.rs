// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{ovg_hierarchy,ovg_resource}.go.

use super::{RoutingHierarchy, SourceOvg, SourceOvgBuild, SourceRouteGuard};
use crate::Error;
use crate::layout_graph::Direction;
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::node_shape::D2ShapeKind;

impl GraphArena {
    pub(crate) fn build_source_hierarchy_ovg(
        &mut self,
        view: ViewId,
        hierarchy: RoutingHierarchy,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<SourceOvg, Error> {
        work.check()?;
        let levels = hierarchy.levels(self, view);
        let mut nodes = Vec::with_capacity(levels.len());
        for &node in levels.keys() {
            work.step(stage)?;
            nodes.push(node);
        }
        work.reserve_sort(stage, nodes.len())?;
        nodes.sort_by_key(|&node| self.ordered_graph.nodes[node].id);
        work.check()?;

        let mut ovg = SourceOvg::new(nodes);
        // SQL row ports use the untransposed table measurements.
        ovg.add_ports(self, view, work, stage)?;

        let mut roots = Vec::new();
        for &node in &ovg.inside {
            work.step(stage)?;
            if !self.ordered_graph.nodes[node]
                .parent
                .is_some_and(|parent| levels.contains_key(&parent))
            {
                roots.push(node);
            }
        }
        let first = *roots.first().ok_or(Error::InvalidGraph)?;
        if ovg
            .inside
            .iter()
            .any(|&node| self.node_state[node].top_left.is_none())
        {
            return Err(Error::InvalidGraph);
        }
        let direction = hierarchy_direction(self, first);
        let mut transform = HierarchyTransform {
            arena: self,
            ovg: &mut ovg,
            applied: [None; 2],
        };
        let mirror = match direction {
            Some(Direction::Left) => Some(Axes::MirrorX),
            Some(Direction::Top) => Some(Axes::MirrorY),
            _ => None,
        };
        if let Some(mirror) = mirror {
            transform.apply(mirror, 0, work, stage)?;
        }

        work.reserve_work(stage, transform.ovg.inside.len() as u64)?;
        let horizontal = matches!(direction, Some(Direction::Left | Direction::Right))
            || roots
                .iter()
                .any(|&node| transform.arena.source_shape_kind(node) == D2ShapeKind::Table);
        if horizontal {
            transform.apply(Axes::Transpose, 1, work, stage)?;
        }

        let HierarchyTransform {
            arena, ovg: ranked, ..
        } = &mut transform;
        ranked.add_intersections(arena, view, work, stage)?;
        let axes = ranked.add_source_hierarchy_ranks(arena, &levels, work, stage)?;
        ranked.add_rank_intersections(arena, view, axes.xs, axes.ys, work, stage)?;
        let bounds = ranked.source_hierarchy_bounds(work, stage)?;
        ranked.add_boundary_layers(arena, view, bounds, work, stage)?;
        ranked.add_corners(arena, view, bounds, work, stage)?;
        work.check()?;
        drop(transform);
        Ok(ovg)
    }
}

fn hierarchy_direction(arena: &GraphArena, node: usize) -> Option<Direction> {
    let owner = arena.node_state[node].graph?;
    arena
        .directions(owner)
        .get(&arena.owning_container(node))
        .copied()
}

#[derive(Clone, Copy)]
enum Axes {
    MirrorX,
    MirrorY,
    Transpose,
}

struct HierarchyTransform<'a> {
    arena: &'a mut GraphArena,
    ovg: &'a mut SourceOvg,
    applied: [Option<Axes>; 2],
}

impl HierarchyTransform<'_> {
    fn apply(
        &mut self,
        axes: Axes,
        index: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<(), Error> {
        work.reserve_work(stage, self.ovg.inside.len() as u64)?;
        for &slot in &self.ovg.active {
            let vertex = &self.ovg.vertices[slot];
            work.step(stage)?;
            work.reserve_work(stage, 2)?;
            for _ in &vertex.owners {
                work.step(stage)?;
                work.reserve_work(stage, 1)?;
            }
        }
        work.check()?;
        self.transform(axes);
        self.applied[index] = Some(axes);
        work.check()
    }

    fn transform(&mut self, axes: Axes) {
        // The transposition in OVG.transpose changes vertices before bodies.
        if matches!(axes, Axes::Transpose) {
            self.transform_vertices(axes);
        }
        for &node in &self.ovg.inside {
            let state = &mut self.arena.node_state[node];
            let body = &mut self.arena.ordered_graph.nodes[node];
            let point = state.top_left.as_mut().expect("checked hierarchy position");
            let [left, top, right, bottom] = state.loop_offsets.unwrap_or_default();
            match axes {
                Axes::MirrorX => point.x = -point.x - body.width + left - right,
                Axes::MirrorY => point.y = -point.y - body.height + top - bottom,
                Axes::Transpose => {
                    std::mem::swap(&mut point.x, &mut point.y);
                    std::mem::swap(&mut body.width, &mut body.height);
                    state.padding.swap(0, 1);
                    state.padding.swap(2, 3);
                    state.margin.swap(0, 1);
                    state.margin.swap(2, 3);
                }
            }
        }
        if !matches!(axes, Axes::Transpose) {
            self.transform_vertices(axes);
        }
    }

    fn transform_vertices(&mut self, axes: Axes) {
        for &slot in &self.ovg.active {
            let vertex = &mut self.ovg.vertices[slot];
            let point = &mut vertex.point;
            match axes {
                Axes::MirrorX => point.x = -point.x,
                Axes::MirrorY => point.y = -point.y,
                Axes::Transpose => std::mem::swap(&mut point.x, &mut point.y),
            }
            for owner in &mut vertex.owners {
                let sides = owner.sides;
                owner.sides = match axes {
                    Axes::MirrorX => (sides & 0b0101) | (sides & 2) << 2 | (sides & 8) >> 2,
                    Axes::MirrorY => (sides & 0b1010) | (sides & 1) << 2 | (sides & 4) >> 2,
                    Axes::Transpose => (sides & 0b0101) << 1 | (sides & 0b1010) >> 1,
                };
            }
        }
        self.ovg.reindex_occupied();
    }
}

impl Drop for HierarchyTransform<'_> {
    fn drop(&mut self) {
        for axes in self.applied.into_iter().rev().flatten() {
            self.transform(axes);
        }
    }
}
