// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/codec.go.

use std::collections::{BTreeMap, HashMap, VecDeque};

use super::{EdgeMetadata, GraphJsonError as Error, NodeMetadata, preflight, wire};
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, GraphArena,
    HierarchyId, HierarchyView, NodeState, RoutingCosts, SequenceId, SequenceView,
    SourceEdgeAbduction, TreeId, TreeView,
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};
use crate::ovg_seed::{D2ShapeKind, flat_search::Appearance};
use crate::{
    Point,
    layout_graph::{Label, LayoutEdge, LayoutGraph, LayoutNode, Shape, leaf_clusters::Arrangement},
};

const STAGE: &str = "DeserializeGraph";

pub(super) fn deserialize(
    graph: Option<&wire::Graph>,
    destination: Option<&mut GraphArena>,
    cancellation: Option<Cancellation<'_>>,
) -> Result<(), Error> {
    let graph = graph.ok_or_else(|| Error::invalid("cannot deserialize a nil graph"))?;
    let destination =
        destination.ok_or_else(|| Error::invalid("cannot deserialize into a nil graph"))?;
    let cancellation = cancellation
        .ok_or_else(|| Error::invalid("TALA DeserializeGraph preflight requires a context"))?;
    preflight::validate(graph, cancellation)?;
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
    let decoded = Decoder::new(&mut work).decode(graph)?;
    *destination = decoded;
    Ok(())
}

struct Decoder<'w, 'c> {
    arena: GraphArena,
    nodes: HashMap<wire::Id, usize>,
    edges: HashMap<wire::Id, usize>,
    work: &'w mut WorkGuard<'c>,
}

impl<'w, 'c> Decoder<'w, 'c> {
    fn new(work: &'w mut WorkGuard<'c>) -> Self {
        Self {
            arena: GraphArena::from_layout_graph(LayoutGraph {
                direction: None,
                roots: Vec::new(),
                nodes: Vec::new(),
                edges: Vec::new(),
            }),
            nodes: HashMap::new(),
            edges: HashMap::new(),
            work,
        }
    }

    fn decode(mut self, graph: &wire::Graph) -> Result<GraphArena, Error> {
        for node in &graph.nodes {
            self.work.step()?;
            self.add_node(node, true)?;
        }
        for edge in &graph.edges {
            self.work.step()?;
            self.add_edge(edge, true)?;
        }
        self.containers(&graph.containers)?;
        self.charge_order(&graph.hubs)?;
        self.clusters(graph)?;
        self.sequences(graph)?;
        self.hubs(&graph.hubs)?;
        self.group_abductions(graph)?;
        self.trees(&graph.trees)?;
        for node in &graph.nodes {
            self.work.step()?;
            self.nears(node, self.nodes[&node.id], false)?;
        }
        self.hierarchies(&graph.hierarchies)?;
        self.directions(&graph.directions)?;
        let root = self.arena.root();
        for node in &graph.nodes {
            self.work.step()?;
            let slot = self.nodes[&node.id];
            let state = &self.arena.node_state[slot];
            let active = |vessel: Option<usize>| {
                vessel.is_some_and(|vessel| self.arena.node_state[vessel].graph.is_some())
            };
            if state
                .cluster
                .is_some_and(|id| active(self.arena.cluster_records[id.0].vessel))
                || state
                    .sequence
                    .is_some_and(|id| active(self.arena.sequence_records[id.0].vessel))
            {
                continue;
            }
            self.arena.view_mut(root).nodes.push(slot);
        }
        self.tree_index()?;
        self.work.finish()?;
        let state = self.arena.view_mut(root);
        state.cell_size = graph.cell_size;
        state.is_root_hierarchy = graph.is_root_hierarchy;
        state.routing_costs = RoutingCosts {
            crossing: graph.crossing_cost,
            turn: graph.turn_cost,
            non_center_port: graph.non_center_port_cost,
        };
        Ok(self.arena)
    }

    fn add_node(&mut self, node: &wire::Node, owned: bool) -> Result<usize, Error> {
        self.work.step()?;
        for _ in node.nears.iter().flatten() {
            self.work.step()?;
        }
        let slot = self.arena.ordered_graph.nodes.len();
        let owner = owned.then(|| self.arena.root());
        let kind = D2ShapeKind::from_type_name(&node.shape_type);
        let shape = match kind {
            Some(D2ShapeKind::Diamond) => Shape::Diamond,
            Some(D2ShapeKind::Circle) => Shape::Circle,
            Some(D2ShapeKind::Oval) => Shape::Oval,
            Some(D2ShapeKind::Cylinder) => Shape::Cylinder,
            Some(D2ShapeKind::Hexagon) => Shape::Hexagon,
            Some(D2ShapeKind::Table) => Shape::Table,
            _ => Shape::Square,
        };
        let label = self.label(node.label.as_ref())?;
        let icon = if let Some(icon) = &node.icon {
            self.work.step()?;
            Some(wire::position_code(&icon.position))
        } else {
            None
        };
        self.arena.ordered_graph.nodes.push(LayoutNode {
            id: node.id,
            input_index: slot,
            absolute_id: node.d2_id.clone().unwrap_or_default(),
            parent: None,
            children: Vec::new(),
            incident_edges: Vec::new(),
            direction: None,
            shape,
            width: node.width,
            height: node.height,
            label,
            desired_width: node.desired_width,
            desired_height: node.desired_height,
            fixed_top_left: node.fixed_top_left.map(Into::into),
            packing_decoration: crate::layout_graph::PackingDecoration {
                is_3d: node.is_3d,
                is_multiple: node.is_multiple,
                ..Default::default()
            },
        });
        let font_size = node.font_size.and_then(|font| i32::try_from(font).ok());
        let table = kind == Some(D2ShapeKind::Table);
        let columns = table
            .then_some(node.num_columns)
            .and_then(|count| usize::try_from(count).ok());
        self.arena.node_state.push(NodeState {
            graph: owner,
            top_left: node.top_left.map(Into::into),
            font_size,
            table_columns: columns.unwrap_or_default(),
            source_shape: kind,
            source_shape_is_unset: node.shape_type.is_empty() || kind.is_none(),
            invisible: node.is_invisible,
            force_hierarchy: node.force_hierarchy,
            step_paint: node.step_paint.map(|paint| {
                crate::layout_graph::source_sequences::StepPaint {
                    order: paint.order,
                    z_index: paint.z_index,
                    opaque: paint.opaque,
                }
            }),
            ..Default::default()
        });
        let label_pos = node
            .label
            .as_ref()
            .map(|label| wire::position_code(&label.position));
        self.arena.set_decoration_positions(slot, label_pos, icon);
        let metadata = NodeMetadata {
            explicit_empty_d2_id: node.d2_id.as_ref().is_some_and(String::is_empty),
            raw_font_size: node.font_size.filter(|_| font_size.is_none()),
            raw_columns: (table && columns.is_none()).then_some(node.num_columns),
        };
        if metadata.explicit_empty_d2_id
            || metadata.raw_font_size.is_some()
            || metadata.raw_columns.is_some()
        {
            self.arena.graph_json_metadata.nodes.insert(slot, metadata);
        }
        self.nodes.insert(node.id, slot);
        Ok(slot)
    }

    fn add_edge(&mut self, edge: &wire::Edge, active: bool) -> Result<usize, Error> {
        self.work.step()?;
        let from = self.node(edge.from, || {
            format!(
                "error while deserializing: edge {} has from node {} which is missing from g.Nodes",
                edge.id, edge.from
            )
        })?;
        let to = self.node(edge.to, || {
            format!(
                "error while deserializing: edge {} has to node {} which is missing from g.Nodes",
                edge.id, edge.to
            )
        })?;
        let source_cap = self.label(edge.source_arrowhead_label.as_ref())?;
        let target_cap = self.label(edge.target_arrowhead_label.as_ref())?;
        let mut points = Vec::new();
        let mut nulls = std::collections::HashSet::new();
        for (index, point) in edge.points.iter().flatten().enumerate() {
            self.work.step()?;
            if point.is_none() {
                nulls.insert(index);
            }
            points.push(point.map_or(Point { x: 0.0, y: 0.0 }, Into::into));
        }
        let label = self.label(edge.label.as_ref())?;
        let slot = self.arena.ordered_graph.edges.len();
        let present = |arrow: &str| !arrow.is_empty() && arrow != "none";
        let arrowheads = [&edge.source_arrowhead, &edge.target_arrowhead];
        let scalar = |raw: &Option<wire::Scalar>| raw.as_ref().map(|raw| raw.value.clone());
        self.arena.ordered_graph.edges.push(LayoutEdge {
            id: edge.original_id.unwrap_or(edge.id),
            absolute_id: edge.d2_id.clone().unwrap_or_default(),
            from,
            to,
            source_arrow: present(arrowheads[0]),
            target_arrow: present(arrowheads[1]),
            reversed_for_layout: edge.reversed_for_layout,
            min_width: edge.min_width as f64,
            min_height: edge.min_height as f64,
            label,
            is_curve: false,
            border_radius: scalar(&edge.style.border_radius),
        });
        if active {
            let root = self.arena.root();
            self.arena.view_mut(root).edges.push(slot);
            self.arena.ordered_graph.nodes[from]
                .incident_edges
                .push(slot);
            if from != to {
                self.arena.ordered_graph.nodes[to].incident_edges.push(slot);
            }
        }
        let metadata = EdgeRouteMetadata {
            appearance: Appearance {
                opacity: scalar(&edge.style.opacity),
                stroke: scalar(&edge.style.stroke),
                stroke_width: scalar(&edge.style.stroke_width),
                stroke_dash: scalar(&edge.style.stroke_dash),
                animated: scalar(&edge.style.animated),
            },
            endpoint_text: [
                source_cap.as_ref().map(|label| label.text.clone()),
                target_cap.as_ref().map(|label| label.text.clone()),
            ],
            label_has_fill: false,
        };
        let endpoint_labels = [source_cap.as_ref(), target_cap.as_ref()];
        self.arena.edge_endpoint_labels.insert(
            slot,
            EdgeEndpointLabels::from_authored(
                endpoint_labels.map(|label| label.map(|label| [label.width, label.height])),
                None,
                endpoint_labels.map(|label| label.map(|label| label.text.as_str())),
            ),
        );
        let label_pos = edge
            .label
            .as_ref()
            .map_or(0, |label| wire::position_code(&label.position));
        let anchor = wire::edge_anchor(label_pos);
        self.arena.edge_labels.insert(
            slot,
            EdgeLabelState {
                anchor,
                percentage: edge.label_percentage,
                fixed: false,
            },
        );
        let columns = [edge.from_table_column_index, edge.to_table_column_index];
        self.arena.edge_columns.insert(
            slot,
            columns.map(|index| index.and_then(|i| usize::try_from(i).ok())),
        );
        self.arena
            .edge_arrowheads
            .insert(slot, arrowheads.map(Clone::clone));
        self.arena.edge_route_metadata.insert(slot, metadata);
        self.arena.sequence_edge_facts.insert(
            slot,
            crate::layout_graph::source_views::SequenceEdgeFacts {
                keep_explicit: edge.keep_explicit,
                invisible: edge.is_invisible,
                table_column: columns.iter().any(Option::is_some),
                arrow_captioned: endpoint_labels.iter().any(Option::is_some),
                styled: edge.style != wire::Style::default(),
                nonstandard_arrowhead: arrowheads
                    .into_iter()
                    .any(|head| !matches!(head.as_str(), "" | "none" | "triangle")),
            },
        );
        self.arena.graph_json_metadata.edges.insert(
            slot,
            EdgeMetadata {
                explicit_empty_d2_id: edge.d2_id.as_ref().is_some_and(String::is_empty),
                style: edge.style.clone(),
                endpoint_positions: [
                    edge.source_arrowhead_label.as_ref(),
                    edge.target_arrowhead_label.as_ref(),
                ]
                .map(|label| label.map_or(0, |label| wire::position_code(&label.position))),
                unsupported_label_position: if anchor.is_some() { 0 } else { label_pos },
                raw_columns: columns.map(|i| i.filter(|&i| i < 0)),
                null_route_points: nulls,
            },
        );
        self.arena.edge_routes.insert(slot, points);
        self.edges.insert(edge.id, slot);
        Ok(slot)
    }

    fn label(&mut self, label: Option<&wire::Label>) -> Result<Option<Label>, Error> {
        let Some(label) = label else {
            return Ok(None);
        };
        self.work.step()?;
        Ok(Some(Label {
            text: label.text.clone(),
            width: label.width,
            height: label.height,
        }))
    }

    fn containers(&mut self, rows: &BTreeMap<wire::Id, Vec<wire::Id>>) -> Result<(), Error> {
        self.charge_order(rows)?;
        let root = self.arena.root();
        for (&id, references) in rows {
            self.work.step()?;
            let parent = self.maybe_node(id, || {
                format!("error while deserializing: missing container node {id}")
            })?;
            let children = self.members(references, "container", id)?;
            for &slot in &children {
                self.arena.ordered_graph.nodes[slot].parent = parent;
            }
            if let Some(parent) = parent {
                self.arena.node_state[parent].is_container = true;
                self.arena.ordered_graph.nodes[parent]
                    .children
                    .clone_from(&children);
            } else {
                self.arena.ordered_graph.roots.clone_from(&children);
            }
            self.arena.containers_mut(root).insert(parent, children);
        }
        Ok(())
    }

    fn clusters(&mut self, graph: &wire::Graph) -> Result<(), Error> {
        self.charge_order(&graph.clusters)?;
        let root = self.arena.root();
        for (&id, cluster) in &graph.clusters {
            self.work.step()?;
            let vessel = self.vessel(id, &graph.cluster_vessels, "cluster")?;
            self.arena.node_state[vessel].is_cluster_vessel = true;
            let container = self.maybe_node(cluster.container, || {
                format!(
                    "error while deserializing: cluster {id} references missing container {}",
                    cluster.container
                )
            })?;
            let nodes = self.members(&cluster.nodes, "cluster", id)?;
            let group = ClusterId(self.arena.cluster_records.len());
            let parse = |value: &str| match value {
                "Row" => Some(Arrangement::Row),
                "Column" => Some(Arrangement::Column),
                _ => None,
            };
            let arrangement = parse(&cluster.arrangement);
            let desired_arrangement = parse(&cluster.desired_arrangement);
            if arrangement.is_none() || desired_arrangement.is_none() {
                self.arena.graph_json_metadata.cluster_arrangements.insert(
                    group.0,
                    [
                        cluster.arrangement.clone(),
                        cluster.desired_arrangement.clone(),
                    ],
                );
            }
            for &node in &nodes {
                self.work.step()?;
                self.arena.node_state[node].cluster = Some(group);
            }
            self.arena.cluster_records.push(ClusterView {
                owner: Some(root),
                vessel: Some(vessel),
                container,
                nodes,
                abductions: Vec::new(),
                arrangement,
                desired_arrangement,
                padding: cluster.padding,
                fixed_size: cluster.fixed_size,
            });
            self.arena.clusters_mut(root).insert(vessel, group);
        }
        Ok(())
    }

    fn sequences(&mut self, graph: &wire::Graph) -> Result<(), Error> {
        self.charge_order(&graph.sequences)?;
        let root = self.arena.root();
        for (&id, sequence) in &graph.sequences {
            self.work.step()?;
            let vessel = self.vessel(id, &graph.sequence_vessels, "sequence")?;
            if sequence.nodes.len() < 2 {
                return Err(Error::invalid(format!(
                    "error while deserializing: sequence {id} has {} steps; want at least 2",
                    sequence.nodes.len()
                )));
            }
            let container = self.maybe_node(sequence.container, || {
                format!(
                    "error while deserializing: sequence {id} references missing container {}",
                    sequence.container
                )
            })?;
            let nodes = self.members(&sequence.nodes, "sequence", id)?;
            let group = SequenceId(self.arena.sequence_records.len());
            for &node in &nodes {
                self.work.step()?;
                self.arena.node_state[node].sequence = Some(group);
            }
            self.arena.sequence_records.push(SequenceView {
                owner: Some(root),
                vessel: Some(vessel),
                container,
                nodes,
                abductions: Vec::new(),
            });
            self.arena.sequences_mut(root).insert(vessel, group);
        }
        Ok(())
    }

    fn vessel(
        &mut self,
        id: wire::Id,
        rows: &BTreeMap<wire::Id, wire::Node>,
        kind: &str,
    ) -> Result<usize, Error> {
        if let Some(&slot) = self.nodes.get(&id) {
            return Ok(slot);
        }
        let record = rows.get(&id).ok_or_else(|| {
            Error::invalid(format!(
                "error while deserializing: {kind} {id} has no node or serialized vessel"
            ))
        })?;
        if record.id != id {
            return Err(Error::invalid(format!(
                "error while deserializing: {kind} vessel key {id} does not match node ID {}",
                record.id
            )));
        }
        self.add_node(record, false)
    }

    fn hubs(&mut self, rows: &BTreeMap<wire::Id, Vec<wire::Id>>) -> Result<(), Error> {
        let root = self.arena.root();
        let hubs = self.arena.view(root).entities.hubs;
        for (&id, references) in rows {
            self.work.step()?;
            let slot = self.node(id, || {
                format!("error while deserializing: hub {id} is missing from g.Nodes")
            })?;
            let spokes = self.members(references, "hub", id)?;
            self.arena.tables.hubs.get_mut(hubs).insert(slot, spokes);
        }
        Ok(())
    }

    fn group_abductions(&mut self, graph: &wire::Graph) -> Result<(), Error> {
        let root = self.arena.root();
        for (&id, cluster) in &graph.clusters {
            self.work.step()?;
            let vessel = self.nodes[&id];
            let slot = self.arena.clusters(root)[&vessel].0;
            self.arena.cluster_records[slot].abductions =
                self.abductions(&cluster.edge_abductions, "cluster", id)?;
        }
        for (&id, sequence) in &graph.sequences {
            self.work.step()?;
            let vessel = self.nodes[&id];
            let slot = self.arena.sequences(root)[&vessel].0;
            self.arena.sequence_records[slot].abductions =
                self.abductions(&sequence.edge_abductions, "sequence", id)?;
        }
        Ok(())
    }

    fn abductions(
        &mut self,
        records: &[wire::Abduction],
        kind: &str,
        id: wire::Id,
    ) -> Result<Vec<SourceEdgeAbduction>, Error> {
        let mut links = Vec::new();
        for link in records {
            self.work.step()?;
            let edge = self.edges.get(&link.edge).copied().ok_or_else(|| {
                Error::invalid(format!(
                    "couldn't find edge abduction edge {} for {kind} {id}",
                    link.edge
                ))
            })?;
            let find = |value, field| {
                self.maybe_node(value, || {
                    format!("couldn't find edge abduction {field} {value} for {kind} {id}")
                })
            };
            links.push(SourceEdgeAbduction {
                edge,
                original_from: find(link.originally_from_node, "OriginallyFrom")?,
                original_to: find(link.originally_to_node, "OriginallyTo")?,
                current_from: find(link.current_from_node, "CurrentFrom")?,
                current_to: find(link.current_to_node, "CurrentTo")?,
            });
        }
        Ok(links)
    }

    fn trees(&mut self, rows: &BTreeMap<wire::Id, Vec<wire::Tree>>) -> Result<(), Error> {
        let root = self.arena.root();
        for (&id, roots) in rows {
            self.work.step()?;
            let sentinel = self.maybe_node(id, || {
                format!("error while deserializing: tree references missing root sentinel {id}")
            })?;
            for tree in roots {
                let tree_id = self.add_tree_node(tree, None)?;
                self.arena
                    .trees_mut(root)
                    .entry(sentinel)
                    .or_default()
                    .push(tree_id);
                let mut stack = vec![(tree, tree_id, 0)];
                while let Some((tree, id, next)) = stack.last_mut() {
                    if let Some(child) = tree.children.get(*next) {
                        *next += 1;
                        let child_id = self.add_tree_node(child, Some(*id))?;
                        self.arena.tree_records[id.0].children.push(child_id);
                        stack.push((child, child_id, 0));
                    } else {
                        stack.pop();
                    }
                }
            }
        }
        Ok(())
    }

    fn add_tree_node(
        &mut self,
        tree: &wire::Tree,
        parent: Option<TreeId>,
    ) -> Result<TreeId, Error> {
        self.work.step()?;
        let node = if let Some(&slot) = self.nodes.get(&tree.node.id) {
            slot
        } else {
            let slot = self.add_node(&tree.node, true)?;
            // Go resolves a detached tree node's near references before publishing its ID.
            self.nodes.remove(&tree.node.id);
            self.nears(&tree.node, slot, true)?;
            self.nodes.insert(tree.node.id, slot);
            slot
        };
        let edge = if let Some(&slot) = self.edges.get(&tree.sentinel_edge.id) {
            slot
        } else {
            self.add_edge(&tree.sentinel_edge, false)?
        };
        let id = TreeId(self.arena.tree_records.len());
        let orientation = wire::orientation(tree.orientation);
        if orientation.is_none() {
            self.arena
                .graph_json_metadata
                .tree_orientations
                .insert(id.0, tree.orientation);
        }
        self.arena.tree_records.push(TreeView {
            node,
            parent,
            children: Vec::new(),
            sentinel_edge: Some(edge),
            orientation,
        });
        Ok(id)
    }

    fn tree_index(&mut self) -> Result<(), Error> {
        let root = self.arena.root();
        let rows = self.arena.trees(root);
        let mut order = Vec::new();
        for &sentinel in rows.keys() {
            self.work.step()?;
            order.push(sentinel);
        }
        order.sort_unstable_by_key(|slot| {
            slot.map_or(0, |slot| self.arena.ordered_graph.nodes[slot].id)
        });
        self.work.finish()?;
        let mut index = HashMap::new();
        for sentinel in order {
            self.work.step()?;
            for &tree in &rows[&sentinel] {
                let mut queue = VecDeque::from([tree]);
                while let Some(id) = queue.pop_front() {
                    self.work.step()?;
                    let tree = &self.arena.tree_records[id.0];
                    index.insert(tree.node, id);
                    for &child in &tree.children {
                        self.work.step()?;
                        queue.push_back(child);
                    }
                }
            }
        }
        self.work.finish()?;
        self.arena.replace_node_to_tree(root, index);
        Ok(())
    }

    fn nears(&mut self, row: &wire::Node, slot: usize, detached: bool) -> Result<(), Error> {
        for &id in row.nears.iter().flatten() {
            self.work.step()?;
            let target = self.node(id, || {
                if detached {
                    format!("could not find tree node near of ID: {id}")
                } else {
                    format!("could not find node {} near node {id}", row.id)
                }
            })?;
            if slot != target {
                self.arena.node_state[slot].nears.insert(target);
                self.arena.node_state[target].nears.insert(slot);
            }
        }
        Ok(())
    }

    fn hierarchies(&mut self, rows: &[wire::Hierarchy]) -> Result<(), Error> {
        for row in rows {
            self.work.step()?;
            let id = HierarchyId(self.arena.hierarchy_records.len());
            let mut levels = HashMap::new();
            for (&node, &level) in &row.levels {
                self.work.step()?;
                let slot = self.node(node, || {
                    format!("error while deserializing: hierarchy references missing node {node}")
                })?;
                if level < 0 {
                    self.arena
                        .graph_json_metadata
                        .hierarchy_levels
                        .insert((id.0, slot), level);
                }
                levels.insert(slot, usize::try_from(level).unwrap_or_default());
                self.arena.node_state[slot].hierarchy = Some(id);
            }
            self.arena.hierarchy_records.push(HierarchyView {
                levels,
                level_count: 0,
            });
        }
        Ok(())
    }

    fn directions(&mut self, rows: &BTreeMap<wire::Id, String>) -> Result<(), Error> {
        let root = self.arena.root();
        for (&id, name) in rows {
            self.work.step()?;
            let slot = self.maybe_node(id, || {
                format!("error while deserializing: direction references missing container {id}")
            })?;
            if let Some(direction) = wire::direction(name) {
                self.arena.directions_mut(root).insert(slot, direction);
            } else {
                self.arena
                    .graph_json_metadata
                    .direction_entries
                    .entry(root)
                    .or_default()
                    .insert(slot);
            }
        }
        Ok(())
    }

    fn members(
        &mut self,
        references: &[wire::Id],
        kind: &str,
        owner: wire::Id,
    ) -> Result<Vec<usize>, Error> {
        let mut rows = Vec::new();
        for &id in references {
            self.work.step()?;
            rows.push(self.node(id, || format!("error while deserializing: {kind} {owner} has node {id} which is missing from g.Nodes"))?);
        }
        Ok(rows)
    }

    fn charge_order<T>(&mut self, rows: &BTreeMap<wire::Id, T>) -> Result<(), Error> {
        for _ in rows {
            self.work.step()?;
        }
        Ok(())
    }

    fn node(&self, id: wire::Id, error: impl FnOnce() -> String) -> Result<usize, Error> {
        self.nodes
            .get(&id)
            .copied()
            .ok_or_else(|| Error::invalid(error()))
    }

    fn maybe_node(
        &self,
        id: wire::Id,
        error: impl FnOnce() -> String,
    ) -> Result<Option<usize>, Error> {
        if id == 0 {
            Ok(None)
        } else {
            self.node(id, error).map(Some)
        }
    }
}
