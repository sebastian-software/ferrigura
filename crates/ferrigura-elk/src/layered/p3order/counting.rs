//! Ported from ELK (Eclipse Layout Kernel), commit 9bc93474e, Copyright (c) Kiel University and others.
//! SPDX-License-Identifier: EPL-2.0
//! Source: plugins/org.eclipse.elk.alg.layered/src/org/eclipse/elk/alg/layered/p3order/counting/AllCrossingsCounter.java
//!   with CrossingsCounter.java and BinaryIndexedTree.java
//!
//! Counts all crossings of a layer order. Between-layer crossings are counted as in-layer crossings
//! of the folded layers, with a binary indexed tree over the port positions. Where a port has
//! several edges, the hyperedge counter takes over (see `hyperedge`). In a layer with north/south
//! port dummies, the implicit edges between the dummies and their nodes' ports are counted too
//! (`countNorthSouthPortCrossingsInLayer`). A graph whose edges all run from an eastern to a western
//! port of the next layer has none of the in-layer crossings, and is counted by `facing`.
//!
//! The queries of `CrossingsCounter` that only the greedy switch asks (`switchNodes`, `switchPorts`,
//! `countCrossingsBetweenPortsInBothOrders`, `countInLayerCrossingsBetweenNodesInBothOrders` and the
//! two initializations they need) are `CrossingsCounter` below. Its port positions are the caller's
//! array, because two counters of the greedy switch share one.

mod facing;
mod hyperedge;

use std::collections::BTreeMap;

use crate::core::data::enums::{NodeType, PortSide};
use crate::java::sort;
use crate::layered::LayoutError;
use crate::layered::p3order::{Layout, Net, in_north_south_east_west_order};

/// `BinaryIndexedTree`: a sorted multiset of indices below `max_num`, with ranks. Adding, removing
/// the entries of one index and ranking are logarithmic.
struct BinaryIndexedTree {
    binary_sums: Vec<i32>,
    nums_per_index: Vec<i32>,
    size: i32,
}

impl BinaryIndexedTree {
    fn new(max_num: usize) -> Self {
        BinaryIndexedTree {
            binary_sums: vec![0; max_num + 1],
            nums_per_index: vec![0; max_num],
            size: 0,
        }
    }

    /// Increments the entries at `index`.
    fn add(&mut self, index: usize) {
        self.size += 1;
        self.nums_per_index[index] += 1;
        let mut i = index + 1;
        while i < self.binary_sums.len() {
            self.binary_sums[i] += 1;
            i += i & i.wrapping_neg();
        }
    }

    /// The number of entries before `index`.
    fn rank(&self, index: usize) -> i32 {
        let mut i = index;
        let mut sum = 0;
        while i > 0 {
            sum += self.binary_sums[i];
            i -= i & i.wrapping_neg();
        }
        sum
    }

    fn size(&self) -> i32 {
        self.size
    }

    /// `maxNum`: the indices below it can hold entries.
    fn max_num(&self) -> usize {
        self.nums_per_index.len()
    }

    /// `clear`: no entries, the same `maxNum`.
    fn clear(&mut self) {
        self.binary_sums.fill(0);
        self.nums_per_index.fill(0);
        self.size = 0;
    }

    /// Resizes and clears the tree for `max_num` entries, reusing its backing buffers.
    fn reset(&mut self, max_num: usize) {
        self.binary_sums.clear();
        self.binary_sums.resize(max_num + 1, 0);
        self.nums_per_index.clear();
        self.nums_per_index.resize(max_num, 0);
        self.size = 0;
    }

    /// Removes all entries at `index`.
    fn remove_all(&mut self, index: usize) {
        let entries = self.nums_per_index[index];
        if entries == 0 {
            return;
        }
        self.nums_per_index[index] = 0;
        self.size -= entries;
        let mut i = index + 1;
        while i < self.binary_sums.len() {
            self.binary_sums[i] -= entries;
            i += i & i.wrapping_neg();
        }
    }
}

/// `AllCrossingsCounter` with the `CrossingsCounter` and the hyperedge counter it uses.
pub(super) struct AllCrossingsCounter {
    /// `hasHyperEdgesEastOfIndex`: a layer whose gap to the next one has a port with several edges.
    has_hyperedges_east_of_index: Vec<bool>,
    /// `hasNorthSouthPorts`: a layer with a north/south port dummy.
    has_north_south_ports: Vec<bool>,
    /// Whether [`facing`] counts the crossings between the layers.
    is_facing: bool,
    facing_scratch: facing::Scratch,
    /// `portPositions`, indexed by port. It is shared by the between-layer and the hyperedge counting,
    /// and keeps its values between the calls, as the Java array does.
    port_positions: Vec<usize>,
    /// The tree of the current count.
    index_tree: BinaryIndexedTree,
    /// `ends`: the end positions to add to the tree once a port is counted.
    ends: Vec<usize>,
    /// Reusable scratch buffer for the ports of one layer pair or side count.
    ports: Vec<usize>,
    /// Reusable scratch stack for north/south port counting.
    ns_stack: Vec<usize>,
    /// Reusable scratch buffer for north/south target ports and degrees.
    targets_and_degrees: Vec<(usize, usize)>,
}

impl AllCrossingsCounter {
    /// `initAtPortLevel`: the hyperedge flags of the initial order.
    pub(super) fn new(net: &Net, layout: &Layout) -> Self {
        let mut has_hyperedges_east_of_index = vec![false; layout.order.len()];
        let mut has_north_south_ports = vec![false; layout.order.len()];
        for (layer, nodes) in layout.order.iter().enumerate() {
            for &node in nodes {
                has_north_south_ports[layer] |= net.node_type(node) == NodeType::NORTH_SOUTH_PORT;
                for &port in &layout.node_ports[node] {
                    if net.degree(port) > 1 {
                        if net.side(port) == PortSide::EAST {
                            has_hyperedges_east_of_index[layer] = true;
                        } else if net.side(port) == PortSide::WEST && layer > 0 {
                            has_hyperedges_east_of_index[layer - 1] = true;
                        }
                    }
                }
            }
        }
        let is_facing = !has_north_south_ports.contains(&true) && facing::applies(net, layout);
        AllCrossingsCounter {
            is_facing,
            facing_scratch: facing::Scratch::default(),
            has_hyperedges_east_of_index,
            has_north_south_ports,
            port_positions: vec![0; net.graph().ports.len()],
            index_tree: BinaryIndexedTree::new(0),
            ends: Vec::new(),
            ports: Vec::new(),
            ns_stack: Vec::new(),
            targets_and_degrees: Vec::new(),
        }
    }

    /// `countAllCrossings`: the in-layer crossings at the outer sides, and the crossings between
    /// each pair of layers.
    pub(super) fn count_all(&mut self, net: &Net, layout: &Layout) -> i32 {
        let order = &layout.order;
        let Some(last) = order.len().checked_sub(1) else {
            return 0;
        };
        if self.is_facing {
            return self.count_all_facing(net, layout);
        }
        let mut crossings = self.in_layer_on_side(net, layout, &order[0], PortSide::WEST);
        crossings += self.in_layer_on_side(net, layout, &order[last], PortSide::EAST);
        for index in 0..order.len() {
            crossings += self.count_crossings_at(net, layout, index);
        }
        crossings
    }

    /// `countAllCrossings` for a graph `facing` counts.
    fn count_all_facing(&mut self, net: &Net, layout: &Layout) -> i32 {
        let mut crossings = 0;
        for (index, layers) in layout.order.windows(2).enumerate() {
            let (left, right) = (&layers[0], &layers[1]);
            let positions = &mut self.port_positions;
            let tree = &mut self.index_tree;
            crossings += if self.has_hyperedges_east_of_index[index] {
                let scratch = &mut self.facing_scratch;
                facing::count_hyperedges(net, layout, positions, tree, scratch, left, right)
            } else {
                facing::count_edges(net, layout, positions, tree, left, right)
            };
        }
        crossings
    }

    /// `countCrossingsAt`: the crossings between the layer and the next, and the north/south
    /// crossings in the layer.
    fn count_crossings_at(&mut self, net: &Net, layout: &Layout, index: usize) -> i32 {
        let order = &layout.order;
        let left = &order[index];
        let mut total = 0;
        if index + 1 < order.len() {
            let right = &order[index + 1];
            if self.has_hyperedges_east_of_index[index] {
                total =
                    hyperedge::count_crossings(net, layout, &mut self.port_positions, left, right);
                total += self.in_layer_on_side(net, layout, left, PortSide::EAST);
                total += self.in_layer_on_side(net, layout, right, PortSide::WEST);
            } else {
                total = self.between_layers(net, layout, left, right);
            }
        }
        if self.has_north_south_ports[index] {
            total += self.north_south_port_crossings_in_layer(net, layout, left);
        }
        total
    }

    /// `countNorthSouthPortCrossingsInLayer`.
    fn north_south_port_crossings_in_layer(
        &mut self,
        net: &Net,
        layout: &Layout,
        layer: &[usize],
    ) -> i32 {
        self.init_positions_for_north_south_counting(net, layout, layer);
        self.index_tree.reset(self.ports.len());
        self.count_north_south_crossings_on_ports(net, layout)
    }

    /// `countNorthSouthCrossingsOnPorts`: the north/south ports have no edges of their own at this
    /// point, so each port's ends are the ports of its dummy (for a node's port), the other port of a
    /// long edge dummy, or the port a dummy's port stands for, each weighted by its degree.
    fn count_north_south_crossings_on_ports(&mut self, net: &Net, layout: &Layout) -> i32 {
        let mut crossings = 0;
        for port_index in 0..self.ports.len() {
            let port = self.ports[port_index];
            let position = self.port_positions[port];
            self.index_tree.remove_all(position);
            self.targets_and_degrees.clear();
            let node = net.node_of(port);
            match net.node_type(node) {
                NodeType::NORMAL => {
                    // Only ports with a dummy are indexed for a normal node.
                    if let Some(dummy) = net.graph().ports[port].north_south_dummy {
                        for &dummy_port in &layout.node_ports[dummy] {
                            self.targets_and_degrees
                                .push((dummy_port, net.degree(dummy_port)));
                        }
                    }
                }
                NodeType::LONG_EDGE => {
                    if let Some(&other) = layout.node_ports[node]
                        .iter()
                        .find(|&&candidate| candidate != port)
                    {
                        self.targets_and_degrees.push((other, net.degree(other)));
                    }
                }
                NodeType::NORTH_SOUTH_PORT => {
                    if let Some(origin) = net.graph().ports[port].origin_port {
                        self.targets_and_degrees.push((origin, net.degree(port)));
                    }
                }
                _ => {}
            }
            for &(target, degree) in &self.targets_and_degrees {
                let end = self.port_positions[target];
                if end > position {
                    crossings += self.index_tree.rank(end) * degree as i32;
                    self.ends.push(end);
                }
            }
            while let Some(end) = self.ends.pop() {
                self.index_tree.add(end);
            }
        }
        crossings
    }

    /// `initPositionsForNorthSouthCounting`: the ports of the layer top to bottom, as the implicit
    /// edges meet them. A normal node's northern ports come first, then the eastern ports of the
    /// dummies above it (from a stack, the nearest first), then its southern ports; the eastern ports
    /// of the dummies below it wait on the stack until the layout unit changes.
    fn init_positions_for_north_south_counting(
        &mut self,
        net: &Net,
        layout: &Layout,
        nodes: &[usize],
    ) {
        self.ports.clear();
        self.ns_stack.clear();
        let mut last_layout_unit: Option<usize> = None;
        let mut index = 0;
        for &current in nodes {
            if is_layout_unit_changed(net, last_layout_unit, current) {
                index = self.empty_stack(net, layout, index);
            }
            if let Some(unit) = net.graph().nodes[current].in_layer_layout_unit {
                last_layout_unit = Some(unit);
            }
            match net.node_type(current) {
                NodeType::NORMAL => {
                    for port in north_south_ports_with_incident_edges(
                        net,
                        &layout.node_ports[current],
                        PortSide::NORTH,
                    ) {
                        self.port_positions[port] = index;
                        index += 1;
                        self.ports.push(port);
                    }
                    index = self.empty_stack(net, layout, index);
                    for port in north_south_ports_with_incident_edges(
                        net,
                        &layout.node_ports[current],
                        PortSide::SOUTH,
                    ) {
                        self.port_positions[port] = index;
                        index += 1;
                        self.ports.push(port);
                    }
                }
                NodeType::NORTH_SOUTH_PORT => {
                    let current_ports = &layout.node_ports[current];
                    if let Some(&port) = current_ports
                        .iter()
                        .find(|&&port| net.side(port) == NORTH_SOUTH_INDEXING_SIDE)
                    {
                        self.port_positions[port] = index;
                        index += 1;
                        self.ports.push(port);
                    }
                    if current_ports
                        .iter()
                        .any(|&port| net.side(port) == NORTH_SOUTH_STACK_SIDE)
                    {
                        self.ns_stack.push(current);
                    }
                }
                NodeType::LONG_EDGE => {
                    for &port in &layout.node_ports[current] {
                        if net.side(port) == PortSide::WEST {
                            self.port_positions[port] = index;
                            index += 1;
                            self.ports.push(port);
                        }
                    }
                    for &port in &layout.node_ports[current] {
                        if net.side(port) == PortSide::EAST {
                            self.ns_stack.push(current);
                        }
                    }
                }
                _ => {}
            }
        }
        // The southern dummies left on the stack.
        self.empty_stack(net, layout, index);
    }

    /// `emptyStack`: the first eastern port of each node on the stack, the last pushed first.
    fn empty_stack(&mut self, net: &Net, layout: &Layout, start_index: usize) -> usize {
        let mut index = start_index;
        while let Some(dummy) = self.ns_stack.pop() {
            if let Some(&port) = layout.node_ports[dummy]
                .iter()
                .find(|&&port| net.side(port) == NORTH_SOUTH_STACK_SIDE)
            {
                self.port_positions[port] = index;
                index += 1;
                self.ports.push(port);
            }
        }
        index
    }

    /// `countCrossingsBetweenLayers`: the ports on the east of the left layer and the west of the right
    /// one, numbered counter-clockwise.
    fn between_layers(
        &mut self,
        net: &Net,
        layout: &Layout,
        left: &[usize],
        right: &[usize],
    ) -> i32 {
        self.ports.clear();
        self.init_positions(net, layout, left, PortSide::EAST, true);
        self.init_positions(net, layout, right, PortSide::WEST, false);
        self.index_tree.reset(self.ports.len());
        self.count_on_ports(net)
    }

    /// `countInLayerCrossingsOnSide`: the in-layer crossings of the ports on one side of a layer.
    fn in_layer_on_side(
        &mut self,
        net: &Net,
        layout: &Layout,
        nodes: &[usize],
        side: PortSide,
    ) -> i32 {
        self.ports.clear();
        self.init_positions(net, layout, nodes, side, true);
        self.index_tree.reset(self.ports.len());
        self.count_in_layer_on_ports(net)
    }

    /// `countCrossingsOnPorts`: the crossings of the edges of each port with the edges that end
    /// before them, port by port.
    fn count_on_ports(&mut self, net: &Net) -> i32 {
        let mut crossings = 0;
        for port_index in 0..self.ports.len() {
            let port = self.ports[port_index];
            let position = self.port_positions[port];
            self.index_tree.remove_all(position);
            for edge in net.connected_edges(port) {
                let end = self.port_positions[net.other_end(edge, port)];
                if end > position {
                    crossings += self.index_tree.rank(end);
                    self.ends.push(end);
                }
            }
            while let Some(end) = self.ends.pop() {
                self.index_tree.add(end);
            }
        }
        crossings
    }

    /// `countInLayerCrossingsOnPorts`: as `count_on_ports`, for the in-layer edges; each edge that
    /// leaves the layer counts the entries already in the tree.
    fn count_in_layer_on_ports(&mut self, net: &Net) -> i32 {
        let mut crossings = 0;
        for port_index in 0..self.ports.len() {
            let port = self.ports[port_index];
            let position = self.port_positions[port];
            self.index_tree.remove_all(position);
            let mut between_layer_edges = 0;
            for edge in net.connected_edges(port) {
                if net.is_in_layer(edge) {
                    let end = self.port_positions[net.other_end(edge, port)];
                    if end > position {
                        crossings += self.index_tree.rank(end);
                        self.ends.push(end);
                    }
                } else {
                    between_layer_edges += 1;
                }
            }
            crossings += self.index_tree.size() * between_layer_edges;
            while let Some(end) = self.ends.pop() {
                self.index_tree.add(end);
            }
        }
        crossings
    }

    /// `initPositions`: numbers the ports of the nodes on `side`, node by node, from the top (or the
    /// bottom), and appends them to `self.ports`.
    fn init_positions(
        &mut self,
        net: &Net,
        layout: &Layout,
        nodes: &[usize],
        side: PortSide,
        top_down: bool,
    ) {
        let mut num_ports = self.ports.len();
        let count = nodes.len();
        // `getPorts(node, side, topDown)`: east ports are read in list order when top-down and
        // reversed otherwise; the other sides the other way round. That is a reversal exactly when
        // the side being east differs from the reading being top-down.
        let reverse = (side == PortSide::EAST) != top_down;
        for step in 0..count {
            let node = if top_down {
                nodes[step]
            } else {
                nodes[count - 1 - step]
            };
            let node_ports = &layout.node_ports[node];
            if reverse {
                for port in net.side_ports(node_ports, side).rev() {
                    self.port_positions[port] = num_ports;
                    num_ports += 1;
                    self.ports.push(port);
                }
            } else {
                for port in net.side_ports(node_ports, side) {
                    self.port_positions[port] = num_ports;
                    num_ports += 1;
                    self.ports.push(port);
                }
            }
        }
    }
}

/// `INDEXING_SIDE` of the north/south counting: a dummy's western port is indexed where the dummy is.
const NORTH_SOUTH_INDEXING_SIDE: PortSide = PortSide::WEST;

/// `STACK_SIDE` of the north/south counting: a dummy's eastern port waits on the stack.
const NORTH_SOUTH_STACK_SIDE: PortSide = PortSide::EAST;

/// `getNorthSouthPortsWithIncidentEdges`: the ports on `side` that have a north/south port dummy.
fn north_south_ports_with_incident_edges<'b>(
    net: &'b Net<'_>,
    ports: &'b [usize],
    side: PortSide,
) -> impl Iterator<Item = usize> + 'b {
    ports.iter().copied().filter(move |&port| {
        net.side(port) == side && net.graph().ports[port].north_south_dummy.is_some()
    })
}

/// `isLayoutUnitChanged`: the node belongs to a layout unit other than the last one, and is not the
/// last unit's node itself.
fn is_layout_unit_changed(net: &Net, last_unit: Option<usize>, node: usize) -> bool {
    let Some(last_unit) = last_unit else {
        return false;
    };
    if last_unit == node {
        return false;
    }
    net.graph().nodes[node]
        .in_layer_layout_unit
        .is_some_and(|unit| unit != last_unit)
}

/// A position the tree has no entry for. The Java reads past its arrays there; it can only happen
/// for an edge between port sides that do not face each other, whose other end was numbered by
/// another count or not at all.
fn position_out_of_range() -> LayoutError {
    LayoutError::Unsupported(
        "a port position outside the ports the greedy switch counts on (an edge between port \
         sides that do not face each other)"
            .to_string(),
    )
}

/// `CrossingsCounter` for the queries of the greedy switch and its port distributor. The port
/// positions are `int`s in an array the caller owns and passes to each call: the two in-layer
/// counters of a switch decider share one, and it keeps its values between the calls.
pub(super) struct CrossingsCounter {
    /// `indexTree`, made by the last initialization.
    index_tree: BinaryIndexedTree,
    /// `ends`: the end positions to add to the tree once a port is counted.
    ends: Vec<i32>,
    /// `nodeCardinalities`, indexed by node: the number of ports each node of the last in-layer
    /// initialization has on its side.
    node_cardinalities: Vec<i32>,
}

impl CrossingsCounter {
    /// `new CrossingsCounter(portPositions)`. The tree comes with the first initialization.
    pub(super) fn new(net: &Net) -> Self {
        CrossingsCounter {
            index_tree: BinaryIndexedTree::new(0),
            ends: Vec::new(),
            node_cardinalities: vec![0; net.graph().nodes.len()],
        }
    }

    /// `initForCountingBetween`: the east ports of the left layer top-down, then the west ports of
    /// the right layer bottom-up, as for the between-layer count.
    pub(super) fn init_for_counting_between(
        &mut self,
        net: &Net,
        layout: &Layout,
        left: &[usize],
        right: &[usize],
        positions: &mut [i32],
    ) {
        let count = init_positions(net, layout, left, PortSide::EAST, true, 0, positions, None);
        let total = init_positions(
            net,
            layout,
            right,
            PortSide::WEST,
            false,
            count,
            positions,
            None,
        );
        self.index_tree.reset(total as usize);
    }

    /// `initPortPositionsForInLayerCrossings`: the ports of one side of a layer, top-down, with the
    /// number of them on each node.
    pub(super) fn init_port_positions_for_in_layer_crossings(
        &mut self,
        net: &Net,
        layout: &Layout,
        nodes: &[usize],
        side: PortSide,
        positions: &mut [i32],
    ) {
        let total = init_positions(
            net,
            layout,
            nodes,
            side,
            true,
            0,
            positions,
            Some(&mut self.node_cardinalities),
        );
        self.index_tree.reset(total as usize);
    }

    /// `countCrossingsBetweenPortsInBothOrders`: the crossings of the edges at `upper` and `lower`
    /// as they are, and with the two ports switched.
    pub(super) fn count_crossings_between_ports_in_both_orders(
        &mut self,
        net: &Net,
        upper: usize,
        lower: usize,
        positions: &mut [i32],
    ) -> Result<(i32, i32), LayoutError> {
        let mut ports = connected_ports_sorted_by_position(net, upper, lower, positions);
        let upper_lower = self.count_crossings_on_ports(net, &ports, positions)?;
        // End positions of ports outside the list may be in the tree, so it is cleared explicitly.
        self.index_tree.clear();
        switch_ports(upper, lower, positions);
        sort_by_position(&mut ports, positions);
        let lower_upper = self.count_crossings_on_ports(net, &ports, positions)?;
        self.index_tree.clear();
        switch_ports(lower, upper, positions);
        Ok((upper_lower, lower_upper))
    }

    /// `countInLayerCrossingsBetweenNodesInBothOrders`: the in-layer crossings on `side` of the
    /// edges at `upper` and `lower` as they are, and with the two nodes switched.
    pub(super) fn count_in_layer_crossings_between_nodes_in_both_orders(
        &mut self,
        net: &Net,
        layout: &Layout,
        upper: usize,
        lower: usize,
        side: PortSide,
        positions: &mut [i32],
    ) -> Result<(i32, i32), LayoutError> {
        let mut ports =
            connected_in_layer_ports_sorted_by_position(net, layout, upper, lower, side, positions);
        let upper_lower = self.count_in_layer_crossings_on_ports(net, &ports, positions)?;
        self.switch_nodes(net, layout, upper, lower, side, positions);
        // End positions of ports outside the list may be in the tree, so it is cleared explicitly.
        self.index_tree.clear();
        sort_by_position(&mut ports, positions);
        let lower_upper = self.count_in_layer_crossings_on_ports(net, &ports, positions)?;
        self.switch_nodes(net, layout, lower, upper, side, positions);
        self.index_tree.clear();
        Ok((upper_lower, lower_upper))
    }

    /// `switchNodes`: the ports of the node that was above move down by the other node's number of
    /// ports on `side`, and the other node's ports move up by its number.
    pub(super) fn switch_nodes(
        &self,
        net: &Net,
        layout: &Layout,
        was_upper: usize,
        was_lower: usize,
        side: PortSide,
        positions: &mut [i32],
    ) {
        for port in in_north_south_east_west_order(net, &layout.node_ports[was_upper], side) {
            positions[port] += self.node_cardinalities[was_lower];
        }
        for port in in_north_south_east_west_order(net, &layout.node_ports[was_lower], side) {
            positions[port] -= self.node_cardinalities[was_upper];
        }
    }

    /// `countCrossingsOnPorts`: the crossings of the edges of each port with the edges that end
    /// before them, port by port.
    fn count_crossings_on_ports(
        &mut self,
        net: &Net,
        ports: &[usize],
        positions: &[i32],
    ) -> Result<i32, LayoutError> {
        let mut crossings = 0;
        for &port in ports {
            let position = positions[port];
            self.index_tree.remove_all(self.entry_index(position)?);
            for edge in net.connected_edges(port) {
                let end = positions[net.other_end(edge, port)];
                if end > position {
                    crossings += self.rank(end)?;
                    self.ends.push(end);
                }
            }
            self.add_ends()?;
        }
        Ok(crossings)
    }

    /// `countInLayerCrossingsOnPorts`: as `count_crossings_on_ports`, for the in-layer edges; each
    /// edge that leaves the layer counts the entries already in the tree.
    fn count_in_layer_crossings_on_ports(
        &mut self,
        net: &Net,
        ports: &[usize],
        positions: &[i32],
    ) -> Result<i32, LayoutError> {
        let mut crossings = 0;
        for &port in ports {
            let position = positions[port];
            self.index_tree.remove_all(self.entry_index(position)?);
            let mut between_layer_edges = 0;
            for edge in net.connected_edges(port) {
                if net.is_in_layer(edge) {
                    let end = positions[net.other_end(edge, port)];
                    if end > position {
                        crossings += self.rank(end)?;
                        self.ends.push(end);
                    }
                } else {
                    between_layer_edges += 1;
                }
            }
            crossings += self.index_tree.size() * between_layer_edges;
            self.add_ends()?;
        }
        Ok(crossings)
    }

    /// The `while (!ends.isEmpty()) indexTree.add(ends.pop())` of the counts.
    fn add_ends(&mut self) -> Result<(), LayoutError> {
        while let Some(end) = self.ends.pop() {
            let index = self.entry_index(end)?;
            self.index_tree.add(index);
        }
        Ok(())
    }

    /// The index of `add` and `removeAll`, which must be below `maxNum`.
    fn entry_index(&self, position: i32) -> Result<usize, LayoutError> {
        usize::try_from(position)
            .ok()
            .filter(|&index| index < self.index_tree.max_num())
            .ok_or_else(position_out_of_range)
    }

    /// `rank`: it reads the sums up to `maxNum`, and a position of zero or less ranks nothing.
    fn rank(&self, position: i32) -> Result<i32, LayoutError> {
        let Ok(index) = usize::try_from(position) else {
            return Ok(0);
        };
        if index > self.index_tree.max_num() {
            return Err(position_out_of_range());
        }
        Ok(self.index_tree.rank(index))
    }
}

/// `CrossingsCounter.initPositions`: numbers the ports of `nodes` on `side` from `start_index` on,
/// node by node from the top (or the bottom), and returns the next port position. When
/// `node_cardinalities` is provided, records each node's number of ports on `side`.
#[allow(clippy::too_many_arguments)]
fn init_positions(
    net: &Net,
    layout: &Layout,
    nodes: &[usize],
    side: PortSide,
    top_down: bool,
    start_index: i32,
    positions: &mut [i32],
    mut node_cardinalities: Option<&mut [i32]>,
) -> i32 {
    let mut num_ports = start_index;
    let count = nodes.len();
    // `getPorts(node, side, topDown)`: east ports are read in list order when top-down and
    // reversed otherwise; the other sides the other way round.
    let reverse = (side == PortSide::EAST) != top_down;
    for step in 0..count {
        let node = if top_down {
            nodes[step]
        } else {
            nodes[count - 1 - step]
        };
        let node_ports = &layout.node_ports[node];
        let before = num_ports;
        if reverse {
            for port in net.side_ports(node_ports, side).rev() {
                positions[port] = num_ports;
                num_ports += 1;
            }
        } else {
            for port in net.side_ports(node_ports, side) {
                positions[port] = num_ports;
                num_ports += 1;
            }
        }
        if let Some(cardinalities) = node_cardinalities.as_deref_mut() {
            cardinalities[node] = num_ports - before;
        }
    }
    num_ports
}

/// `switchPorts`: the two ports exchange their positions.
pub(super) fn switch_ports(top: usize, bottom: usize, positions: &mut [i32]) {
    positions.swap(top, bottom);
}

/// A `TreeSet` ordered by position: a port whose position is already taken is not added.
fn ports_by_position(ports: impl IntoIterator<Item = usize>, positions: &[i32]) -> Vec<usize> {
    let mut set = BTreeMap::new();
    for port in ports {
        set.entry(positions[port]).or_insert(port);
    }
    set.into_values().collect()
}

/// `Collections.sort(ports, (a, b) -> Integer.compare(positionOf(a), positionOf(b)))`.
fn sort_by_position(ports: &mut [usize], positions: &[i32]) {
    sort::sort_by(ports, |&a, &b| positions[a].cmp(&positions[b]));
}

/// `connectedPortsSortedByPosition`: the two ports and the other ends of their edges, except edges
/// from a port to itself.
fn connected_ports_sorted_by_position(
    net: &Net,
    upper: usize,
    lower: usize,
    positions: &[i32],
) -> Vec<usize> {
    let mut ports = Vec::new();
    for port in [upper, lower] {
        ports.push(port);
        for edge in net.connected_edges(port) {
            if net.source(edge) != net.target(edge) {
                ports.push(net.other_end(edge, port));
            }
        }
    }
    ports_by_position(ports, positions)
}

/// `connectedInLayerPortsSortedByPosition`: the ports of the two nodes on `side` with an edge that
/// is no self-loop, and the other ends of their in-layer edges.
fn connected_in_layer_ports_sorted_by_position(
    net: &Net,
    layout: &Layout,
    upper: usize,
    lower: usize,
    side: PortSide,
    positions: &[i32],
) -> Vec<usize> {
    let mut ports = Vec::new();
    for node in [upper, lower] {
        for port in in_north_south_east_west_order(net, &layout.node_ports[node], side) {
            for edge in net.connected_edges(port) {
                if !net.is_self_loop(edge) {
                    ports.push(port);
                    if net.is_in_layer(edge) {
                        ports.push(net.other_end(edge, port));
                    }
                }
            }
        }
    }
    ports_by_position(ports, positions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layered::lgraph::{LEdge, LGraph, LNode, LPort};

    /// A graph of `nodes` nodes with no ports, layered as given.
    fn graph(nodes: usize, layers: Vec<Vec<usize>>) -> LGraph {
        LGraph {
            nodes: vec![LNode::default(); nodes],
            layers,
            ..LGraph::default()
        }
    }

    /// Adds a port on `side` to `node`.
    fn add_port(graph: &mut LGraph, node: usize, side: PortSide) -> usize {
        graph.ports.push(LPort::new(node, side));
        let port = graph.ports.len() - 1;
        graph.nodes[node].ports.push(port);
        port
    }

    /// Adds an edge between two ports.
    fn connect(graph: &mut LGraph, source: usize, target: usize) {
        let edge = graph.edges.len();
        graph.edges.push(LEdge {
            source,
            target,
            ..LEdge::default()
        });
        graph.ports[source].outgoing.push(edge);
        graph.ports[target].incoming.push(edge);
    }

    /// The crossings of `layers` in `graph`, with the port lists as they are.
    fn crossings(graph: &LGraph, layers: Vec<Vec<usize>>) -> i32 {
        let layout = Layout {
            order: layers,
            node_ports: graph.nodes.iter().map(|node| node.ports.clone()).collect(),
        };
        let net = Net::new(graph);
        AllCrossingsCounter::new(&net, &layout).count_all(&net, &layout)
    }

    #[test]
    fn two_edges_that_swap_their_ends_cross_once() {
        // Node 0 -> node 3 and node 1 -> node 2, with the layers [0, 1] and [2, 3]: the edges cross.
        let mut graph = graph(4, vec![vec![0, 1], vec![2, 3]]);
        let p0 = add_port(&mut graph, 0, PortSide::EAST);
        let p1 = add_port(&mut graph, 1, PortSide::EAST);
        let q2 = add_port(&mut graph, 2, PortSide::WEST);
        let q3 = add_port(&mut graph, 3, PortSide::WEST);
        connect(&mut graph, p0, q3);
        connect(&mut graph, p1, q2);
        assert_eq!(crossings(&graph, vec![vec![0, 1], vec![2, 3]]), 1);
        // Swapping the right layer removes the crossing.
        assert_eq!(crossings(&graph, vec![vec![0, 1], vec![3, 2]]), 0);
    }

    #[test]
    fn a_hyperedge_crosses_the_edge_that_runs_against_it() {
        // Node 0 has one port with two edges, to node 2 and to node 3; node 1 has one edge to node 2.
        // The edge from node 1 (lower) to node 2 (upper) crosses the one from node 0 to node 3.
        let mut graph = graph(4, vec![vec![0, 1], vec![2, 3]]);
        let a = add_port(&mut graph, 0, PortSide::EAST);
        let x = add_port(&mut graph, 1, PortSide::EAST);
        let w_a = add_port(&mut graph, 2, PortSide::WEST);
        let w_x = add_port(&mut graph, 2, PortSide::WEST);
        let w_y = add_port(&mut graph, 3, PortSide::WEST);
        connect(&mut graph, a, w_a);
        connect(&mut graph, a, w_y);
        connect(&mut graph, x, w_x);
        assert_eq!(crossings(&graph, vec![vec![0, 1], vec![2, 3]]), 1);
    }

    #[test]
    fn an_edge_leaving_the_layer_crosses_the_in_layer_edge_around_it() {
        // Layer [a, b, c] with an in-layer edge from a to c on the east and an edge from b to d in
        // the next layer: b's edge crosses the arc a-c, and with a and b switched it does not.
        let mut graph = graph(4, vec![vec![0, 1, 2], vec![3]]);
        let a = add_port(&mut graph, 0, PortSide::EAST);
        let b = add_port(&mut graph, 1, PortSide::EAST);
        let c = add_port(&mut graph, 2, PortSide::EAST);
        let d = add_port(&mut graph, 3, PortSide::WEST);
        connect(&mut graph, a, c);
        connect(&mut graph, b, d);
        let layout = Layout {
            order: graph.layers.clone(),
            node_ports: graph.nodes.iter().map(|node| node.ports.clone()).collect(),
        };
        let net = Net::new(&graph);
        let mut positions = vec![0; graph.ports.len()];
        let mut counter = CrossingsCounter::new(&net);
        counter.init_port_positions_for_in_layer_crossings(
            &net,
            &layout,
            &layout.order[0],
            PortSide::EAST,
            &mut positions,
        );
        let counts = counter
            .count_in_layer_crossings_between_nodes_in_both_orders(
                &net,
                &layout,
                0,
                1,
                PortSide::EAST,
                &mut positions,
            )
            .unwrap();
        assert_eq!(counts, (1, 0));
        // The query leaves the positions as it found them.
        assert_eq!(&positions[..3], &[0, 1, 2]);
    }

    #[test]
    fn switching_two_ports_undoes_their_crossing() {
        // Node 0 has the east ports p (upper) and q; p goes to the lower node 2, q to the upper node 1.
        let mut graph = graph(3, vec![vec![0], vec![1, 2]]);
        let p = add_port(&mut graph, 0, PortSide::EAST);
        let q = add_port(&mut graph, 0, PortSide::EAST);
        let w1 = add_port(&mut graph, 1, PortSide::WEST);
        let w2 = add_port(&mut graph, 2, PortSide::WEST);
        connect(&mut graph, p, w2);
        connect(&mut graph, q, w1);
        let layout = Layout {
            order: graph.layers.clone(),
            node_ports: graph.nodes.iter().map(|node| node.ports.clone()).collect(),
        };
        let net = Net::new(&graph);
        let mut positions = vec![0; graph.ports.len()];
        let mut counter = CrossingsCounter::new(&net);
        counter.init_for_counting_between(
            &net,
            &layout,
            &layout.order[0],
            &layout.order[1],
            &mut positions,
        );
        let counts = counter
            .count_crossings_between_ports_in_both_orders(&net, p, q, &mut positions)
            .unwrap();
        assert_eq!(counts, (1, 0));
    }

    #[test]
    fn a_north_south_edge_that_runs_across_another_port_crosses_its_edge() {
        // Node 0 has two southern ports, the right one first. Below it are the dummies that lead
        // their edges to the east, into one port of node 3. The edge of the left port runs under
        // the right port: at the upper dummy it cuts the line down from the right port, and at the
        // lower one it passes below.
        let mut graph = graph(4, vec![vec![0, 1, 2], vec![3]]);
        let target = add_port(&mut graph, 3, PortSide::WEST);
        for dummy in [1, 2] {
            let port = add_port(&mut graph, 0, PortSide::SOUTH);
            let out = add_port(&mut graph, dummy, PortSide::EAST);
            graph.nodes[dummy].node_type = NodeType::NORTH_SOUTH_PORT;
            graph.nodes[dummy].in_layer_layout_unit = Some(0);
            graph.ports[port].north_south_dummy = Some(dummy);
            graph.ports[out].origin_port = Some(port);
            connect(&mut graph, out, target);
        }
        assert_eq!(crossings(&graph, vec![vec![0, 1, 2], vec![3]]), 0);
        assert_eq!(crossings(&graph, vec![vec![0, 2, 1], vec![3]]), 1);
    }

    #[test]
    fn edges_leaving_a_layer_cross_the_in_layer_edges_around_them() {
        // In the layer [0, 1, 2, 3], edges run from 0 to 2 and from 1 to 3 on the east. One port
        // of node 1 has edges to both nodes of the next layer.
        let mut graph = graph(6, vec![vec![0, 1, 2, 3], vec![4, 5]]);
        let shared = add_port(&mut graph, 1, PortSide::EAST);
        let ends = [0, 1, 2, 3].map(|node| add_port(&mut graph, node, PortSide::EAST));
        connect(&mut graph, ends[0], ends[2]);
        connect(&mut graph, ends[1], ends[3]);
        for node in [4, 5] {
            let target = add_port(&mut graph, node, PortSide::WEST);
            connect(&mut graph, shared, target);
        }
        // The two arcs overlap, and both edges of the shared port leave through the arc 0-2.
        let right = vec![4, 5];
        assert_eq!(
            crossings(&graph, vec![vec![0, 1, 2, 3], right.clone()]),
            1 + 2
        );
        // Beside each other the arcs have no crossing, and the shared port is at the end of one.
        assert_eq!(crossings(&graph, vec![vec![0, 2, 1, 3], right]), 0);
    }

    /// Random graphs whose edges run from eastern to western ports of the next layer, with one edge
    /// or a few per port, count the same crossings with and without `facing`.
    #[test]
    fn facing_layers_count_as_the_general_way() {
        let mut random = crate::java::random::Random::new(7);
        let mut draw = |bound: usize| random.next_int().unsigned_abs() as usize % bound;
        let mut hyperedges = 0;
        for round in 0..400 {
            // Every fortieth graph has more than 64 ports in a layer.
            let width = if round % 40 == 0 { 40 } else { 1 + draw(7) };
            let layers: Vec<Vec<usize>> = (0..3)
                .map(|layer| (layer * width..(layer + 1) * width).collect())
                .collect();
            let mut graph = graph(3 * width, layers.clone());
            let shared = round % 3 != 0;
            for left in 0..2 {
                for _ in 0..draw(3 * width + 1) {
                    let ends = [(left, PortSide::EAST), (left + 1, PortSide::WEST)];
                    let [source, target] = ends.map(|(layer, side)| {
                        let node = layer * width + draw(width);
                        let ports = &graph.nodes[node].ports;
                        let of_side = ports.iter().copied().find(|&p| graph.ports[p].side == side);
                        match of_side.filter(|_| shared && draw(2) == 0) {
                            Some(port) => port,
                            None => add_port(&mut graph, node, side),
                        }
                    });
                    connect(&mut graph, source, target);
                }
            }
            let mut order = layers;
            for layer in &mut order {
                for index in (1..layer.len()).rev() {
                    layer.swap(index, draw(index + 1));
                }
            }
            let layout = Layout {
                order,
                node_ports: graph.nodes.iter().map(|node| node.ports.clone()).collect(),
            };
            let net = Net::new(&graph);
            let mut counter = AllCrossingsCounter::new(&net, &layout);
            assert!(counter.is_facing);
            hyperedges += usize::from(counter.has_hyperedges_east_of_index.contains(&true));
            let count = counter.count_all(&net, &layout);
            counter.is_facing = false;
            assert_eq!(count, counter.count_all(&net, &layout), "round {round}");
        }
        assert!(hyperedges > 200, "{hyperedges}");
    }

    #[test]
    fn the_tree_ranks_the_entries_before_an_index() {
        let mut tree = BinaryIndexedTree::new(6);
        tree.add(1);
        tree.add(3);
        tree.add(3);
        assert_eq!(tree.rank(0), 0);
        assert_eq!(tree.rank(2), 1);
        assert_eq!(tree.rank(4), 3);
        assert_eq!(tree.size(), 3);
        tree.remove_all(3);
        assert_eq!(tree.rank(4), 1);
        assert_eq!(tree.size(), 1);
    }
}
