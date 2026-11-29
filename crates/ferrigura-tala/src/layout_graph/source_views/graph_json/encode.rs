// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/graphjson/codec.go.

use std::collections::{HashMap, HashSet};

use super::{GraphJsonError as Error, wire};
use crate::layout_graph::{
    Label,
    leaf_clusters::Arrangement,
    source_views::{
        GraphArena, SourceEdgeAbduction, SourceStyleScalar, TreeId, ViewId, source_anchor_position,
    },
};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkGuard};

const STAGE: &str = "SerializeGraph";

pub(super) fn serialize(
    source: Option<(&GraphArena, ViewId)>,
    cancellation: Option<Cancellation<'_>>,
) -> Result<wire::Graph, Error> {
    let Some(cancellation) = cancellation else {
        return Err(Error::invalid("TALA SerializeGraph requires a context"));
    };
    let Some((arena, view)) = source else {
        return Err(Error::invalid("cannot serialize a nil graph"));
    };
    arena
        .validate_source_view(view, cancellation, STAGE)
        .map_err(Error::Preflight)?;
    let mut work = WorkGuard::new(cancellation, STAGE, MAX_ENGINE_WORK_UNITS)?;
    let mut serializer = Serializer {
        arena,
        view,
        work: &mut work,
        serialized_nodes: HashSet::new(),
        edge_ids: EdgeIds::default(),
    };
    serializer.collect_edge_ids()?;
    serializer.write()
}

struct Serializer<'a, 'w, 'c> {
    arena: &'a GraphArena,
    view: ViewId,
    work: &'w mut WorkGuard<'c>,
    serialized_nodes: HashSet<usize>,
    edge_ids: EdgeIds,
}

struct EdgeIds {
    references: HashMap<usize, wire::Id>,
    used: HashSet<wire::Id>,
    next: wire::Id,
}

impl Default for EdgeIds {
    fn default() -> Self {
        Self {
            references: HashMap::new(),
            used: HashSet::new(),
            next: -1,
        }
    }
}

impl EdgeIds {
    fn assign(&mut self, edge: usize, id: wire::Id) -> wire::Id {
        *self.references.entry(edge).or_insert_with(|| {
            if id != 0 {
                return id;
            }
            loop {
                let candidate = self.next;
                self.next -= 1;
                if self.used.insert(candidate) {
                    return candidate;
                }
            }
        })
    }
}

impl<'a> Serializer<'a, '_, '_> {
    fn collect_edge_ids(&mut self) -> Result<(), Error> {
        let graph = self.arena.view(self.view);
        let containers = self.arena.containers(self.view);
        let clusters = self.arena.clusters(self.view);
        let sequences = self.arena.sequences(self.view);
        let forest = self.arena.trees(self.view);
        let mut seen = HashSet::new();
        for &edge in &graph.edges {
            self.reserve_edge(Some(edge))?;
        }
        for &node in &graph.nodes {
            self.reserve_node(Some(node), &mut seen)?;
        }
        for (&root, children) in containers {
            self.reserve_node(root, &mut seen)?;
            for &node in children {
                self.reserve_node(Some(node), &mut seen)?;
            }
        }
        for &vessel in clusters.keys() {
            let cluster = self.cluster(vessel);
            self.reserve_group(
                vessel,
                cluster.container,
                &cluster.nodes,
                &cluster.abductions,
                &mut seen,
            )?;
        }
        for &vessel in sequences.keys() {
            let sequence = self.sequence(vessel);
            self.reserve_group(
                vessel,
                sequence.container,
                &sequence.nodes,
                &sequence.abductions,
                &mut seen,
            )?;
        }
        for (&root, trees) in forest {
            self.reserve_node(root, &mut seen)?;
            let mut stack: Vec<_> = trees.iter().rev().copied().collect();
            while let Some(id) = stack.pop() {
                let tree = &self.arena.tree_records[id.0];
                self.reserve_node(Some(tree.node), &mut seen)?;
                self.reserve_edge(tree.sentinel_edge)?;
                stack.extend(tree.children.iter().rev().copied());
            }
        }
        for &edge in &graph.edges {
            self.assign_reference(Some(edge))?;
        }
        for vessel in self.sorted_keys(clusters) {
            for row in &self.cluster(vessel).abductions {
                self.assign_reference(Some(row.edge))?;
            }
        }
        for vessel in self.sorted_keys(sequences) {
            for row in &self.sequence(vessel).abductions {
                self.assign_reference(Some(row.edge))?;
            }
        }
        for root in self.tree_order() {
            let mut stack: Vec<_> = forest[&root].iter().rev().copied().collect();
            while let Some(id) = stack.pop() {
                let tree = &self.arena.tree_records[id.0];
                self.assign_reference(tree.sentinel_edge)?;
                stack.extend(tree.children.iter().rev().copied());
            }
        }
        self.work.finish()?;
        Ok(())
    }

    fn reserve_group(
        &mut self,
        vessel: usize,
        container: Option<usize>,
        members: &[usize],
        abductions: &[SourceEdgeAbduction],
        seen: &mut HashSet<usize>,
    ) -> Result<(), Error> {
        self.reserve_node(Some(vessel), seen)?;
        self.reserve_node(container, seen)?;
        for &member in members {
            self.reserve_node(Some(member), seen)?;
        }
        for row in abductions {
            self.reserve_edge(Some(row.edge))?;
        }
        Ok(())
    }

    fn reserve_node(
        &mut self,
        node: Option<usize>,
        seen: &mut HashSet<usize>,
    ) -> Result<(), Error> {
        self.work.step()?;
        if let Some(node) = node.filter(|&node| seen.insert(node)) {
            for &edge in &self.arena.ordered_graph.nodes[node].incident_edges {
                self.reserve_edge(Some(edge))?;
            }
        }
        Ok(())
    }

    fn reserve_edge(&mut self, edge: Option<usize>) -> Result<(), Error> {
        self.work.step()?;
        if let Some(edge) = edge {
            let id = self.arena.ordered_graph.edges[edge].id;
            if id != 0 {
                self.edge_ids.used.insert(id);
            }
        }
        Ok(())
    }

    fn assign_reference(&mut self, edge: Option<usize>) -> Result<(), Error> {
        self.work.step()?;
        if let Some(edge) = edge {
            self.edge_ids
                .assign(edge, self.arena.ordered_graph.edges[edge].id);
        }
        Ok(())
    }

    fn write(&mut self) -> Result<wire::Graph, Error> {
        let graph = self.arena.view(self.view);
        let mut output = wire::Graph {
            cell_size: graph.cell_size,
            crossing_cost: graph.routing_costs.crossing,
            turn_cost: graph.routing_costs.turn,
            non_center_port_cost: graph.routing_costs.non_center_port,
            is_root_hierarchy: graph.is_root_hierarchy,
            ..Default::default()
        };
        for &node in &graph.nodes {
            output.nodes.push(self.node(node)?);
            self.serialized_nodes.insert(node);
        }
        for slot in self.sorted_keys(self.arena.clusters(self.view)) {
            let cluster = self.cluster(slot);
            self.collect_members(slot, &cluster.nodes, &mut output.nodes)?;
        }
        for slot in self.sorted_keys(self.arena.sequences(self.view)) {
            let sequence = self.sequence(slot);
            self.collect_members(slot, &sequence.nodes, &mut output.nodes)?;
        }
        for &edge in &graph.edges {
            output.edges.push(self.edge(edge)?);
        }
        self.write_containers(&mut output)?;
        self.write_groups(&mut output)?;
        self.write_hubs(&mut output)?;
        self.write_forest(&mut output)?;
        self.write_hierarchies(&mut output)?;
        for slot in self.arena.unset_source_directions(self.view) {
            self.work.step()?;
            output.directions.insert(self.node_id(slot), String::new());
        }
        for (&slot, &direction) in self.arena.directions(self.view) {
            self.work.step()?;
            output.directions.insert(
                self.node_id(slot),
                wire::direction_name(Some(direction)).into(),
            );
        }
        self.work.finish()?;
        Ok(output)
    }

    fn collect_members(
        &mut self,
        vessel: usize,
        members: &[usize],
        output: &mut Vec<wire::Node>,
    ) -> Result<(), Error> {
        self.work.step()?;
        self.serialized_nodes.insert(vessel);
        for &node in members {
            self.work.step()?;
            if self.serialized_nodes.insert(node) {
                output.push(self.node(node)?);
            }
        }
        Ok(())
    }

    fn write_containers(&mut self, output: &mut wire::Graph) -> Result<(), Error> {
        let containers = self.arena.containers(self.view);
        if containers.is_empty() {
            return Ok(());
        }
        let order = self
            .arena
            .container_rdfs_order(self.view, None, || self.work.step())?;
        if containers.len() != order.len() + 1 {
            return Err(Error::invalid(format!(
                "g.Containers length ({}) does not match rdfs ordered container length ({})",
                containers.len(),
                order.len() + 1
            )));
        }
        for container in order.into_iter().map(Some).chain([None]) {
            self.work.step()?;
            let children = containers.get(&container).map_or(&[][..], Vec::as_slice);
            output.containers.insert(
                self.node_id(container),
                self.write_members(children, |this, node| {
                    let owner =
                        container.map_or_else(|| "nil".into(), |slot| this.debug_node_id(slot));
                    (
                        this.debug_node_id(node),
                        format!("a child of {owner} in g.Containers"),
                    )
                })?,
            );
        }
        Ok(())
    }

    fn write_groups(&mut self, output: &mut wire::Graph) -> Result<(), Error> {
        for vessel in self.sorted_keys(self.arena.clusters(self.view)) {
            self.work.step()?;
            let cluster = self.cluster(vessel);
            let raw = self
                .arena
                .graph_json_metadata
                .cluster_arrangements
                .get(&self.arena.clusters(self.view)[&vessel].0);
            let arrangement = |kind: Option<Arrangement>, index: usize| match kind {
                Some(Arrangement::Row) => "Row".into(),
                Some(Arrangement::Column) => "Column".into(),
                None => raw.map(|values| values[index].clone()).unwrap_or_default(),
            };
            let id = self.node_id(Some(vessel));
            output.clusters.insert(
                id,
                wire::Cluster {
                    nodes: self.write_members(&cluster.nodes, |this, node| {
                        (
                            this.debug_node_id(node),
                            format!("in cluster {} in g.Clusters", this.debug_node_id(vessel)),
                        )
                    })?,
                    arrangement: arrangement(cluster.arrangement, 0),
                    desired_arrangement: arrangement(cluster.desired_arrangement, 1),
                    container: self.node_id(cluster.container),
                    edge_abductions: self.abductions(&cluster.abductions)?,
                    padding: cluster.padding,
                    fixed_size: cluster.fixed_size,
                },
            );
            output.cluster_vessels.insert(id, self.node(vessel)?);
        }
        for vessel in self.sorted_keys(self.arena.sequences(self.view)) {
            self.work.step()?;
            let sequence = self.sequence(vessel);
            let id = self.node_id(Some(vessel));
            output.sequences.insert(
                id,
                wire::Sequence {
                    nodes: self.write_members(&sequence.nodes, |this, node| {
                        (
                            this.node_id(Some(node)).to_string(),
                            format!("in sequence {id} in g.Sequences"),
                        )
                    })?,
                    container: self.node_id(sequence.container),
                    edge_abductions: self.abductions(&sequence.abductions)?,
                },
            );
            output.sequence_vessels.insert(id, self.node(vessel)?);
        }
        Ok(())
    }

    fn debug_node_id(&self, slot: usize) -> String {
        let node = &self.arena.ordered_graph.nodes[slot];
        if !node.absolute_id.is_empty() {
            node.absolute_id.clone()
        } else {
            node.id.to_string()
        }
    }

    fn write_members(
        &mut self,
        members: &[usize],
        describe: impl Fn(&Self, usize) -> (String, String),
    ) -> Result<Vec<wire::Id>, Error> {
        let mut refs = Vec::with_capacity(members.len());
        for &node in members {
            self.work.step()?;
            if !self.serialized_nodes.contains(&node) {
                let (node, relation) = describe(self, node);
                return Err(Error::invalid(format!(
                    "error while serializing: node {node} is missing from g.Nodes but is {relation}"
                )));
            }
            refs.push(self.node_id(Some(node)));
        }
        Ok(refs)
    }

    fn write_hubs(&mut self, output: &mut wire::Graph) -> Result<(), Error> {
        let hubs = self.arena.hubs(self.view);
        for hub in self.sorted_keys(hubs) {
            self.work.step()?;
            output.hubs.insert(
                self.node_id(Some(hub)),
                self.write_members(&hubs[&hub], |this, node| {
                    (
                        this.debug_node_id(node),
                        format!("a spoke of {} in g.Hubs", this.debug_node_id(hub)),
                    )
                })?,
            );
        }
        Ok(())
    }

    fn write_forest(&mut self, output: &mut wire::Graph) -> Result<(), Error> {
        let forest = self.arena.trees(self.view);
        for sentinel in self.tree_order() {
            for &root in &forest[&sentinel] {
                self.work.step()?;
                let tree = self.tree(root)?;
                output
                    .trees
                    .entry(self.node_id(sentinel))
                    .or_default()
                    .push(tree);
            }
        }
        Ok(())
    }

    fn tree(&mut self, root: TreeId) -> Result<wire::Tree, Error> {
        struct Frame {
            id: TreeId,
            child: usize,
            children: Vec<wire::Tree>,
        }
        let frame = |id: TreeId| Frame {
            id,
            child: 0,
            children: Vec::new(),
        };
        let mut stack = vec![frame(root)];
        loop {
            let current = stack.last_mut().expect("tree traversal has a root");
            let tree = &self.arena.tree_records[current.id.0];
            if let Some(&child) = tree.children.get(current.child) {
                self.work.step()?;
                current.child += 1;
                stack.push(frame(child));
                continue;
            }
            let current = stack.pop().expect("tree traversal has a frame");
            let node = self.node(tree.node)?;
            let sentinel_edge = tree.sentinel_edge.ok_or_else(|| {
                Error::invalid("cannot serialize a tree with a nil sentinel edge")
            })?;
            let sentinel_edge = self.edge(sentinel_edge)?;
            // NewTree preserves Go's zero-value TopLeft until an orientation is assigned.
            let orientation = tree.orientation.map_or_else(
                || {
                    self.arena
                        .graph_json_metadata
                        .tree_orientations
                        .get(&current.id.0)
                        .copied()
                        .unwrap_or(0)
                },
                wire::orientation_num,
            );
            let value = wire::Tree {
                node,
                sentinel_edge,
                orientation,
                children: current.children,
            };
            if let Some(parent) = stack.last_mut() {
                parent.children.push(value);
            } else {
                return Ok(value);
            }
        }
    }

    fn write_hierarchies(&mut self, output: &mut wire::Graph) -> Result<(), Error> {
        let mut seen = HashSet::new();
        for &node in &self.arena.view(self.view).nodes {
            self.work.step()?;
            let Some(hierarchy) = self.arena.node_state[node].hierarchy else {
                continue;
            };
            if !seen.insert(hierarchy) {
                continue;
            }
            let mut record = wire::Hierarchy::default();
            for (&node, &level) in &self.arena.hierarchy_records[hierarchy.0].levels {
                self.work.step()?;
                record.levels.insert(
                    self.node_id(Some(node)),
                    self.arena
                        .graph_json_metadata
                        .hierarchy_levels
                        .get(&(hierarchy.0, node))
                        .copied()
                        .unwrap_or(level as i64),
                );
            }
            output.hierarchies.push(record);
        }
        Ok(())
    }

    fn node(&mut self, slot: usize) -> Result<wire::Node, Error> {
        let body = &self.arena.ordered_graph.nodes[slot];
        let state = &self.arena.node_state[slot];
        let extras = self.arena.graph_json_metadata.nodes.get(&slot);
        let mut nears: Vec<_> = state
            .nears
            .iter()
            .map(|&node| self.node_id(Some(node)))
            .collect();
        nears.sort_unstable();
        for _ in &nears {
            self.work.step()?;
        }
        let kind = self.arena.source_shape_kind(slot);
        Ok(wire::Node {
            id: body.id,
            d2_id: owned_id(
                &body.absolute_id,
                extras.is_some_and(|meta| meta.explicit_empty_d2_id),
            ),
            is_invisible: state.invisible,
            width: body.width,
            height: body.height,
            top_left: state.top_left.map(Into::into),
            fixed_top_left: body.fixed_top_left.map(Into::into),
            desired_width: body.desired_width,
            desired_height: body.desired_height,
            nears: Some(nears),
            font_size: state
                .font_size
                .map(i64::from)
                .or_else(|| extras.and_then(|meta| meta.raw_font_size)),
            shape_type: if state.source_shape_is_unset {
                ""
            } else {
                kind.type_name()
            }
            .into(),
            label: body.label.as_ref().map(|label| {
                wire_label(label, self.arena.label_position(slot).unwrap_or_default())
            }),
            icon: self.arena.icon_position(slot).map(|code| wire::Icon {
                position: wire::position_name(code).into(),
            }),
            num_columns: extras
                .and_then(|meta| meta.raw_columns)
                .unwrap_or(state.table_columns as i64),
            is_3d: body.packing_decoration.is_3d,
            is_multiple: body.packing_decoration.is_multiple,
            force_hierarchy: state.force_hierarchy,
            step_paint: state.step_paint.map(|paint| wire::StepPaint {
                order: paint.order,
                z_index: paint.z_index,
                opaque: paint.opaque,
            }),
        })
    }

    fn edge(&mut self, slot: usize) -> Result<wire::Edge, Error> {
        let body = &self.arena.ordered_graph.edges[slot];
        let extras = self.arena.graph_json_metadata.edges.get(&slot);
        let paint = self.arena.edge_route_metadata.get(&slot);
        let facts = self.arena.sequence_edge_facts.get(&slot);
        let mut points = Vec::new();
        if let Some(route) = self.arena.edge_routes.get(&slot) {
            for &point in route {
                self.work.step()?;
                points.push(Some(point.into()));
            }
        }
        let id = self.edge_ids.assign(slot, body.id);
        let columns = self
            .arena
            .edge_columns
            .get(&slot)
            .copied()
            .unwrap_or_default();
        let column = |index: usize| {
            columns[index]
                .map(|value| value as i64)
                .or_else(|| extras.and_then(|meta| meta.raw_columns[index]))
        };
        let endpoint = |index: usize| {
            self.arena
                .edge_endpoint_labels
                .get(&slot)
                .and_then(|labels| labels.size[index])
                .map(|[width, height]| wire::Label {
                    text: paint
                        .and_then(|meta| meta.endpoint_text[index].clone())
                        .unwrap_or_default(),
                    width,
                    height,
                    position: wire::position_name(
                        extras.map_or(0, |meta| meta.endpoint_positions[index]),
                    )
                    .into(),
                })
        };
        let heads = self
            .arena
            .edge_arrowheads
            .get(&slot)
            .cloned()
            .unwrap_or_else(|| {
                [body.source_arrow, body.target_arrow]
                    .map(|has| if has { "triangle" } else { "none" }.into())
            });
        let mut style = extras.map(|meta| meta.style.clone()).unwrap_or_default();
        if let Some(paint) = paint {
            let appearance = &paint.appearance;
            style.opacity = scalar(&appearance.opacity);
            style.stroke = scalar(&appearance.stroke);
            style.stroke_width = scalar(&appearance.stroke_width);
            style.stroke_dash = scalar(&appearance.stroke_dash);
            style.animated = scalar(&appearance.animated);
        } else if let Some(stroke) = self
            .arena
            .edge_endpoint_labels
            .get(&slot)
            .and_then(|labels| labels.stroke_width)
        {
            style.stroke_width = Some(SourceStyleScalar {
                value: stroke.to_string(),
            });
        }
        style.border_radius = scalar(&body.border_radius);
        let caption = self.arena.edge_labels.get(&slot);
        let position = caption.and_then(|label| label.anchor).map_or_else(
            || extras.map_or(0, |meta| meta.unsupported_label_position),
            source_anchor_position,
        );
        let [source_arrowhead, target_arrowhead] = heads;
        Ok(wire::Edge {
            id,
            original_id: (id != body.id).then_some(body.id),
            d2_id: owned_id(
                &body.absolute_id,
                extras.is_some_and(|meta| meta.explicit_empty_d2_id),
            ),
            from: self.node_id(Some(body.from)),
            to: self.node_id(Some(body.to)),
            is_invisible: facts.is_some_and(|value| value.invisible),
            points: Some(points),
            min_width: body.min_width as i64,
            min_height: body.min_height as i64,
            label_percentage: caption.map_or(0.0, |label| label.percentage),
            label: body.label.as_ref().map(|label| wire_label(label, position)),
            from_table_column_index: column(0),
            to_table_column_index: column(1),
            style,
            reversed_for_layout: body.reversed_for_layout,
            keep_explicit: facts.is_some_and(|value| value.keep_explicit),
            source_arrowhead,
            target_arrowhead,
            source_arrowhead_label: endpoint(0),
            target_arrowhead_label: endpoint(1),
        })
    }

    fn abductions(
        &mut self,
        records: &[SourceEdgeAbduction],
    ) -> Result<Vec<wire::Abduction>, Error> {
        let mut result = Vec::with_capacity(records.len());
        for row in records {
            self.work.step()?;
            let id = self.arena.ordered_graph.edges[row.edge].id;
            result.push(wire::Abduction {
                edge: self.edge_ids.assign(row.edge, id),
                originally_from_node: self.node_id(row.original_from),
                originally_to_node: self.node_id(row.original_to),
                current_from_node: self.node_id(row.current_from),
                current_to_node: self.node_id(row.current_to),
            });
        }
        Ok(result)
    }

    fn cluster(&self, vessel: usize) -> &'a crate::layout_graph::source_views::ClusterView {
        &self.arena.cluster_records[self.arena.clusters(self.view)[&vessel].0]
    }

    fn sequence(&self, vessel: usize) -> &'a crate::layout_graph::source_views::SequenceView {
        &self.arena.sequence_records[self.arena.sequences(self.view)[&vessel].0]
    }

    fn node_id(&self, node: Option<usize>) -> wire::Id {
        node.map_or(0, |slot| self.arena.ordered_graph.nodes[slot].id)
    }

    fn sorted_keys<V>(&self, rows: &HashMap<usize, V>) -> Vec<usize> {
        let mut keys: Vec<_> = rows.keys().copied().collect();
        keys.sort_unstable_by_key(|&slot| self.node_id(Some(slot)));
        keys
    }

    fn tree_order(&self) -> Vec<Option<usize>> {
        let mut keys: Vec<_> = self.arena.trees(self.view).keys().copied().collect();
        self.arena.sort_source_nodes_by_id(&mut keys);
        keys
    }
}

fn wire_label(label: &Label, code: i8) -> wire::Label {
    wire::Label {
        text: label.text.clone(),
        position: wire::position_name(code).into(),
        width: label.width,
        height: label.height,
    }
}

fn owned_id(id: &str, explicitly_empty: bool) -> Option<String> {
    (!id.is_empty() || explicitly_empty).then(|| id.into())
}

fn scalar(value: &Option<String>) -> Option<SourceStyleScalar> {
    value.as_ref().map(|value| SourceStyleScalar {
        value: value.clone(),
    })
}
