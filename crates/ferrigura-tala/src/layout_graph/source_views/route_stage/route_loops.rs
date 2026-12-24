// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/{loops/loops,routing/loop_router}.go.

use super::{
    GraphArena,
    ovg::{ports::SourceOvg, source_ovg_distance},
    tree_lane::TreeVisibility,
};
use crate::fast_hash::{FastHashMap, FastHashSet};
use crate::go_sort::{sort, stable_sort_by};
use crate::layout_graph::{
    LayoutEdge,
    geometry::{go_max, go_min},
};
use crate::node_shape::{D2ShapeKind, PortShape, PortSide, positioned_table_column_port};
use crate::route_output::Anchor;
use crate::{Error, NodeGeometry, Point};

const LOOP_GAP: f64 = 30.0;
const CORNERS: [[PortSide; 2]; 4] = [
    [PortSide::Left, PortSide::Top],
    [PortSide::Top, PortSide::Right],
    [PortSide::Bottom, PortSide::Left],
    [PortSide::Right, PortSide::Bottom],
];

#[derive(Debug, PartialEq)]
pub(crate) struct NativeLoopRoute {
    pub(crate) edge: usize,
    pub(crate) points: Vec<Point>,
    pub(crate) vertices: Vec<Option<usize>>,
    pub(crate) ports: [Point; 2],
}

impl GraphArena {
    pub(crate) fn route_source_loops(
        &mut self,
        node: usize,
        ovg: &SourceOvg,
    ) -> Result<Vec<NativeLoopRoute>, Error> {
        self.route_source_chosen_loops(node, ovg, None)
    }

    pub(super) fn route_source_selected_loops(
        &mut self,
        node: usize,
        ovg: &SourceOvg,
        selected: &FastHashSet<usize>,
    ) -> Result<Vec<NativeLoopRoute>, Error> {
        self.route_source_chosen_loops(node, ovg, Some(selected))
    }

    fn route_source_chosen_loops(
        &mut self,
        node: usize,
        ovg: &SourceOvg,
        selected: Option<&FastHashSet<usize>>,
    ) -> Result<Vec<NativeLoopRoute>, Error> {
        let top_left = self.node_state.get(node).and_then(|state| state.top_left);
        self.route_source_loop_paths(node, top_left, selected)?
            .into_iter()
            .map(|slot| {
                let edge = &self.ordered_graph.edges[slot];
                make_loop_route(slot, edge, &self.edge_routes[&slot], ovg)
            })
            .collect()
    }

    pub(crate) fn refresh_source_loop_offsets(&mut self, node: usize) -> Result<(), Error> {
        let state = self.node_state.get_mut(node).ok_or(Error::InvalidGraph)?;
        state.raw_loop_offsets = None;
        state.loop_offsets = None;
        if !self.ordered_graph.nodes[node]
            .incident_edges
            .iter()
            .any(|&edge| {
                let edge = &self.ordered_graph.edges[edge];
                edge.from == edge.to
            })
        {
            return Ok(());
        }

        let top_left = state.top_left.unwrap_or(Point { x: 0.0, y: 0.0 });
        let paths = self.route_source_loop_paths(node, Some(top_left), None)?;
        let body = &self.ordered_graph.nodes[node];
        let [extension_x, extension_y] = self.source_shape_kind(node).source_modifier_extent(
            body.packing_decoration.is_3d,
            body.packing_decoration.is_multiple,
        );
        let initial = [
            top_left.x,
            top_left.y - extension_y,
            (top_left.x + body.width).round() + extension_x,
            (top_left.y + body.height).round(),
        ];
        let measured = paths.iter().try_fold(initial, |mut bounds, &edge| {
            let [minimum, maximum] = self.source_route_bounds(edge)?;
            bounds[0] = go_min(bounds[0], minimum.x);
            bounds[1] = go_min(bounds[1], minimum.y);
            bounds[2] = go_max(bounds[2], maximum.x);
            bounds[3] = go_max(bounds[3], maximum.y);
            Ok(bounds)
        });
        for edge in paths {
            // The routes were measured in this node's current coordinate space.
            // Placement will move it, so routing must compute fresh points.
            self.edge_routes.remove(&edge);
        }
        let bounds = measured?;
        self.node_state[node].loop_offsets = Some(std::array::from_fn(|side| {
            (bounds[side] - initial[side]).abs().round()
        }));
        Ok(())
    }

    fn route_source_loop_paths(
        &mut self,
        node: usize,
        top_left: Option<Point>,
        selected: Option<&FastHashSet<usize>>,
    ) -> Result<Vec<usize>, Error> {
        let body = self
            .ordered_graph
            .nodes
            .get(node)
            .ok_or(Error::InvalidGraph)?;
        let edges = &self.ordered_graph.edges;
        let arrows = |slot| arrowheads(&self.edge_arrowheads, &edges[slot], slot);
        let mut ordered = edges_in_order(&body.incident_edges, edges, &self.edge_arrowheads);
        ordered.retain(|&edge| edges[edge].from == edges[edge].to);
        if ordered.is_empty() {
            return Ok(Vec::new());
        }

        let state = &self.node_state[node];
        let Point { x, y } = top_left.ok_or(Error::InvalidGraph)?;
        let body = NodeGeometry {
            id: String::new(),
            x,
            y,
            width: body.width,
            height: body.height,
        };
        let kind = self.source_shape_kind(node);
        let columns = if kind == D2ShapeKind::Table {
            u16::try_from(state.table_columns).map_err(|_| Error::WorkLimit)?
        } else {
            0
        };
        let split = state.separate_loop_corners
            && ordered.len() >= 2
            && ordered
                .iter()
                .all(|&edge| arrows(edge) == arrows(ordered[0]));

        let chosen = |&edge: &usize| selected.is_none_or(|selected| selected.contains(&edge));
        let mut row_routes = if columns == 0 {
            FastHashMap::default()
        } else {
            self.route_loop_rows(&body, columns, &ordered, selected)?
        };

        let mut corners = None;
        for (position, &slot) in ordered.iter().filter(|edge| chosen(edge)).enumerate() {
            let edge = &edges[slot];
            if edge.label.is_some() {
                self.edge_labels.entry(slot).or_default().anchor = Some(Anchor::OutsideTopCenter);
            }
            let path = if let Some(points) = row_routes.remove(&slot) {
                points
            } else {
                if corners.is_none() {
                    let mut available = make_loop_ports(&body, kind, columns);
                    if let Some(selected) = selected {
                        self.reserve_frozen_loop_corners(&mut available, &ordered, selected)?;
                    }
                    corners = Some(available);
                }
                let corners = corners.as_mut().expect("loop corners initialized");
                let assignment = arrows(slot);
                let index = if split {
                    [0, 3, 1, 2][position % CORNERS.len()]
                } else {
                    find_loop_ports(corners, assignment).ok_or(Error::InvalidGraph)?
                };
                let pair = &mut corners[index];
                let path = route_corner(pair);
                pair.offsets = loop_offsets(&path, edge);
                pair.arrows = Some(assignment);
                Vec::from(path)
            };
            self.edge_routes.insert(slot, path);
        }

        Ok(ordered.into_iter().filter(chosen).collect())
    }

    fn route_loop_rows(
        &self,
        node: &NodeGeometry,
        columns: u16,
        ordered: &[usize],
        selected: Option<&FastHashSet<usize>>,
    ) -> Result<FastHashMap<usize, Vec<Point>>, Error> {
        let mut occupied = Vec::new();
        let lane_width = |edge: usize| {
            LOOP_GAP
                + self.ordered_graph.edges[edge]
                    .label
                    .as_ref()
                    .map_or(0.0, |label| label.width)
        };
        if let Some(selected) = selected {
            for &edge in ordered {
                if selected.contains(&edge) {
                    continue;
                }
                let mut near = f64::INFINITY;
                let mut far = f64::NEG_INFINITY;
                for segment in self.port_path(edge).windows(2) {
                    let [p, q] = [segment[0], segment[1]];
                    let depth = if p.x == q.x {
                        go_max(node.x - p.x, p.x - node.x - node.width)
                    } else if p.y == q.y {
                        go_max(node.y - p.y, p.y - node.y - node.height)
                    } else {
                        0.0
                    };
                    if depth > 0.0 {
                        near = go_min(near, depth);
                        far = go_max(far, depth);
                    }
                }
                if near <= far {
                    occupied.push([near, far + lane_width(edge)]);
                }
            }
        }
        let mut band_order: Vec<_> = (0..occupied.len()).collect();
        sort(&mut band_order, |a, b| occupied[a][0] < occupied[b][0]);
        let mut occupied = band_order.into_iter().map(|slot| occupied[slot]).peekable();
        let mut routes = FastHashMap::default();
        let mut depth = LOOP_GAP;
        let mut next_free = LOOP_GAP;
        for &edge in ordered {
            let Some(ends) = self
                .edge_columns
                .get(&edge)
                .filter(|ends| ends.iter().any(Option::is_some))
            else {
                continue;
            };
            let width = lane_width(edge);
            if selected.is_none_or(|chosen| chosen.contains(&edge)) {
                let mut lane = go_max(depth, next_free);
                while let Some(&[near, far]) = occupied.peek() {
                    if lane + width <= near {
                        break;
                    }
                    lane = go_max(lane, far);
                    occupied.next();
                }
                routes.insert(edge, table_row_route(node, columns, *ends, lane)?);
                next_free = lane + width;
            }
            depth += width;
        }
        Ok(routes)
    }

    fn reserve_frozen_loop_corners(
        &self,
        ports: &mut [LoopPorts<'_>; 4],
        ordered: &[usize],
        selected: &FastHashSet<usize>,
    ) -> Result<(), Error> {
        for &edge in ordered {
            if selected.contains(&edge) || self.port_path(edge).len() < 2 {
                continue;
            }
            let [top_left, bottom_right] = self.source_route_bounds(edge)?;
            for pair in &mut *ports {
                let [mut horizontal, mut vertical] = pair.points;
                let [mut horizontal_side, mut vertical_side] = pair.sides;
                if matches!(horizontal_side, PortSide::Top | PortSide::Bottom) {
                    std::mem::swap(&mut horizontal, &mut vertical);
                    std::mem::swap(&mut horizontal_side, &mut vertical_side);
                }
                let dx = if horizontal_side == PortSide::Right {
                    bottom_right.x - horizontal.x
                } else {
                    horizontal.x - top_left.x
                };
                let dy = if vertical_side == PortSide::Bottom {
                    bottom_right.y - vertical.y
                } else {
                    vertical.y - top_left.y
                };
                if dx > 0.0 && dy > 0.0 {
                    pair.offsets[0] = go_max(pair.offsets[0], dx);
                    pair.offsets[1] = go_max(pair.offsets[1], dy);
                }
            }
        }
        Ok(())
    }
}

fn edges_in_order(
    incident: &[usize],
    edges: &[LayoutEdge],
    raw_arrows: &FastHashMap<usize, [String; 2]>,
) -> Vec<usize> {
    let mut ordered = incident.to_vec();
    // Go sorts the whole incidence row before filtering self-edges. The
    // source-only and target-only tie can affect ordering within a class.
    stable_sort_by(&mut ordered, |&a, &b| {
        let presence = |slot| arrow_presence(arrowheads(raw_arrows, &edges[slot], slot));
        let [first, second] = [a, b].map(presence);
        if first == second {
            let area = |slot: usize| {
                edges[slot]
                    .label
                    .as_ref()
                    .map_or(0.0, |label| label.width * label.height)
            };
            area(a) < area(b)
        } else {
            arrow_rank(first) < arrow_rank(second)
        }
    });
    ordered
}

fn arrowheads<'a>(
    raw: &'a FastHashMap<usize, [String; 2]>,
    edge: &LayoutEdge,
    slot: usize,
) -> [&'a str; 2] {
    raw.get(&slot).map_or_else(
        || {
            [edge.source_arrow, edge.target_arrow]
                .map(|present| if present { "triangle" } else { "none" })
        },
        |heads| heads.each_ref().map(String::as_str),
    )
}

fn arrow_presence(arrows: [&str; 2]) -> [bool; 2] {
    arrows.map(|head| !matches!(head, "" | "none"))
}

fn arrow_rank([source, target]: [bool; 2]) -> u8 {
    match (source, target) {
        (true, true) => 1,
        (false, false) => 2,
        _ => 0,
    }
}

struct LoopPorts<'a> {
    points: [Point; 2],
    sides: [PortSide; 2],
    offsets: [f64; 2],
    arrows: Option<[&'a str; 2]>,
}

fn make_loop_ports<'a>(node: &NodeGeometry, kind: D2ShapeKind, columns: u16) -> [LoopPorts<'a>; 4] {
    let (groups, _) = kind.source_snap_ports(node.width, node.height, columns);
    let ports = groups.map(|group| {
        group
            .values()
            .map(|[x, y]| Point {
                x: node.x + (node.width * x).round(),
                y: node.y + (node.height * y).round(),
            })
            .collect::<Vec<_>>()
    });
    CORNERS.map(|sides| {
        let mut distance = f64::INFINITY;
        let mut points = [Point { x: 0.0, y: 0.0 }; 2];
        for &from in &ports[sides[0] as usize] {
            for &to in &ports[sides[1] as usize] {
                let next = source_ovg_distance(from, to);
                if next < distance {
                    points = [from, to];
                    distance = next;
                }
            }
        }
        LoopPorts {
            points,
            sides,
            offsets: [0.0; 2],
            arrows: None,
        }
    })
}

fn find_loop_ports(corners: &[LoopPorts<'_>; 4], arrows: [&str; 2]) -> Option<usize> {
    corners
        .iter()
        .position(|pair| pair.arrows == Some(arrows))
        .or_else(|| corners.iter().position(|pair| pair.arrows.is_none()))
        .or_else(|| {
            let present = arrow_presence(arrows);
            corners.iter().position(|pair| {
                pair.arrows
                    .is_some_and(|heads| arrow_presence(heads) == present)
            })
        })
}

fn route_corner(pair: &LoopPorts<'_>) -> [Point; 5] {
    let [from, to] = pair.points;
    let [horizontal, vertical] = pair.offsets;
    let bend = |mut point: Point, side| {
        match side {
            PortSide::Top => point.y = point.y - vertical - LOOP_GAP,
            PortSide::Left => point.x = point.x - horizontal - LOOP_GAP,
            PortSide::Bottom => point.y = point.y + vertical + LOOP_GAP,
            PortSide::Right => point.x = point.x + horizontal + LOOP_GAP,
        }
        point
    };
    let [first, last] = [bend(from, pair.sides[0]), bend(to, pair.sides[1])];
    let intersection = if matches!(pair.sides[0], PortSide::Top | PortSide::Bottom) {
        Point {
            x: last.x,
            y: first.y,
        }
    } else {
        Point {
            x: first.x,
            y: last.y,
        }
    };
    [from, first, intersection, last, to]
}

fn loop_offsets([from, first, _, last, to]: &[Point; 5], edge: &LayoutEdge) -> [f64; 2] {
    let [mut horizontal, mut vertical] = if from.x == first.x {
        [(to.x - last.x).abs(), (from.y - first.y).abs()]
    } else {
        [(from.x - first.x).abs(), (to.y - last.y).abs()]
    };
    if let Some(label) = &edge.label {
        horizontal += label.width;
        vertical += label.height;
    }
    [horizontal, vertical]
}

fn table_row_route(
    node: &NodeGeometry,
    columns: u16,
    [from_column, to_column]: [Option<usize>; 2],
    gap: f64,
) -> Result<Vec<Point>, Error> {
    let left = node.x - gap;
    let row_port = |side, column| {
        positioned_table_column_port(
            PortShape::Table(columns),
            node,
            side,
            u16::try_from(column).map_err(|_| Error::InvalidGraph)?,
        )
        .ok_or(Error::InvalidGraph)
    };
    let (Some(from_column), Some(to_column)) = (from_column, to_column) else {
        let column = from_column.or(to_column).ok_or(Error::InvalidGraph)?;
        let row = row_port(PortSide::Left, column)?;
        let top = Point {
            x: node.x + (node.width / 4.0).round(),
            y: node.y,
        };
        let mut points = Vec::from([
            row,
            Point { x: left, y: row.y },
            Point {
                x: left,
                y: top.y - gap,
            },
            Point {
                x: top.x,
                y: top.y - gap,
            },
            top,
        ]);
        if from_column.is_none() {
            points.reverse();
        }
        return Ok(points);
    };
    let from = row_port(PortSide::Left, from_column)?;
    let to = row_port(PortSide::Left, to_column)?;
    if from.y != to.y {
        return Ok(Vec::from([
            from,
            Point { x: left, y: from.y },
            Point { x: left, y: to.y },
            to,
        ]));
    }
    let to = row_port(PortSide::Right, to_column)?;
    let across = if from.y > node.y + node.height / 2.0 {
        node.y + node.height + gap
    } else {
        node.y - gap
    };
    let right = to.x + gap;
    Ok(Vec::from([
        from,
        Point { x: left, y: from.y },
        Point { x: left, y: across },
        Point {
            x: right,
            y: across,
        },
        Point { x: right, y: to.y },
        to,
    ]))
}

fn make_loop_route(
    edge: usize,
    record: &LayoutEdge,
    path: &[Point],
    ovg: &SourceOvg,
) -> Result<NativeLoopRoute, Error> {
    let start = ovg.center(record.from).ok_or(Error::InvalidGraph)?;
    let end = ovg.center(record.to).ok_or(Error::InvalidGraph)?;
    let ports = [
        *path.first().ok_or(Error::InvalidGraph)?,
        *path.last().ok_or(Error::InvalidGraph)?,
    ];
    let mut points = Vec::with_capacity(path.len() + 2);
    points.push(ovg.point(start));
    points.extend_from_slice(path);
    points.push(ovg.point(end));
    let mut vertices = vec![None; points.len()];
    vertices[0] = Some(start);
    vertices[points.len() - 1] = Some(end);
    Ok(NativeLoopRoute {
        edge,
        points,
        vertices,
        ports,
    })
}

#[cfg(test)]
mod tests;
