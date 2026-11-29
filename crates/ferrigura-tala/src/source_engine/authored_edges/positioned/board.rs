// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_alignment.go.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use super::{AuthoredPositionedGraph, RoutePatch, check};
use crate::layout_graph::object_lookup_key;
use crate::limits::Cancellation;
use crate::{Error, Point};

const MAX_GRAPH_SIZE: f64 = 30_000.0;
const MAX_BOARD_ENTITIES: usize = 256;
const MAX_BOARD_POINTS: usize = 4096;

mod groups;
mod leaf;
mod offset;
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;
mod rect;
mod reparent;
use offset::{OffsetBounds, offset};
#[cfg(any(test, feature = "oracle-probes"))]
pub use proof::{SourceBoardScenario, source_board_checkpoints};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct BoardSettings {
    direction: Option<String>,
    seeds: Option<Value>,
    root_parent: Option<usize>,
    tree_order: Option<Vec<Option<usize>>>,
    root_fixed: bool,
    root_near: bool,
    root_sized: bool,
    root_grid: bool,
    legend: bool,
    container_dots: bool,
    all_paper: bool,
}

#[derive(Clone)]
struct BoardNode<'a> {
    local: &'a str,
    identity: String,
    label: &'a str,
    label_size: [i64; 2],
    decoration: [Option<i8>; 2],
    parent: Option<usize>,
    children: Vec<usize>,
    shape: &'a str,
    body: [f64; 4],
    container: bool,
    visible: bool,
    group_supported: bool,
    leaf_supported: bool,
}

#[derive(Clone)]
struct BoardEdge {
    handle: usize,
    endpoints: [usize; 2],
    arrows: [bool; 2],
    identity: String,
    path: Vec<Point>,
    group_supported: bool,
    leaf_supported: bool,
}

#[derive(Clone)]
struct Board<'a> {
    source: &'a AuthoredPositionedGraph,
    root_children: Vec<usize>,
    nodes: Vec<BoardNode<'a>>,
    edges: Vec<BoardEdge>,
    groups_supported: bool,
    leaves_supported: bool,
    direction: Option<crate::layout_graph::Direction>,
}

impl AuthoredPositionedGraph {
    pub(super) fn source_theme(&self) -> crate::layout_graph::source_views::StepTheme {
        self.theme
            .unwrap_or(crate::layout_graph::source_views::StepTheme {
                container_dots: self.board.container_dots,
                all_paper: self.board.all_paper,
            })
    }

    /// Continue an authored, positioned board using identities from the previous
    /// board and the exporter’s integer coordinate limits.
    ///
    /// # Errors
    /// Returns cancellation before publishing any board changes.
    pub fn continue_board(
        &mut self,
        previous: &Self,
        cancellation: Cancellation<'_>,
    ) -> Result<bool, Error> {
        check(cancellation)?;
        if self
            .board
            .direction
            .as_ref()
            .or(self.graph.direction.as_ref())
            != previous
                .board
                .direction
                .as_ref()
                .or(previous.graph.direction.as_ref())
            || self.board.seeds != previous.board.seeds
        {
            return Ok(false);
        }
        let Some(previous) = Board::read(previous) else {
            return Ok(false);
        };
        let Some(current) = Board::read(self) else {
            return Ok(false);
        };
        let (applied, patch) =
            if let Some(plan) = leaf::continue_leaf(&previous, &current, cancellation)? {
                (true, plan)
            } else {
                align_board(&previous, &current, cancellation)?
            };
        if let Some(patch) = patch {
            patch.apply(self);
        }
        Ok(applied)
    }
}

impl<'a> Board<'a> {
    fn read(graph: &'a AuthoredPositionedGraph) -> Option<Self> {
        Self::read_records(graph, true)
    }

    fn read_records(graph: &'a AuthoredPositionedGraph, require_routes: bool) -> Option<Self> {
        let root = &graph.board;
        let theme = graph.source_theme();
        let edge_count = graph
            .edge_order
            .as_ref()
            .map_or(graph.graph.edges.len(), Vec::len);
        if graph.root_level != 0
            || graph.is_partial_layout
            || root.root_parent.is_some()
            || root.root_fixed
            || root.root_near
            || root.root_sized
            || root.root_grid
            || root.legend
            || graph.root_shape.as_deref() == Some("sequence_diagram")
            || !(1..=MAX_BOARD_ENTITIES).contains(&graph.objects.len())
            || graph.objects.len() != graph.graph.nodes.len()
            || edge_count > MAX_BOARD_ENTITIES
            || edge_count != graph.graph.edges.len()
        {
            return None;
        }

        if let Some(order) = &root.tree_order {
            if order.len() != graph.objects.len() {
                return None;
            }
            let mut seen = HashSet::with_capacity(order.len());
            for &node in order {
                let node = node?;
                if node >= graph.objects.len() || !seen.insert(node) {
                    return None;
                }
            }
        }

        let mut arena = graph.translate(Cancellation::None).ok()?;
        arena
            .bind_source_authored_node_ids(
                &graph.objects,
                graph.root_id.as_deref(),
                Cancellation::None,
            )
            .ok()?;
        let direction = arena.ordered_graph.direction;
        let mut nodes: Vec<_> = arena.ordered_graph.nodes.iter().collect();
        nodes.sort_unstable_by_key(|node| node.input_index);
        let mut nodes = nodes
            .into_iter()
            .map(|node| {
                let object = &graph.objects[node.input_index];
                let authored = &graph.graph.nodes[node.input_index];
                let geometry = object.geometry.as_ref()?;
                let body = geometry.board_box()?;
                let [x, y, width, height] = body;
                if object.left.is_some()
                    || object.top.is_some()
                    || object.near.is_some()
                    || geometry.board_has_own_layout()
                    || !board_point(Point { x, y })
                    || !board_dimension(width)
                    || !board_dimension(height)
                {
                    return None;
                }
                let container = !node.children.is_empty();
                let shape = geometry.board_shape();
                let pattern = if theme.container_dots {
                    container
                } else {
                    theme.all_paper
                };
                let group_supported = authored.direction.as_deref().is_none_or(str::is_empty)
                    && (!container
                        || object.width.is_none() && object.height.is_none() && shape != "square")
                    && geometry.board_group_supported(container, [width, height]);
                Some(BoardNode {
                    local: &object.id,
                    identity: object_lookup_key(&node.absolute_id).into_owned(),
                    label: &authored.label,
                    label_size: geometry.board_label_size(),
                    decoration: geometry.board_decoration(),
                    parent: node
                        .parent
                        .map(|parent| arena.ordered_graph.nodes[parent].input_index),
                    children: Vec::new(),
                    shape,
                    body,
                    container,
                    visible: geometry.board_visible(&authored.label, pattern),
                    group_supported,
                    leaf_supported: !container
                        && group_supported
                        && geometry.board_leaf_supported(pattern, &authored.label),
                })
            })
            .collect::<Option<Vec<_>>>()?;

        let tree_order = root.tree_order.as_ref().map_or_else(
            || {
                arena
                    .ordered_graph
                    .nodes
                    .iter()
                    .map(|node| node.input_index)
                    .collect()
            },
            |order| order.iter().flatten().copied().collect::<Vec<_>>(),
        );
        let mut root_children = Vec::new();
        for slot in tree_order {
            if let Some(parent) = nodes[slot].parent {
                nodes[parent].children.push(slot);
            } else {
                root_children.push(slot);
            }
        }

        let object_path = |mut node| {
            let mut path = Vec::new();
            loop {
                let record: &BoardNode<'_> = &nodes[node];
                path.push(record.local);
                let Some(parent) = record.parent else {
                    break;
                };
                node = parent;
            }
            path.reverse();
            path
        };
        let mut handles = HashSet::with_capacity(edge_count);
        let mut route_points = 0;
        let mut edges = Vec::with_capacity(edge_count);
        for slot in 0..edge_count {
            let handle = if let Some(order) = &graph.edge_order {
                order[slot]?
            } else {
                slot
            };
            if !handles.insert(handle) {
                return None;
            }
            let record = graph.edges.get(handle)?;
            let [from, to] = record.board_endpoints()?;
            if from >= nodes.len() || to >= nodes.len() {
                return None;
            }
            let points = record.source_route_state().points;
            if require_routes && points.len() < 2 || points.len() > MAX_BOARD_POINTS - route_points
            {
                return None;
            }
            route_points += points.len();
            let path = points
                .into_iter()
                .map(|point| point.filter(|&point| board_point(point)))
                .collect::<Option<Vec<_>>>()?;
            edges.push(BoardEdge {
                handle,
                endpoints: [from, to],
                arrows: record.board_arrows(),
                identity: record.board_identity(&object_path(from), &object_path(to)),
                leaf_supported: path.len() >= 2
                    && record.board_leaf_supported()
                    && leaf::port_touches(nodes[from].body, path[0])
                    && leaf::port_touches(nodes[to].body, path[path.len() - 1]),
                path,
                group_supported: from != to && record.board_group_supported(),
            });
        }
        let simple_root = graph
            .root_shape
            .as_deref()
            .is_none_or(|shape| matches!(shape, "" | "rectangle"));
        let groups_supported = nodes.len() <= 40
            && edges.len() <= 48
            && simple_root
            && nodes.iter().all(|node| node.group_supported)
            && edges.iter().all(|edge| edge.group_supported);
        let leaves_supported = simple_root
            && nodes.iter().all(|node| node.leaf_supported)
            && edges.iter().all(|edge| edge.leaf_supported);
        let board = Self {
            source: graph,
            root_children,
            nodes,
            edges,
            groups_supported,
            leaves_supported,
            direction,
        };
        OffsetBounds::new(&board)
            .contains(Point { x: 0.0, y: 0.0 })
            .then_some(board)
    }
}

fn board_point(point: Point) -> bool {
    point.x.abs() <= MAX_GRAPH_SIZE && point.y.abs() <= MAX_GRAPH_SIZE
}

fn board_dimension(value: f64) -> bool {
    (1.0..=MAX_GRAPH_SIZE).contains(&value)
}

#[derive(Clone, Copy)]
struct Anchor {
    old: usize,
    current: usize,
}

fn board_anchors(previous: &Board<'_>, current: &Board<'_>) -> Vec<Anchor> {
    let mut old = HashMap::with_capacity(previous.nodes.len());
    let mut old_local = HashMap::with_capacity(previous.nodes.len());
    let mut new_local = HashMap::with_capacity(current.nodes.len());
    for (slot, node) in previous.nodes.iter().enumerate() {
        old.insert(node.identity.as_str(), slot);
        old_local
            .entry(object_lookup_key(node.local))
            .and_modify(|value| *value = None)
            .or_insert(Some(slot));
    }
    for node in &current.nodes {
        *new_local.entry(object_lookup_key(node.local)).or_insert(0) += 1;
    }
    let mut leaves = Vec::new();
    let mut moved = Vec::new();
    let mut containers = Vec::new();
    for (slot, node) in current.nodes.iter().enumerate() {
        if !node.visible {
            continue;
        }
        if let Some(&peer) = old.get(node.identity.as_str()) {
            let before = &previous.nodes[peer];
            if before.visible && node.container == before.container {
                let anchors = if node.container {
                    &mut containers
                } else {
                    &mut leaves
                };
                anchors.push(Anchor {
                    old: peer,
                    current: slot,
                });
            }
            continue;
        }
        let key = object_lookup_key(node.local);
        if new_local[&key] == 1
            && let Some(Some(peer)) = old_local.get(&key)
        {
            let before = &previous.nodes[*peer];
            if !node.container
                && !before.container
                && node.label == before.label
                && node.shape == before.shape
                && before.visible
            {
                moved.push(Anchor {
                    old: *peer,
                    current: slot,
                });
            }
        }
    }
    if !leaves.is_empty() {
        leaves
    } else if !moved.is_empty() {
        moved
    } else {
        containers
    }
}

fn align_board(
    previous: &Board<'_>,
    current: &Board<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(bool, Option<BoardPatch>), Error> {
    let anchors = board_anchors(previous, current);
    if anchors.is_empty() {
        return Ok((false, None));
    }
    let offsets: Vec<_> = anchors
        .iter()
        .map(|anchor| {
            offset(
                previous.nodes[anchor.old].body,
                current.nodes[anchor.current].body,
            )
        })
        .collect();
    let shift = OffsetBounds::new(current).select(&offsets);
    check(cancellation)?;
    let translation = shift.x != 0.0 || shift.y != 0.0;
    let patch = translation.then(|| BoardPatch::translate(current, shift));
    let aligned = translation || offsets.iter().any(|point| point.x == 0.0 && point.y == 0.0);

    if current.groups_supported && previous.groups_supported && cancellation.reason().is_none() {
        let mut staged;
        let shifted = if translation {
            staged = current.clone();
            for node in &mut staged.nodes {
                node.body = translated(node.body, shift);
            }
            for edge in &mut staged.edges {
                for point in &mut edge.path {
                    point.x += shift.x;
                    point.y += shift.y;
                }
            }
            &staged
        } else {
            current
        };
        if let Some(improved) = groups::improve(previous, shifted, &anchors, cancellation) {
            return Ok((true, Some(improved)));
        }
    }
    check(cancellation)?;
    Ok((aligned, patch))
}

fn translated([x, y, width, height]: [f64; 4], shift: Point) -> [f64; 4] {
    [x + shift.x, y + shift.y, width, height]
}

struct BoardPatch {
    bodies: Vec<[f64; 4]>,
    routes: BoardRoutes,
}

enum BoardRoutes {
    Geometry(Vec<(usize, Vec<Point>)>),
    Routed(RoutePatch),
}

impl BoardPatch {
    fn translate(board: &Board<'_>, shift: Point) -> Self {
        Self {
            bodies: board
                .nodes
                .iter()
                .map(|node| translated(node.body, shift))
                .collect(),
            routes: BoardRoutes::Geometry(
                board
                    .edges
                    .iter()
                    .map(|edge| {
                        let points = edge
                            .path
                            .iter()
                            .map(|point| Point {
                                x: point.x + shift.x,
                                y: point.y + shift.y,
                            })
                            .collect();
                        (edge.handle, points)
                    })
                    .collect(),
            ),
        }
    }

    fn apply(self, graph: &mut AuthoredPositionedGraph) {
        for (object, body) in graph.objects.iter_mut().zip(self.bodies) {
            object
                .geometry
                .as_mut()
                .expect("board geometry was validated")
                .set_board_box(body);
        }
        match self.routes {
            BoardRoutes::Geometry(routes) => {
                for (handle, path) in routes {
                    graph.edges[handle].set_board_route(path);
                }
            }
            BoardRoutes::Routed(patch) => patch.apply(graph),
        }
    }
}
