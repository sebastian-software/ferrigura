// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/packing/{binpack,guard}.go.

use crate::flat::body_box;
use crate::geometry::Box;
use crate::layout_graph::{
    LayoutGraph, Shape, pilot::compound_frame_inside, pilot::wrap_compound_frame,
};
use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS, WorkError, WorkGuard};
use crate::placement::repack::{
    FrameScore, PackFrame, PackScope, PackedRoutes, repack_routed_scope,
};
use crate::placement::routed_inventory::spend;
use crate::{EdgeGeometry, Error, Layout, NodeGeometry, Point};

use super::{BoxDecision, Frame, Intersection, Route, choose_box, segment_interval};

#[cfg(test)]
mod tests;

pub(crate) fn pack_compounds(graph: &LayoutGraph, layout: &mut Layout) -> Result<(), Error> {
    let mut work = WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS)
        .map_err(WorkError::into_layout_error)?;
    pack_with_work(graph, layout, &mut work)
}

fn pack_with_work(
    graph: &LayoutGraph,
    layout: &mut Layout,
    work: &mut WorkGuard<'_>,
) -> Result<(), Error> {
    if graph.nodes.len() != layout.nodes.len() {
        return Err(Error::InvalidGraph);
    }
    spend(work, layout.nodes.len() + route_size(&layout.edges))?;
    work.step().map_err(WorkError::into_layout_error)?;
    if !crate::placement::routed_inventory::validate(graph, &layout.edges, work)? {
        return Ok(());
    }
    let pass = Pass::new(graph, work)?;
    // Commit the complete postorder traversal atomically if every scope ran.
    let mut draft = Layout {
        nodes: layout.nodes.clone(),
        edges: layout.edges.clone(),
    };
    for &root in &graph.roots {
        pass.pack_nested(root, &mut draft, work)?;
    }
    pass.pack_scope(None, &mut draft, work)?;
    work.finish().map_err(WorkError::into_layout_error)?;
    apply_packing(layout, &draft.nodes, &draft.edges);
    Ok(())
}

struct Groups {
    movable: Vec<Vec<usize>>,
    anchors: Vec<Vec<usize>>,
}

struct Pass<'a> {
    graph: &'a LayoutGraph,
    ancestors: Vec<Vec<usize>>,
    endpoints: Vec<[usize; 2]>,
}

impl<'a> Pass<'a> {
    fn new(graph: &'a LayoutGraph, work: &mut WorkGuard<'_>) -> Result<Self, Error> {
        let mut ancestors = Vec::with_capacity(graph.nodes.len());
        for node in &graph.nodes {
            let mut chain = Vec::new();
            let mut next = node.parent;
            while let Some(parent) = next {
                spend(work, 1)?;
                chain.push(parent);
                next = graph.nodes[parent].parent;
            }
            ancestors.push(chain);
        }
        Ok(Self {
            graph,
            ancestors,
            endpoints: graph
                .edges
                .iter()
                .map(|edge| [edge.from, edge.to])
                .collect(),
        })
    }

    fn pack_nested(
        &self,
        frame: usize,
        layout: &mut Layout,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let children = &self.graph.nodes[frame].children;
        spend(work, 1 + children.len())?;
        if children.is_empty() {
            return Ok(());
        }
        for &child in children {
            self.pack_nested(child, layout, work)?;
        }
        self.pack_scope(Some(frame), layout, work)
    }

    fn groups(
        &self,
        frame: Option<usize>,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Groups, Error> {
        let mut movable = Vec::new();
        let mut anchors = Vec::new();
        let mut fixed_group = Vec::new();
        let mut fixed = vec![false; self.graph.nodes.len()];
        for &start in children {
            if self.graph.nodes[start].fixed_top_left.is_none() {
                continue;
            }
            for node in self.reachable(start, frame, false, work)? {
                spend(work, 1)?;
                if !std::mem::replace(&mut fixed[node], true) {
                    fixed_group.push(node);
                }
            }
        }
        let mut contained = vec![false; self.graph.nodes.len()];
        for &start in children {
            if contained[start] || fixed[start] {
                continue;
            }
            let reached = self.reachable(start, frame, true, work)?;
            let mut attached = false;
            for &node in &reached {
                spend(work, self.graph.nodes[node].incident_edges.len())?;
                attached |= self.graph.nodes[node]
                    .incident_edges
                    .iter()
                    .any(|&edge| !self.inside(self.peer(node, edge), frame));
            }
            if !attached {
                for &node in &reached {
                    contained[node] = true;
                }
                movable.push(reached);
            }
        }
        let mut added: Vec<_> = contained
            .iter()
            .zip(&fixed)
            .map(|(a, b)| *a || *b)
            .collect();
        for &start in children {
            if added[start] {
                continue;
            }
            let mut reached = self.reachable(start, frame, false, work)?;
            reached.retain(|&node| !contained[node] && !fixed[node]);
            for &node in &reached {
                added[node] = true;
            }
            anchors.push(reached);
        }
        if !fixed_group.is_empty() {
            anchors.push(fixed_group);
        }
        Ok(Groups { movable, anchors })
    }

    fn reachable(
        &self,
        start: usize,
        frame: Option<usize>,
        contained: bool,
        work: &mut WorkGuard<'_>,
    ) -> Result<Vec<usize>, Error> {
        spend(work, self.graph.nodes.len())?;
        let mut reached = vec![start];
        let mut seen = vec![false; self.graph.nodes.len()];
        seen[start] = true;
        let mut next = 0;
        while let Some(&node) = reached.get(next) {
            next += 1;
            let entry = &self.graph.nodes[node];
            spend(
                work,
                1 + entry.incident_edges.len() + self.graph.nodes.len(),
            )?;
            let mut enqueue = |peer| {
                if Some(peer) != frame
                    && (!contained || self.inside(peer, frame))
                    && !std::mem::replace(&mut seen[peer], true)
                {
                    reached.push(peer);
                }
            };
            for &edge in &entry.incident_edges {
                enqueue(self.peer(node, edge));
            }
            for (peer, ancestors) in self.ancestors.iter().enumerate() {
                if ancestors.contains(&node) || self.ancestors[node].contains(&peer) {
                    enqueue(peer);
                }
            }
        }
        Ok(reached)
    }

    fn inside(&self, node: usize, frame: Option<usize>) -> bool {
        frame.is_none_or(|frame| self.ancestors[node].contains(&frame))
    }

    fn peer(&self, node: usize, edge: usize) -> usize {
        let [from, to] = self.endpoints[edge];
        if from == node { to } else { from }
    }

    fn pack_scope(
        &self,
        frame: Option<usize>,
        layout: &mut Layout,
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let children = frame.map_or(self.graph.roots.as_slice(), |frame| {
            &self.graph.nodes[frame].children
        });
        let Groups { movable, anchors } = self.groups(frame, children, work)?;
        if movable.is_empty() || (frame.is_none() && movable.len() == 1 && anchors.is_empty()) {
            return Ok(());
        }

        let surrounding = frame
            .map(|index| -> Result<_, Error> {
                let body = &layout.nodes[index];
                Ok(PackFrame {
                    index,
                    anchor: compound_frame_inside(self.graph, index, body),
                    size: Point {
                        x: body.width,
                        y: body.height,
                    },
                    score: FrameScore::for_container(self.graph, index, &layout.nodes, work)?,
                })
            })
            .transpose()?;
        let mut moved_by = vec![None; self.endpoints.len()];
        for &node in movable.iter().flatten() {
            for &edge in &self.graph.nodes[node].incident_edges {
                spend(work, 1)?;
                moved_by[edge].get_or_insert(node);
            }
        }
        let route_anchors: Vec<_> = moved_by
            .iter()
            .zip(&self.endpoints)
            .map(|(mover, endpoints)| mover.unwrap_or(endpoints[0]))
            .collect();
        let [allow_above, allow_left] = self.open_sides(frame, &layout.edges);
        let Some(mut nodes) = repack_routed_scope(
            &layout.nodes,
            PackScope {
                graph: self.graph,
                components: &movable,
                anchors: &anchors,
                children,
                ancestors: &self.ancestors,
                frame: surrounding,
            },
            PackedRoutes {
                endpoints: &self.endpoints,
                paths: &layout.edges,
                anchors: &route_anchors,
                allow_above,
                allow_left,
            },
            work,
        )?
        else {
            return Ok(());
        };
        if frame.is_some() && self.blocks_fixed_route(&nodes, layout, &movable, &moved_by, work)? {
            return Ok(());
        }

        spend(work, route_size(&layout.edges))?;
        let mut routes = layout.edges.clone();
        for (edge, mover) in routes.iter_mut().zip(moved_by) {
            let Some(node) = mover else { continue };
            let delta = displacement(&nodes[node], &layout.nodes[node]);
            spend(work, 1 + edge.points.len())?;
            for point in edge.points.iter_mut().chain(edge.label.iter_mut()) {
                point.x += delta.x;
                point.y += delta.y;
            }
        }
        if let Some(frame) = frame
            && !self.wrap(frame, &mut nodes, &layout.nodes[frame], &routes, work)?
        {
            return Ok(());
        }
        apply_packing(layout, &nodes, &routes);
        Ok(())
    }

    fn open_sides(&self, frame: Option<usize>, routes: &[EdgeGeometry]) -> [bool; 2] {
        let (mut above, mut left) = (true, true);
        if let Some(frame) = frame {
            for &edge in &self.graph.nodes[frame].incident_edges {
                let points = &routes[edge].points;
                let [a, b] = if self.endpoints[edge][0] == frame {
                    [points[0], points[1]]
                } else {
                    [points[points.len() - 1], points[points.len() - 2]]
                };
                if a.y == b.y {
                    left &= b.x >= a.x;
                } else if a.x == b.x {
                    above &= b.y >= a.y;
                } else {
                    return [false, false];
                }
            }
        }
        [above, left]
    }

    fn blocks_fixed_route(
        &self,
        proposed: &[NodeGeometry],
        original: &Layout,
        movable: &[Vec<usize>],
        moved_by: &[Option<usize>],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &index in movable.iter().flatten() {
            if !self.graph.nodes[index].children.is_empty()
                || displacement(&proposed[index], &original.nodes[index])
                    == (Point { x: 0.0, y: 0.0 })
            {
                continue;
            }
            let bounds = body_box(&proposed[index]);
            for (route, mover) in original.edges.iter().zip(moved_by) {
                spend(work, 1)?;
                if mover.is_some() {
                    continue;
                }
                for segment in route.points.windows(2) {
                    if matches!(
                        segment_interval(bounds, [segment[0], segment[1]], work)?,
                        Intersection::Interval { .. }
                    ) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn wrap(
        &self,
        index: usize,
        nodes: &mut [NodeGeometry],
        original: &NodeGeometry,
        geometry: &[EdgeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        wrap_compound_frame(self.graph, index, nodes);
        spend(work, nodes.len() + geometry.len())?;
        let descendants: Vec<_> = self
            .ancestors
            .iter()
            .map(|all| all.contains(&index))
            .collect();
        let routes: Vec<_> = self
            .graph
            .edges
            .iter()
            .zip(geometry)
            .map(|(edge, route)| Route {
                endpoints: [edge.from, edge.to],
                points: &route.points,
                curved: edge.is_curve,
                border_radius: edge.border_radius.as_deref(),
            })
            .collect();
        let root = &self.graph.nodes[index];
        let modifiers = root.packing_decoration;
        if choose_box(
            Frame {
                node: index,
                original: body_box(original),
                proposed: body_box(&nodes[index]),
                fixed_origin: root.fixed_top_left.is_some(),
                supports_rectangular_shrink: root.shape == Shape::Square
                    && !modifiers.is_3d
                    && !modifiers.is_multiple,
            },
            &descendants,
            &routes,
            work,
        )? == BoxDecision::KeepOriginal
        {
            nodes[index] = original.clone();
        }

        let outer = body_box(&nodes[index]);
        Ok(self.graph.nodes[index]
            .children
            .iter()
            .all(|&child| covers(outer, body_box(&nodes[child])))
            && self.graph.nodes[index]
                .parent
                .is_none_or(|parent| covers(body_box(&nodes[parent]), outer))
            && nodes.iter().enumerate().all(|(other, body)| {
                other == index
                    || descendants[other]
                    || self.ancestors[index].contains(&other)
                    || !overlaps(outer, body_box(body))
            }))
    }
}

fn displacement(proposed: &NodeGeometry, original: &NodeGeometry) -> Point {
    Point {
        x: proposed.x - original.x,
        y: proposed.y - original.y,
    }
}

fn covers(a: Box, b: Box) -> bool {
    a.x <= b.x && a.y <= b.y && a.right() >= b.right() && a.bottom() >= b.bottom()
}

fn overlaps(a: Box, b: Box) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn apply_packing(layout: &mut Layout, nodes: &[NodeGeometry], routes: &[EdgeGeometry]) {
    layout.nodes.clone_from_slice(nodes);
    for (target, source) in layout.edges.iter_mut().zip(routes) {
        target.points.copy_from_slice(&source.points);
        target.label = source.label;
    }
}

fn route_size(routes: &[EdgeGeometry]) -> usize {
    routes.iter().map(|route| 1 + route.points.len()).sum()
}
