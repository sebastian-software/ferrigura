// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/compound.go.

use super::{
    Discovery, GraphArena, PlacementOptions, ViewId, candidates, discovery,
    place_nodes_in_hierarchy, stage,
};
use crate::fast_hash::{FastBuildHasher, FastHashMap};
use crate::go_rand::GoRand;
use crate::layout_graph::bounds::bounding_box_values;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::layout_graph::source_views::{HierarchyId, HierarchyView, SnapshotError};
use crate::layout_graph::{Direction, LayoutEdge, LayoutGraph, LayoutNode, Shape};
use crate::limits::{Cancellation, WorkError, WorkGuard};
use crate::node_shape::{D2ShapeKind, source_table_row_ports};
use crate::{Error, Point};

mod order;

#[cfg(test)]
mod tests;

pub(crate) const MAX_COMPOUND_BLOCKS: usize = 64;
pub(crate) const MAX_COMPOUND_INTERFACES: usize = 256;
const MAX_GRAPH_SIZE: f64 = 30_000.0;

struct Block {
    original: usize,
    members: Vec<usize>,
}

struct Interface {
    blocks: [usize; 2],
    offsets: [Point; 2],
}

struct Proxy {
    arena: GraphArena,
    blocks: Vec<Block>,
    interfaces: Vec<Interface>,
}

impl GraphArena {
    pub(crate) fn place_source_compound<'a>(
        &mut self,
        view: ViewId,
        random: &mut GoRand,
        cancellation: Cancellation<'a>,
        work: &mut WorkGuard<'a>,
    ) -> Result<bool, Error> {
        self.validate_source_view(view, cancellation, "PlaceCompound")
            .map_err(|error| error.into_layout_error())?;
        let Some(roots) = self
            .containers(view)
            .get(&None)
            .filter(|roots| (3..=MAX_COMPOUND_BLOCKS).contains(&roots.len()))
        else {
            return Ok(false);
        };
        let Some(mut plan) = Proxy::build(self, view, roots, work)? else {
            return Ok(false);
        };

        let proxy = &mut plan.arena;
        let proxy_view = proxy.root();
        let mut discovery = Discovery::default();
        let Some(hierarchy) = discovery.build(
            proxy,
            proxy_view,
            true,
            &candidates(proxy, proxy_view),
            &[],
            cancellation,
        )?
        else {
            return Ok(false);
        };
        let (forward, other) = discovery::edge_directions(proxy, proxy_view, &hierarchy);
        if hierarchy.level_count < 2 || forward == 0 || 2 * forward < 3 * other {
            return Ok(false);
        }
        let levels = (0..plan.blocks.len())
            .map(|slot| hierarchy.levels.get(&slot).copied().unwrap_or_default())
            .collect::<Vec<_>>();
        let count = hierarchy.level_count;
        let hierarchy_id = HierarchyId(proxy.hierarchy_records.len());
        proxy.hierarchy_records.push(hierarchy);
        for index in 0..proxy.view(proxy_view).nodes.len() {
            tick(work)?;
            let slot = proxy.view(proxy_view).nodes[index];
            proxy.node_state[slot].hierarchy = Some(hierarchy_id);
        }
        stage::place(
            proxy,
            proxy_view,
            random,
            cancellation,
            Some(work),
            |arena, view, rng, cancellation, work| {
                place_nodes_in_hierarchy(
                    arena,
                    view,
                    rng,
                    cancellation,
                    work,
                    PlacementOptions::default(),
                )
            },
        )?;
        let horizontal = horizontal(proxy, proxy_view);
        order::order_interfaces(proxy, &levels, count, &plan.interfaces, horizontal, work)?;

        let [proxy_min, proxy_max] = node_bounds(proxy, &proxy.view(proxy_view).nodes)?;
        if proxy_max.x - proxy_min.x > MAX_GRAPH_SIZE || proxy_max.y - proxy_min.y > MAX_GRAPH_SIZE
        {
            return Ok(false);
        }
        self.topology_transaction(view, work, |arena, work| {
            let roots = arena
                .containers(view)
                .get(&None)
                .ok_or(CompoundMutation(Error::InvalidGraph))?;
            let [original_min, _] = node_bounds(arena, roots).map_err(CompoundMutation)?;
            let id = HierarchyId(arena.hierarchy_records.len());
            arena.hierarchy_records.push(HierarchyView {
                levels: FastHashMap::default(),
                level_count: count,
            });
            for (slot, block) in plan.blocks.iter().enumerate() {
                tick(work).map_err(CompoundMutation)?;
                let before = position(arena, block.original).map_err(CompoundMutation)?;
                let after = position(proxy, slot).map_err(CompoundMutation)?;
                let dx = after.x - proxy_min.x + original_min.x - before.x;
                let dy = after.y - proxy_min.y + original_min.y - before.y;
                for &member in &block.members {
                    tick(work).map_err(CompoundMutation)?;
                    let point = arena.node_state[member]
                        .top_left
                        .as_mut()
                        .ok_or(CompoundMutation(Error::InvalidGraph))?;
                    point.x += dx;
                    point.y += dy;
                }
                if let Some(previous) = arena.node_state[block.original].hierarchy.replace(id) {
                    arena.hierarchy_records[previous.0]
                        .levels
                        .remove(&block.original);
                }
                arena.hierarchy_records[id.0]
                    .levels
                    .insert(block.original, levels[slot]);
            }
            work.finish()
                .map_err(|error| CompoundMutation(error.into_layout_error()))?;
            Ok(true)
        })
        .map_err(|error: CompoundMutation| error.0)
    }
}

struct CompoundMutation(Error);

impl From<SnapshotError> for CompoundMutation {
    fn from(error: SnapshotError) -> Self {
        Self(error.into_layout_error())
    }
}

impl Proxy {
    fn build(
        arena: &GraphArena,
        view: ViewId,
        roots: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<Self>, Error> {
        let source = arena.view(view);
        let mut raw = LayoutGraph {
            direction: arena.directions(view).get(&None).copied(),
            roots: (0..roots.len()).collect(),
            nodes: Vec::with_capacity(roots.len()),
            edges: Vec::new(),
        };
        let mut blocks = Vec::with_capacity(roots.len());
        let mut by_root = FastHashMap::with_capacity_and_hasher(roots.len(), FastBuildHasher);
        for (slot, &root) in roots.iter().enumerate() {
            tick(work)?;
            let body = &arena.ordered_graph.nodes[root];
            raw.nodes.push(LayoutNode {
                id: body.id,
                width: body.width,
                height: body.height,
                shape: Shape::Square,
                input_index: slot,
                absolute_id: String::new(),
                parent: None,
                children: Vec::new(),
                incident_edges: Vec::new(),
                direction: None,
                label: None,
                desired_width: None,
                desired_height: None,
                fixed_top_left: None,
                packing_decoration: Default::default(),
            });
            blocks.push(Block {
                original: root,
                members: Vec::new(),
            });
            by_root.insert(root, slot);
        }
        let mut owner = FastHashMap::with_capacity_and_hasher(source.nodes.len(), FastBuildHasher);
        for &slot in &source.nodes {
            tick(work)?;
            let body = &arena.ordered_graph.nodes[slot];
            if body.fixed_top_left.is_some()
                || arena.sequences(view).contains_key(&slot)
                || arena.node_state[slot].is_cluster_vessel
            {
                return Ok(None);
            }
            let mut root = slot;
            while let Some(parent) = arena.ordered_graph.nodes[root].parent {
                tick(work)?;
                root = parent;
            }
            let Some(&block) = by_root.get(&root) else {
                return Ok(None);
            };
            blocks[block].members.push(slot);
            owner.insert(slot, block);
        }
        if let Some(nodes) = arena.node_to_tree(view) {
            for node in nodes.keys() {
                tick(work)?;
                if !owner.contains_key(node) {
                    return Ok(None);
                }
            }
        }
        let mut detailed = false;
        let mut interfaces = Vec::new();
        let mut heads = Vec::new();
        for &slot in &source.edges {
            tick(work)?;
            let edge = &arena.ordered_graph.edges[slot];
            let (Some(&from), Some(&to)) = (owner.get(&edge.from), owner.get(&edge.to)) else {
                return Ok(None);
            };
            if from == to {
                detailed |=
                    arena.node_state[blocks[from].original].is_container && edge.from != edge.to;
                continue;
            }
            if interfaces.len() == MAX_COMPOUND_INTERFACES {
                return Ok(None);
            }
            let columns = arena.edge_columns.get(&slot).copied().unwrap_or_default();
            interfaces.push(Interface {
                blocks: [from, to],
                offsets: [
                    endpoint_offset(arena, edge.from, blocks[from].original, columns[0])?,
                    endpoint_offset(arena, edge.to, blocks[to].original, columns[1])?,
                ],
            });
            let index = raw.edges.len();
            raw.nodes[from].incident_edges.push(index);
            raw.nodes[to].incident_edges.push(index);
            raw.edges.push(LayoutEdge {
                id: edge.id,
                from,
                to,
                source_arrow: edge.source_arrow,
                target_arrow: edge.target_arrow,
                label: edge.label.clone(),
                absolute_id: String::new(),
                reversed_for_layout: false,
                min_width: 0.0,
                min_height: 0.0,
                is_curve: false,
                border_radius: None,
            });
            if let Some(raw) = arena.edge_arrowheads.get(&slot) {
                heads.push((index, raw.clone()));
            }
        }
        if !detailed || !connected(blocks.len(), &interfaces) {
            return Ok(None);
        }
        let mut proxy = GraphArena::from_layout_graph(raw);
        for (node, block) in proxy.node_state.iter_mut().zip(&blocks) {
            node.top_left = arena.node_state[block.original].top_left;
            node.source_shape_is_unset = true;
        }
        proxy.edge_arrowheads.extend(heads);
        Ok(Some(Self {
            arena: proxy,
            blocks,
            interfaces,
        }))
    }
}

fn endpoint_offset(
    arena: &GraphArena,
    endpoint: usize,
    block: usize,
    column: Option<usize>,
) -> Result<Point, Error> {
    let body = &arena.ordered_graph.nodes[endpoint];
    let origin = position(arena, endpoint)?;
    let center = if let Some(column) =
        column.filter(|_| arena.source_shape_kind(endpoint) == D2ShapeKind::Table)
    {
        let columns = arena.node_state[endpoint].table_columns;
        let y = if columns == 0 && column == 0 {
            0.5
        } else {
            source_table_row_ports(1.0, columns)
                .nth(column)
                .ok_or(Error::InvalidGraph)?[1]
        };
        Point {
            x: origin.x + body.width.round(),
            y: origin.y + (body.height * y).round(),
        }
    } else {
        Point {
            x: origin.x + body.width / 2.0,
            y: origin.y + body.height / 2.0,
        }
    };
    let host = &arena.ordered_graph.nodes[block];
    let origin = position(arena, block)?;
    Ok(Point {
        x: go_max(0.0, go_min(host.width, center.x - origin.x)),
        y: go_max(0.0, go_min(host.height, center.y - origin.y)),
    })
}

fn connected(nodes: usize, interfaces: &[Interface]) -> bool {
    let mut adjacent = vec![Vec::new(); nodes];
    for Interface { blocks: [a, b], .. } in interfaces {
        adjacent[*a].push(*b);
        adjacent[*b].push(*a);
    }
    let mut seen = vec![false; nodes];
    seen[0] = true;
    let mut queue = vec![0];
    let mut index = 0;
    while let Some(&slot) = queue.get(index) {
        index += 1;
        for &next in &adjacent[slot] {
            if !seen[next] {
                seen[next] = true;
                queue.push(next);
            }
        }
    }
    queue.len() == nodes
}

pub(crate) fn compound_cross_axis_detours(
    arena: &GraphArena,
    view: ViewId,
) -> Result<usize, Error> {
    let graph = arena.view(view);
    let mut roots = FastHashMap::with_capacity_and_hasher(graph.nodes.len(), FastBuildHasher);
    for &slot in &graph.nodes {
        let mut root = slot;
        while let Some(container) = arena.ordered_graph.nodes[root].parent {
            root = container;
        }
        roots.insert(slot, root);
    }
    let horizontal = horizontal(arena, view);
    let span = |slot| {
        let origin = position(arena, slot)?;
        let body = &arena.ordered_graph.nodes[slot];
        Ok(if horizontal {
            [origin.y, origin.y + body.height]
        } else {
            [origin.x, origin.x + body.width]
        })
    };
    let mut detours = 0;
    for &slot in &graph.edges {
        let edge = &arena.ordered_graph.edges[slot];
        let from = roots[&edge.from];
        let to = roots[&edge.to];
        if from != to {
            let [lo, hi] = span(from)?;
            let [other_lo, other_hi] = span(to)?;
            detours += usize::from(hi < other_lo || other_hi < lo);
        }
    }
    Ok(detours)
}

fn horizontal(arena: &GraphArena, view: ViewId) -> bool {
    matches!(
        arena.directions(view).get(&None),
        Some(Direction::Left | Direction::Right)
    )
}

fn node_bounds(arena: &GraphArena, nodes: &[usize]) -> Result<[Point; 2], Error> {
    let (min, max) = bounding_box_values(nodes, |slot| arena.bounds_node(slot))
        .map_err(|error| error.into_layout_error())?;
    Ok([min, max])
}

fn position(arena: &GraphArena, slot: usize) -> Result<Point, Error> {
    arena.node_state[slot].top_left.ok_or(Error::InvalidGraph)
}

fn tick(work: &mut WorkGuard<'_>) -> Result<(), Error> {
    work.step().map_err(WorkError::into_layout_error)
}
