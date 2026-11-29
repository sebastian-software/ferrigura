// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/hierarchy/compound.go and internal/engine/compound_candidate.go.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::layout_graph::{Direction, LayoutGraph, Shape, pilot::CompoundRoutingOrder};
use crate::{Error, Graph, Layout, NodeGeometry, Point};

pub(crate) mod dag;
mod placement;
pub(crate) mod rank;
use crate::layout_graph::source_hierarchy::WeightedEdge;

const MAX_BLOCKS: usize = 64;
const MAX_INTERFACES: usize = 256;
const MAX_EXTENT: f64 = 30_000.0;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Interface {
    owners: [usize; 2],
    offsets: [Point; 2],
    arrows: [bool; 2],
    #[serde(skip)]
    label: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct RigidRank {
    level: usize,
    origin: Point,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RigidCapture {
    roots: Vec<NodeGeometry>,
    ids: Vec<i64>,
    interfaces: Vec<Interface>,
    dag: Vec<WeightedEdge>,
    levels: Vec<usize>,
    rank_objective: i64,
    positioned_ranks: Vec<RigidRank>,
    placement: Option<RigidPlacement>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RigidPlacement {
    blocks: Vec<NodeGeometry>,
    nodes: Vec<NodeGeometry>,
    old_detours: usize,
    proposed_detours: usize,
    admitted: bool,
}

struct Workspace {
    ids: Vec<i64>,
    roots: Vec<NodeGeometry>,
    root_slots: Vec<usize>,
    nodes: Vec<NodeGeometry>,
    owners: Vec<usize>,
    interfaces: Vec<Interface>,
    direction: Option<Direction>,
}

impl Workspace {
    fn new(
        input: &Graph,
        graph: &LayoutGraph,
        placed: &Layout,
        routing_order: Option<&CompoundRoutingOrder>,
    ) -> Result<Option<Self>, Error> {
        if graph.nodes.iter().any(|node| node.fixed_top_left.is_some())
            || graph
                .roots
                .iter()
                .all(|&node| graph.nodes[node].children.is_empty())
        {
            return Ok(None);
        }
        if graph.nodes.iter().any(|node| node.shape != Shape::Square) {
            return Err(Error::UnsupportedGraph);
        }
        let order = match routing_order {
            Some(order) => order,
            None => &CompoundRoutingOrder::new(graph)?,
        };
        let roots = &order.children[0];
        if !(3..=MAX_BLOCKS).contains(&roots.len())
            || graph.nodes.len() > 128
            || graph.edges.len() > MAX_INTERFACES
        {
            return Ok(None);
        }
        let root_slots: HashMap<_, _> = roots.iter().copied().zip(0..).collect();
        if placed.nodes.len() != graph.nodes.len() {
            return Err(Error::InvalidGraph);
        }
        let completed: HashMap<_, _> = placed
            .nodes
            .iter()
            .map(|body| (body.id.as_str(), body))
            .collect();
        let nodes = graph
            .nodes
            .iter()
            .map(|node| {
                completed
                    .get(input.nodes[node.input_index].id.as_str())
                    .filter(|body| finite(body))
                    .map(|body| (*body).clone())
                    .ok_or(Error::InvalidGraph)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut owners = Vec::with_capacity(nodes.len());
        for node in 0..nodes.len() {
            let root = std::iter::successors(Some(node), |&current| graph.nodes[current].parent)
                .last()
                .ok_or(Error::InvalidGraph)?;
            owners.push(*root_slots.get(&root).ok_or(Error::InvalidGraph)?);
        }
        let mut detailed = false;
        let mut interfaces = Vec::new();
        for &slot in &order.edges {
            let edge = &graph.edges[slot];
            let [from, to] = [edge.from, edge.to].map(|node| owners[node]);
            if from == to {
                detailed |= !graph.nodes[roots[from]].children.is_empty() && edge.from != edge.to;
                continue;
            }
            interfaces.push(Interface {
                owners: [from, to],
                offsets: [
                    endpoint_offset(&nodes[edge.from], &nodes[roots[from]]),
                    endpoint_offset(&nodes[edge.to], &nodes[roots[to]]),
                ],
                arrows: [edge.source_arrow, edge.target_arrow],
                label: edge.label.as_ref().map(|label| [label.width, label.height]),
            });
        }
        if !detailed || !connected(roots.len(), &interfaces) {
            return Ok(None);
        }
        Ok(Some(Self {
            ids: roots.iter().map(|&slot| graph.nodes[slot].id).collect(),
            roots: roots.iter().map(|&slot| nodes[slot].clone()).collect(),
            root_slots: roots.clone(),
            nodes,
            owners,
            interfaces,
            direction: graph.direction,
        }))
    }

    fn admits_ranks(&self, levels: &[usize]) -> bool {
        let forward = self
            .interfaces
            .iter()
            .filter(|interface| {
                let [a, b] = interface.owners.map(|owner| levels[owner]);
                match interface.arrows {
                    [true, false] => a > b,
                    [false, true] => a < b,
                    _ => false,
                }
            })
            .count();
        forward != 0 && 2 * forward >= 3 * (self.interfaces.len() - forward)
    }

    fn place(&self, ranks: &[RigidRank]) -> Result<Option<RigidPlacement>, Error> {
        if ranks.len() != self.roots.len()
            || ranks.iter().any(|rank| {
                rank.level >= ranks.len()
                    || !rank.origin.x.is_finite()
                    || !rank.origin.y.is_finite()
            })
        {
            return Err(Error::InvalidGraph);
        }
        let mut blocks = self.roots.clone();
        for (block, rank) in blocks.iter_mut().zip(ranks) {
            block.x = rank.origin.x;
            block.y = rank.origin.y;
        }
        let levels: Vec<_> = ranks.iter().map(|rank| rank.level).collect();
        if !self.admits_ranks(&levels) {
            return Ok(None);
        }
        let horizontal = matches!(self.direction, Some(Direction::Left | Direction::Right));
        order_interfaces(&mut blocks, ranks, &self.interfaces, horizontal);
        let [prior, _] = extent(&self.roots);
        let [origin, bottom] = extent(&blocks);
        if bottom.x - origin.x > MAX_EXTENT || bottom.y - origin.y > MAX_EXTENT {
            return Ok(None);
        }
        let offsets: Vec<_> = blocks
            .iter()
            .zip(&self.roots)
            .map(|(block, previous)| Point {
                x: block.x - origin.x + prior.x - previous.x,
                y: block.y - origin.y + prior.y - previous.y,
            })
            .collect();
        for ((block, previous), delta) in blocks.iter_mut().zip(&self.roots).zip(&offsets) {
            block.x = previous.x + delta.x;
            block.y = previous.y + delta.y;
        }
        let mut nodes = self.nodes.clone();
        for (node, &block) in nodes.iter_mut().zip(&self.owners) {
            node.x += offsets[block].x;
            node.y += offsets[block].y;
        }
        let old_detours = cross_axis_detours(&self.roots, &self.interfaces, horizontal);
        let proposed_detours = cross_axis_detours(&blocks, &self.interfaces, horizontal);
        Ok(Some(RigidPlacement {
            blocks,
            nodes,
            old_detours,
            proposed_detours,
            admitted: proposed_detours <= old_detours,
        }))
    }
}

pub(super) struct RigidProposal {
    pub(super) nodes: Vec<NodeGeometry>,
    pub(super) levels: Vec<Option<usize>>,
}

pub(super) fn proposal(
    input: &Graph,
    graph: &LayoutGraph,
    placed: &Layout,
    order: &CompoundRoutingOrder,
) -> Result<Option<RigidProposal>, Error> {
    let Some(workspace) = Workspace::new(input, graph, placed, Some(order))? else {
        return Ok(None);
    };
    let dag = dag::prepare(&workspace.ids, &workspace.interfaces)?;
    let ranks = rank::rank(&workspace.ids, &dag)?;
    if !workspace.admits_ranks(&ranks.levels) {
        return Ok(None);
    }
    let positions = placement::position(
        &workspace.roots,
        &ranks.levels,
        &workspace.interfaces,
        workspace.direction,
    )?;
    let Some(placed) = workspace.place(&positions)?.filter(|plan| plan.admitted) else {
        return Ok(None);
    };
    let mut levels = vec![None; placed.nodes.len()];
    for (&node, level) in workspace.root_slots.iter().zip(ranks.levels) {
        levels[node] = Some(level);
    }
    Ok(Some(RigidProposal {
        nodes: placed.nodes,
        levels,
    }))
}

/// Captures the rigid outer graph, its directed ranking problem and the result
/// of applying independently supplied ranks to the existing interiors.
///
/// # Errors
/// Rejects invalid measured topology, inconsistent bodies or an invalid rank plan.
pub fn rigid_compound_checkpoint(
    input: &Graph,
    placed: &Layout,
    ranks: Option<&[RigidRank]>,
) -> Result<Option<RigidCapture>, Error> {
    let graph = LayoutGraph::translate(input)?;
    let Some(workspace) = Workspace::new(input, &graph, placed, None)? else {
        return Ok(None);
    };
    let dag = dag::prepare(&workspace.ids, &workspace.interfaces)?;
    let ranking = rank::rank(&workspace.ids, &dag)?;
    let positioned_ranks = placement::position(
        &workspace.roots,
        &ranking.levels,
        &workspace.interfaces,
        workspace.direction,
    )?;
    let placement = workspace.place(ranks.unwrap_or(&positioned_ranks))?;
    Ok(Some(RigidCapture {
        roots: workspace.roots,
        ids: workspace.ids,
        interfaces: workspace.interfaces,
        dag,
        levels: ranking.levels,
        rank_objective: ranking.objective,
        positioned_ranks,
        placement,
    }))
}

fn finite(body: &NodeGeometry) -> bool {
    [
        body.x,
        body.y,
        body.width,
        body.height,
        body.x + body.width,
        body.y + body.height,
    ]
    .into_iter()
    .all(f64::is_finite)
        && body.width >= 0.0
        && body.height >= 0.0
}

fn endpoint_offset(endpoint: &NodeGeometry, block: &NodeGeometry) -> Point {
    Point {
        x: (endpoint.x + endpoint.width / 2.0 - block.x).clamp(0.0, block.width),
        y: (endpoint.y + endpoint.height / 2.0 - block.y).clamp(0.0, block.height),
    }
}

fn connected(count: usize, edges: &[Interface]) -> bool {
    let mut edges_by_node = vec![Vec::new(); count];
    for &[from, to] in edges.iter().map(|edge| &edge.owners) {
        edges_by_node[from].push(to);
        edges_by_node[to].push(from);
    }
    let mut seen = vec![false; count];
    seen[0] = true;
    let mut stack = vec![0];
    while let Some(node) = stack.pop() {
        for &peer in &edges_by_node[node] {
            if !std::mem::replace(&mut seen[peer], true) {
                stack.push(peer);
            }
        }
    }
    seen.into_iter().all(|visited| visited)
}

fn extent(blocks: &[NodeGeometry]) -> [Point; 2] {
    let mut low = Point {
        x: f64::INFINITY,
        y: f64::INFINITY,
    };
    let mut high = Point {
        x: f64::NEG_INFINITY,
        y: f64::NEG_INFINITY,
    };
    for block in blocks {
        low.x = low.x.min(block.x);
        low.y = low.y.min(block.y);
        high.x = high.x.max(block.x + block.width);
        high.y = high.y.max(block.y + block.height);
    }
    [low, high]
}

fn cross_axis_detours(blocks: &[NodeGeometry], edges: &[Interface], horizontal: bool) -> usize {
    edges
        .iter()
        .filter(|interface| {
            let [a, b] = interface.owners.map(|owner| &blocks[owner]);
            let [(first, aw), (second, bw)] = [a, b].map(|body| cross_axis(body, horizontal));
            first + aw < second || second + bw < first
        })
        .count()
}

#[derive(PartialEq, PartialOrd)]
struct InterfaceScore {
    crossings: usize,
    span: f64,
}

fn cross_axis(body: &NodeGeometry, horizontal: bool) -> (f64, f64) {
    if horizontal {
        (body.y, body.height)
    } else {
        (body.x, body.width)
    }
}

fn set_cross_axis(body: &mut NodeGeometry, horizontal: bool, value: f64) {
    if horizontal {
        body.y = value;
    } else {
        body.x = value;
    }
}

fn order_interfaces(
    blocks: &mut [NodeGeometry],
    ranks: &[RigidRank],
    interfaces: &[Interface],
    horizontal: bool,
) {
    let mut levels = vec![Vec::new(); blocks.len()];
    for (slot, rank) in ranks.iter().enumerate() {
        levels[rank.level].push(slot);
    }
    for row in &mut levels {
        row.sort_by(|&a, &b| {
            cross_axis(&blocks[a], horizontal)
                .0
                .partial_cmp(&cross_axis(&blocks[b], horizontal).0)
                .expect("finite cross-axis coordinates")
        });
    }
    let mut score = interface_score(blocks, interfaces, horizontal);
    for _ in 0..2 {
        let mut improved = false;
        for row in &mut levels {
            for i in 1..row.len() {
                let [a, b] = [row[i - 1], row[i]];
                let (old_a, aw) = cross_axis(&blocks[a], horizontal);
                let (old_b, bw) = cross_axis(&blocks[b], horizontal);
                set_cross_axis(&mut blocks[a], horizontal, old_b + bw - aw);
                set_cross_axis(&mut blocks[b], horizontal, old_a);
                let candidate = interface_score(blocks, interfaces, horizontal);
                if candidate < score {
                    score = candidate;
                    row.swap(i - 1, i);
                    improved = true;
                } else {
                    set_cross_axis(&mut blocks[a], horizontal, old_a);
                    set_cross_axis(&mut blocks[b], horizontal, old_b);
                }
            }
        }
        if !improved {
            break;
        }
    }
}

fn interface_score(
    blocks: &[NodeGeometry],
    interfaces: &[Interface],
    horizontal: bool,
) -> InterfaceScore {
    let mut span = 0.0;
    let mut lines = Vec::with_capacity(interfaces.len());
    for edge in interfaces {
        let [from, to] = edge.owners.map(|slot| &blocks[slot]);
        let [mut a, mut b] = [0, 1].map(|index| {
            let node = &blocks[edge.owners[index]];
            let offset = edge.offsets[index];
            Point {
                x: node.x + offset.x,
                y: node.y + offset.y,
            }
        });
        if horizontal {
            if from.x + from.width / 2.0 < to.x + to.width / 2.0 {
                a.x = from.x + from.width;
                b.x = to.x;
            } else {
                a.x = from.x;
                b.x = to.x + to.width;
            }
            span += (a.y - b.y).abs();
        } else {
            if from.y + from.height / 2.0 < to.y + to.height / 2.0 {
                a.y = from.y + from.height;
                b.y = to.y;
            } else {
                a.y = from.y;
                b.y = to.y + to.height;
            }
            span += (a.x - b.x).abs();
        }
        lines.push([a, b]);
    }
    let side = |a: Point, b: Point, c: Point| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut crossings = 0;
    for (index, &[a, b]) in lines.iter().enumerate() {
        for &[c, d] in &lines[index + 1..] {
            if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
                crossings += 1;
            }
        }
    }
    InterfaceScore { crossings, span }
}

// Keep routes whose full polyline, ports and labels belong to one rigid block.
// The optional trial gives the external routing an independent workspace.
pub(super) fn copy_enclosed_routes(
    graph: &LayoutGraph,
    before: &crate::quality::PositionedGraph,
    selected: &crate::quality::PositionedGraph,
    paths: &mut [Vec<Point>],
) {
    let roots: Vec<_> = (0..graph.nodes.len())
        .map(|node| {
            std::iter::successors(Some(node), |&slot| graph.nodes[slot].parent)
                .last()
                .expect("every node has a root")
        })
        .collect();
    for (prior, route) in before.edges.iter().zip(paths) {
        let frame = roots[prior.source];
        if roots[prior.target] != frame
            || !before.nodes[frame].is_container
            || prior.points.len() < 2
        {
            continue;
        }
        let area = before.nodes[frame].body;
        if prior
            .points
            .iter()
            .any(|&point| !covers(area, point, 0.0, 0.0))
            || !attached(before.nodes[prior.source].body, prior.points[0])
            || !attached(
                before.nodes[prior.target].body,
                prior.points[prior.points.len() - 1],
            )
            || prior.label.is_some_and(|label| {
                !prior.label_is_positioned
                    || !covers(
                        area,
                        Point {
                            x: label.x,
                            y: label.y,
                        },
                        label.width,
                        label.height,
                    )
            })
        {
            continue;
        }
        let proposed = selected.nodes[frame].body;
        let dx = proposed.x - area.x;
        let dy = proposed.y - area.y;
        route.clear();
        route.extend(prior.points.iter().map(|point| Point {
            x: point.x + dx,
            y: point.y + dy,
        }));
    }
}

fn covers(area: crate::geometry::Box, origin: Point, width: f64, height: f64) -> bool {
    origin.x >= area.x
        && origin.y >= area.y
        && origin.x + width <= area.right()
        && origin.y + height <= area.bottom()
}

fn attached(area: crate::geometry::Box, point: Point) -> bool {
    covers(area, point, 0.0, 0.0)
        && (point.x == area.x
            || point.x == area.right()
            || point.y == area.y
            || point.y == area.bottom())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compound_ordering_uses_boundary_offsets() {
        let mut blocks =
            [[0.0, 0.0, 200.0], [0.0, 200.0, 40.0], [160.0, 200.0, 40.0]].map(|[x, y, width]| {
                NodeGeometry {
                    id: String::new(),
                    x,
                    y,
                    width,
                    height: 60.0,
                }
            });
        let ranks = [0, 1, 1].map(|level| RigidRank {
            level,
            origin: Point { x: 0.0, y: 0.0 },
        });
        let edges = [(1, 180.0), (2, 20.0)].map(|(to, offset)| Interface {
            owners: [0, to],
            offsets: [Point { x: offset, y: 0.0 }, Point { x: 20.0, y: 0.0 }],
            arrows: [false, true],
            label: None,
        });
        assert_eq!(interface_score(&blocks, &edges, false).crossings, 1);
        order_interfaces(&mut blocks, &ranks, &edges, false);
        assert_eq!(interface_score(&blocks, &edges, false).crossings, 0);
        assert!(blocks[1].x > blocks[2].x);
    }

    fn admission_blocks() -> [NodeGeometry; 3] {
        [[0.0, 0.0], [50.0, 160.0], [180.0, 320.0]].map(|[x, y]| NodeGeometry {
            id: String::new(),
            x,
            y,
            width: 100.0,
            height: 80.0,
        })
    }

    fn connection(from: usize, to: usize) -> Interface {
        Interface {
            owners: [from, to],
            offsets: [Point { x: 0.0, y: 0.0 }; 2],
            arrows: [false, true],
            label: None,
        }
    }

    #[test]
    fn compound_admission_direction_reversal_and_rigid_translation() {
        for horizontal in [false, true] {
            for reversed in [false, true] {
                let mut bodies = admission_blocks();
                if horizontal {
                    for body in &mut bodies {
                        std::mem::swap(&mut body.x, &mut body.y);
                        std::mem::swap(&mut body.width, &mut body.height);
                    }
                }
                let edges = [1, 2].map(|peer| {
                    if reversed {
                        connection(peer, 0)
                    } else {
                        connection(0, peer)
                    }
                });
                let original = bodies.clone();
                assert_eq!(cross_axis_detours(&bodies, &edges, horizontal), 1);
                assert_eq!(bodies, original);
                for body in &mut bodies {
                    body.x += 4096.25;
                    body.y -= 8192.5;
                }
                assert_eq!(cross_axis_detours(&bodies, &edges, horizontal), 1);
            }
        }
    }

    #[test]
    fn compound_admission_touching_and_degenerate_spans() {
        for (first_width, second_x, second_width, expected) in [
            (100.0, 100.0, 20.0, 0),
            (100.0, 101.0, 20.0, 1),
            (100.0, 50.0, 0.0, 0),
            (0.0, 0.0, 0.0, 0),
            (0.0, 1.0, 0.0, 1),
        ] {
            let mut bodies = admission_blocks();
            bodies[0].width = first_width;
            bodies[1].x = second_x;
            bodies[1].width = second_width;
            assert_eq!(
                cross_axis_detours(&bodies, &[connection(0, 1)], false),
                expected
            );
        }
    }
}
