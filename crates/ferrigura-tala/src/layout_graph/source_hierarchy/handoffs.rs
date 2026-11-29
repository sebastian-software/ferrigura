// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/handoffs.go.

use std::collections::{HashMap, HashSet};

use crate::go_sort;
use crate::layout_graph::Direction;
use crate::layout_graph::geometry::{go_max, go_min};
use crate::layout_graph::source_views::{GraphArena, ViewId};
use crate::limits::Cancellation;
use crate::{Error, Point};

pub(crate) const MAX_HANDOFF_ROWS: usize = 6;
pub(crate) const INSIDE_TOP_CENTER: i8 = 14;
pub(crate) const INSIDE_BOTTOM_CENTER: i8 = 20;
const MAX_GRAPH_SIZE: f64 = 30_000.0;
const INSET: f64 = 24.0;
const CORRIDOR: f64 = 80.0;
const ROW_GAP: f64 = 26.0;

type Rows = Vec<[usize; 2]>;

impl GraphArena {
    pub(crate) fn place_source_handoffs(
        &mut self,
        view: ViewId,
        declaration: &HashMap<i64, usize>,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        let graph = self.view(view);
        let Some(roots) = self.containers(view).get(&None) else {
            return Ok(false);
        };
        let direction = self.directions(view).get(&None);
        if roots.len() != 2
            || graph.edges.is_empty()
            || graph.edges.len() > MAX_HANDOFF_ROWS * (MAX_HANDOFF_ROWS + 1) / 2
            || !matches!(direction, Some(Direction::Left | Direction::Right))
        {
            return Ok(false);
        }
        let flip = direction == Some(&Direction::Left);
        let first = &self.ordered_graph.edges[graph.edges[0]];
        let Some(from) = self.ordered_graph.nodes[first.from].parent else {
            return Ok(false);
        };
        let Some(to) = self.ordered_graph.nodes[first.to].parent else {
            return Ok(false);
        };
        if from == to
            || [from, to]
                .iter()
                .any(|&node| self.ordered_graph.nodes[node].parent.is_some())
        {
            return Ok(false);
        }
        let panels = [from, to];
        let children = panels.map(|node| {
            self.containers(view)
                .get(&Some(node))
                .map_or(&[][..], Vec::as_slice)
        });
        if children[0].len() != children[1].len()
            || !(2..=MAX_HANDOFF_ROWS).contains(&children[0].len())
            || graph.nodes.len() != children[0].len() * 2 + 2
            || !self.handoff_connections(view, panels)
        {
            return Ok(false);
        }
        let mut sources = children[0].to_vec();
        go_sort::sort(&mut sources, |a, b| {
            let order = |node: usize| {
                declaration
                    .get(&self.ordered_graph.nodes[node].id)
                    .copied()
                    .unwrap_or_default()
            };
            order(a) < order(b)
        });
        let Some(rows) = unique_rows(self, &sources, children[1]) else {
            return Ok(false);
        };
        let ordered = order_rows(self, view, &rows, cancellation);
        check(cancellation)?;
        let Some(drawing) = Drawing::plan(self, view, panels, children, &ordered, flip) else {
            return Ok(false);
        };
        drawing.apply(self, view, panels);
        Ok(true)
    }

    fn handoff_connections(&self, view: ViewId, [source, target]: [usize; 2]) -> bool {
        let mut seen = HashSet::new();
        self.view(view).edges.iter().all(|&slot| {
            let edge = &self.ordered_graph.edges[slot];
            let arrows = self.edge_arrowheads.get(&slot).map_or(
                [edge.source_arrow, edge.target_arrow],
                |heads| {
                    heads
                        .each_ref()
                        .map(|head| !head.is_empty() && head != "none")
                },
            );
            seen.insert([edge.from, edge.to])
                && self.ordered_graph.nodes[edge.from].parent == Some(source)
                && self.ordered_graph.nodes[edge.to].parent == Some(target)
                && !self.node_state[edge.from].invisible
                && !self.node_state[edge.to].invisible
                && arrows == [false, true]
                && !self
                    .sequence_edge_facts
                    .get(&slot)
                    .is_some_and(|facts| facts.invisible)
                && !edge.is_curve
                && edge.label.is_none()
                && !self
                    .edge_endpoint_labels
                    .get(&slot)
                    .is_some_and(|labels| labels.size.iter().any(Option::is_some))
        })
    }
}

fn unique_rows(arena: &GraphArena, from: &[usize], to: &[usize]) -> Option<Rows> {
    let mut available = to.iter().copied().collect::<HashSet<_>>();
    let mut rows = vec![None; from.len()];
    for _ in from {
        let (slot, target) = from.iter().enumerate().find_map(|(i, &node)| {
            if rows[i].is_some() {
                return None;
            }
            let mut destinations = arena.ordered_graph.nodes[node]
                .incident_edges
                .iter()
                .map(|&edge| arena.ordered_graph.edges[edge].to)
                .filter(|to| available.contains(to));
            let target = destinations.next()?;
            destinations.next().is_none().then_some((i, target))
        })?;
        rows[slot] = Some([from[slot], target]);
        available.remove(&target);
    }
    rows.into_iter().collect()
}

fn order_rows(
    arena: &GraphArena,
    view: ViewId,
    rows: &[[usize; 2]],
    cancellation: Cancellation<'_>,
) -> Rows {
    let node_rows = row_indices(rows);
    let connections = arena
        .view(view)
        .edges
        .iter()
        .map(|&edge| {
            let edge = &arena.ordered_graph.edges[edge];
            [node_rows[&edge.from], node_rows[&edge.to]].map(|row| row as i32)
        })
        .collect::<Vec<_>>();
    let count = rows.len();
    let mut search = RowSearch {
        connections: &connections,
        min_cost: [0, (connections.len() - count) as i32, 0],
        best_cost: [i32::MAX; 3],
        best: Vec::new(),
        order: vec![0; count],
        positions: vec![0; count],
        cancellation,
    };
    search.visit(0, 0);
    search.best.into_iter().map(|index| rows[index]).collect()
}

fn row_indices(rows: &[[usize; 2]]) -> HashMap<usize, usize> {
    rows.iter()
        .enumerate()
        .flat_map(|(i, row)| row.map(|node| (node, i)))
        .collect()
}

struct RowSearch<'a, 'cancel> {
    connections: &'a [[i32; 2]],
    min_cost: [i32; 3],
    best_cost: [i32; 3],
    best: Vec<usize>,
    order: Vec<usize>,
    positions: Vec<i32>,
    cancellation: Cancellation<'cancel>,
}

impl RowSearch<'_, '_> {
    fn visit(&mut self, depth: usize, used: u8) {
        if self.cancellation.reason().is_some() || self.best_cost == self.min_cost {
            return;
        }
        if depth < self.order.len() {
            for i in 0..self.order.len() {
                if used & (1 << i) == 0 {
                    self.order[depth] = i;
                    self.positions[i] = depth as i32;
                    self.visit(depth + 1, used | (1 << i));
                }
            }
            return;
        }

        let mut cost = [0; 3];
        let position = |node: i32| self.positions[node as usize];
        for (i, &[from, to]) in self.connections.iter().enumerate() {
            let (a, b) = (position(from), position(to));
            cost[1] += (a - b).abs();
            for &[x, y] in &self.connections[..i] {
                cost[0] += i32::from((a - position(x)) * (b - position(y)) < 0);
            }
        }
        for (i, &at) in self.positions.iter().enumerate() {
            cost[2] += (at - i as i32).abs();
        }
        if cost < self.best_cost {
            self.best_cost = cost;
            self.best.clone_from(&self.order);
        }
    }
}

struct Drawing {
    widths: [f64; 2],
    height: f64,
    positions: HashMap<usize, Point>,
    routes: Vec<Vec<Point>>,
    flip_at: Option<f64>,
}

impl Drawing {
    fn plan(
        arena: &GraphArena,
        view: ViewId,
        panels: [usize; 2],
        children: [&[usize]; 2],
        rows: &[[usize; 2]],
        flip: bool,
    ) -> Option<Self> {
        let (widths, [top_title, bottom_title]) = panel_bounds(arena, panels, children)?;
        let mut y = top_title + 20.0;
        let mut positions = HashMap::with_capacity(arena.view(view).nodes.len());
        for &[from, to] in rows {
            let [from_body, to_body] = [from, to].map(|node| &arena.ordered_graph.nodes[node]);
            let height = go_max(from_body.height, to_body.height);
            positions.insert(
                from,
                Point {
                    x: widths[0] - INSET - from_body.width,
                    y: y + (height - from_body.height) / 2.0,
                },
            );
            positions.insert(
                to,
                Point {
                    x: widths[0] + CORRIDOR + INSET,
                    y: y + (height - to_body.height) / 2.0,
                },
            );
            y += height + ROW_GAP;
        }
        let height = y - ROW_GAP + INSET + bottom_title;
        positions.insert(panels[0], Point { x: 0.0, y: 0.0 });
        positions.insert(
            panels[1],
            Point {
                x: widths[0] + CORRIDOR,
                y: 0.0,
            },
        );
        let slots = handoff_ports(arena, rows)?;
        let total_width = widths[0] + CORRIDOR + widths[1];
        if total_width > MAX_GRAPH_SIZE || height > MAX_GRAPH_SIZE {
            return None;
        }
        let mut routes = Vec::with_capacity(arena.view(view).edges.len());
        for &edge in &arena.view(view).edges {
            let record = &arena.ordered_graph.edges[edge];
            let [from_body, to_body] =
                [record.from, record.to].map(|node| &arena.ordered_graph.nodes[node]);
            let (p, q) = (positions[&record.from], positions[&record.to]);
            let [start, end] = slots.get(&edge).copied().unwrap_or_default();
            let mut a = Point {
                x: p.x + from_body.width,
                y: p.y + from_body.height / 2.0 + start,
            };
            let mut b = Point {
                x: q.x,
                y: q.y + to_body.height / 2.0 + end,
            };
            if (a.y - b.y).abs() > 1.4 * (b.x - a.x) {
                return None;
            }
            if flip {
                a.x = total_width - a.x;
                b.x = total_width - b.x;
            }
            routes.push(vec![a, b]);
        }
        Some(Self {
            widths,
            height,
            positions,
            routes,
            flip_at: flip.then_some(total_width),
        })
    }

    fn apply(self, arena: &mut GraphArena, view: ViewId, panels: [usize; 2]) {
        for (panel, width) in panels.into_iter().zip(self.widths) {
            let node = &mut arena.ordered_graph.nodes[panel];
            node.width = width;
            node.height = self.height;
            if node.label.is_some() && !node.packing_decoration.label_position_fixed {
                let icon = arena.icon_position(panel);
                arena.set_decoration_positions(panel, Some(INSIDE_TOP_CENTER), icon);
            }
        }
        for (slot, mut point) in self.positions {
            if let Some(width) = self.flip_at {
                point.x = width - point.x - arena.ordered_graph.nodes[slot].width;
            }
            let node = &mut arena.node_state[slot];
            node.top_left = Some(point);
            node.position_identity = node.position_identity.wrapping_add(1);
        }
        let edges = arena.view(view).edges.clone();
        for (edge, route) in edges.into_iter().zip(self.routes) {
            arena.edge_routes.insert(edge, route);
        }
    }
}

fn panel_bounds(
    arena: &GraphArena,
    panels: [usize; 2],
    children: [&[usize]; 2],
) -> Option<([f64; 2], [f64; 2])> {
    let mut widths = [0.0; 2];
    let mut titles = [0.0; 2];
    for (i, panel) in panels.into_iter().enumerate() {
        let body = &arena.ordered_graph.nodes[panel];
        if let Some(label) = &body.label {
            widths[i] = label.width;
            let bottom = body.packing_decoration.label_position_fixed
                && arena.label_position(panel) == Some(INSIDE_BOTTOM_CENTER);
            let title = &mut titles[usize::from(bottom)];
            *title = go_max(*title, label.height);
        }
        for &child in children[i] {
            let body = &arena.ordered_graph.nodes[child];
            if body.height < 2.0
                || body.label.as_ref().is_some_and(|label| {
                    arena
                        .label_position(child)
                        .is_some_and(|code| (1..=12).contains(&code))
                        || label.width > body.width
                        || label.height > body.height
                })
            {
                return None;
            }
            widths[i] = go_max(widths[i], body.width);
        }
        widths[i] += 2.0 * INSET;
    }
    Some((widths, titles))
}

fn handoff_ports(arena: &GraphArena, rows: &[[usize; 2]]) -> Option<HashMap<usize, [f64; 2]>> {
    let indices = row_indices(rows);
    let mut slots = HashMap::<usize, [f64; 2]>::new();
    for &node in rows.iter().flatten() {
        let body = &arena.ordered_graph.nodes[node];
        let delta = |edge: usize| {
            let edge = &arena.ordered_graph.edges[edge];
            indices[&edge.from] as i32 + indices[&edge.to] as i32 - 2 * indices[&node] as i32
        };
        let mut groups = [Vec::new(), Vec::new()];
        for &edge in &body.incident_edges {
            let distance = delta(edge);
            if distance != 0 {
                groups[usize::from(distance > 0)].push(edge);
            }
        }
        for (sign, group) in groups
            .iter_mut()
            .enumerate()
            .filter(|(_, group)| !group.is_empty())
        {
            let pitch = go_min(
                12.0,
                ((body.height / 2.0 - 6.0) / group.len() as f64).floor(),
            );
            if pitch < 10.0 {
                return None;
            }
            let multiplier = 2 * sign as i32 - 1;
            go_sort::sort(group, |a, b| multiplier * (delta(a) - delta(b)) < 0);
            for (i, &edge) in group.iter().enumerate() {
                let offset = f64::from(multiplier * (i + 1) as i32) * pitch;
                let end = usize::from(node != arena.ordered_graph.edges[edge].from);
                slots.entry(edge).or_default()[end] = offset;
            }
        }
    }
    Some(slots)
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
