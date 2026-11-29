// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/sibling_order.go.

use std::collections::{HashMap, HashSet};

use super::{GraphArena, HierarchyId};
use crate::{Error, Point, limits::Cancellation, ovg_seed::D2ShapeKind};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

#[derive(Default)]
struct AuthoredPresentation {
    nodes: HashMap<i64, NodePresentation>,
    decorated_edges: HashSet<i64>,
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NodePresentation {
    // The adapter's explicit tooltip position, top/left/near, stroke width,
    // border radius, double border, or shadow prevents a slot reassignment.
    excluded: bool,
    has_link: bool,
    has_tooltip: bool,
    z_index: i64,
}

#[derive(Eq, Hash, PartialEq)]
struct BranchKey<'a> {
    hierarchy: HierarchyId,
    container: Option<usize>,
    level: usize,
    shape: &'static str,
    size: [u64; 2],
    label_position: i8,
    connections: [Option<BranchConnection<'a>>; 2],
    has_link: bool,
    has_tooltip: bool,
    z_index: i64,
}

#[derive(Eq, Hash, PartialEq)]
struct BranchConnection<'a> {
    hub: usize,
    from_branch: bool,
    arrowheads: [&'a str; 2],
    curve: bool,
    reversed: bool,
}

#[derive(Clone, Copy)]
struct BranchSlot {
    node: usize,
    position: Point,
    position_identity: u64,
    edges: [Option<usize>; 2],
}

impl GraphArena {
    /// Reassigns equivalent branch identities to the winning drawing's
    /// existing physical slots in the measured input's declaration order.
    pub(crate) fn order_source_branch_slots(
        &mut self,
        authored: &Self,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.order_branch_slots(authored, &AuthoredPresentation::default(), cancellation)
    }

    fn order_branch_slots(
        &mut self,
        authored: &Self,
        presentation: &AuthoredPresentation,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        let mut members = HashMap::new();
        for &node in &self.view(self.root()).nodes {
            check(cancellation)?;
            if self.node_state[node].hierarchy.is_some() {
                members.insert(self.ordered_graph.nodes[node].id, node);
            }
        }
        if members.len() < 3 {
            return Ok(());
        }
        let mut reversed = HashSet::new();
        for &edge in &authored.view(authored.root()).edges {
            check(cancellation)?;
            let edge = &authored.ordered_graph.edges[edge];
            if edge.reversed_for_layout {
                reversed.insert(edge.id);
            }
        }

        let mut declared = authored.view(authored.root()).nodes.clone();
        declared.sort_unstable_by_key(|&slot| authored.ordered_graph.nodes[slot].input_index);
        let mut groups = HashMap::<_, Vec<_>>::new();
        for source in declared {
            check(cancellation)?;
            let body = &authored.ordered_graph.nodes[source];
            let Some(&node) = members.get(&body.id) else {
                continue;
            };
            let flags = presentation
                .nodes
                .get(&body.id)
                .copied()
                .unwrap_or_default();
            if !body.children.is_empty()
                || body.fixed_top_left.is_some()
                || !authored.node_state[source].nears.is_empty()
                || flags.excluded
            {
                continue;
            }
            if let Some((key, slot)) =
                self.equivalent_branch_slot(node, flags, &reversed, presentation)?
            {
                groups.entry(key).or_default().push(slot);
            }
        }

        // Keys borrow immutable arrowhead names; drop them before moving routes.
        let groups = groups.into_values().collect::<Vec<_>>();
        for peers in groups {
            check(cancellation)?;
            if peers.len() >= 2 {
                self.order_branch_group(&peers);
            }
        }
        check(cancellation)
    }

    fn equivalent_branch_slot(
        &self,
        node: usize,
        presentation: NodePresentation,
        reversed: &HashSet<i64>,
        authored: &AuthoredPresentation,
    ) -> Result<Option<(BranchKey<'_>, BranchSlot)>, Error> {
        let state = &self.node_state[node];
        let body = &self.ordered_graph.nodes[node];
        let shape = self.source_shape_kind(node);
        if !(1..=2).contains(&body.incident_edges.len())
            || state.is_container
            || matches!(shape, D2ShapeKind::Table | D2ShapeKind::Class)
            || state.sequence.is_some()
            || state.cluster.is_some()
            || state.herd.is_some()
            || state.invisible
            || body.fixed_top_left.is_some()
            || !state.nears.is_empty()
            || self.icon_position(node).is_some()
            || body.packing_decoration.is_3d
            || body.packing_decoration.is_multiple
        {
            return Ok(None);
        }
        let hierarchy = state.hierarchy.ok_or(Error::InvalidGraph)?;
        let levels = &self.hierarchy_records[hierarchy.0].levels;
        let level = |node| levels.get(&node).copied().unwrap_or(0);
        let position = state.top_left.ok_or(Error::InvalidGraph)?;
        let mut key = BranchKey {
            hierarchy,
            container: body.parent,
            level: level(node),
            shape: if state.source_shape_is_unset {
                ""
            } else {
                shape.type_name()
            },
            size: [body.width, body.height].map(equality_bits),
            label_position: 0,
            connections: [None, None],
            has_link: presentation.has_link,
            has_tooltip: presentation.has_tooltip,
            z_index: presentation.z_index,
        };
        if let Some(label) = &body.label {
            let caption = self.label_position(node).unwrap_or_default();
            if !(13..=21).contains(&caption) {
                return Ok(None);
            }
            let area = self
                .source_label_host(node)?
                .caption_box(caption, [label.width, label.height]);
            if area.x < position.x
                || area.y < position.y
                || area.right() > position.x + body.width
                || area.bottom() > position.y + body.height
            {
                return Ok(None);
            }
            key.label_position = caption;
        }
        let mut slot = BranchSlot {
            node,
            position,
            position_identity: state.position_identity,
            edges: [None; 2],
        };
        for &edge in &body.incident_edges {
            let record = &self.ordered_graph.edges[edge];
            let from_branch = record.from == node;
            let hub = if from_branch { record.to } else { record.from };
            if self.node_state[hub].hierarchy != Some(hierarchy)
                || self.branch_edge_excluded(edge, authored)
                || level(hub) == key.level
            {
                return Ok(None);
            }
            let index = usize::from(level(hub) > key.level);
            if slot.edges[index].is_some() {
                return Ok(None);
            }
            key.connections[index] = Some(BranchConnection {
                hub,
                from_branch,
                arrowheads: self.source_line_arrowheads(edge),
                curve: record.is_curve,
                reversed: reversed.contains(&record.id),
            });
            slot.edges[index] = Some(edge);
        }
        Ok(Some((key, slot)))
    }

    fn branch_edge_excluded(&self, edge: usize, authored: &AuthoredPresentation) -> bool {
        let body = &self.ordered_graph.edges[edge];
        let facts = self.sequence_edge_facts.get(&edge);
        authored.decorated_edges.contains(&body.id)
            || body.label.is_some()
            || self
                .edge_columns
                .get(&edge)
                .is_some_and(|cols| cols.iter().any(Option::is_some))
            || self.source_has_route_captions(edge)
            || facts.is_some_and(|facts| facts.invisible)
            || body.border_radius.is_some()
            || self
                .edge_route_metadata
                .get(&edge)
                .is_some_and(|meta| meta.appearance.stroke_width.is_some())
            || self
                .edge_endpoint_labels
                .get(&edge)
                .is_some_and(|labels| labels.stroke_width.is_some())
            || self
                .edge_routes
                .get(&edge)
                .is_none_or(|points| points.len() < 2)
    }

    fn order_branch_group(&mut self, peers: &[BranchSlot]) {
        let first = peers[0].position;
        let row = peers[1..].iter().all(|peer| peer.position.y == first.y);
        let column = peers[1..].iter().all(|peer| peer.position.x == first.x);
        if !row && !column {
            return;
        }
        let coordinate = |index: usize| {
            let p = peers[index].position;
            if row { p.x } else { p.y }
        };
        let mut order = (0..peers.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| {
            coordinate(a)
                .partial_cmp(&coordinate(b))
                .expect("positioned branch")
        });
        if order.iter().copied().eq(0..order.len()) {
            return;
        }

        // Take just the displaced routes before assigning any destination.
        // A shared hub has two neighbors at the same rank and cannot itself
        // be reordered, so all actively permuted groups have disjoint edges.
        let mut routes = peers
            .iter()
            .zip(&order)
            .enumerate()
            .map(|(index, (peer, &destination))| {
                if index == destination {
                    [None, None]
                } else {
                    peer.edges
                        .map(|edge| edge.and_then(|edge| self.edge_routes.remove(&edge)))
                }
            })
            .collect::<Vec<_>>();
        for (index, (peer, source)) in peers.iter().zip(order).enumerate() {
            if source == index {
                continue;
            }
            let physical = peers[source];
            let state = &mut self.node_state[peer.node];
            state.top_left = Some(physical.position);
            state.position_identity = physical.position_identity;
            for (edge, route) in peer.edges.into_iter().zip(&mut routes[source]) {
                if let Some(edge) = edge {
                    self.edge_routes
                        .insert(edge, route.take().expect("eligible branch route"));
                }
            }
        }
    }
}

fn equality_bits(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

fn check(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        return Err(Error::Cancelled);
    }
    Ok(())
}
