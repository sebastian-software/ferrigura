//! Ported from ELK (Eclipse Layout Kernel), commit 9bc93474e, Copyright (c) Kiel University and others.
//! SPDX-License-Identifier: EPL-2.0
//! Source: plugins/org.eclipse.elk.alg.layered/src/org/eclipse/elk/alg/layered/intermediate/preserveorder/ModelOrderPortComparator.java,
//!   plugins/org.eclipse.elk.alg.layered/src/org/eclipse/elk/alg/layered/intermediate/preserveorder/ModelOrderNodeComparator.java,
//!   and plugins/org.eclipse.elk.alg.layered/src/org/eclipse/elk/alg/layered/intermediate/SortByInputModelProcessor.java
//!
//! The comparators that keep the input order of the ports and nodes of a layer, as
//! `SortByInputModelProcessor` uses them. Each comparator remembers the orders it has
//! established, so that a comparison which follows from earlier ones is answered without
//! the edges. The sequence of comparisons matters. The 0.9.3 port uses GWT merge sort.
//! The 0.12 renderer uses insertion sort for nodes before and after the ports are sorted.
//!
//! Ports carry no model order here: the importer rejects ELK ports, which are the only ports
//! `ElkGraphImporter` numbers. The branches that compare port orders therefore fall through,
//! as the Java does for a port without one.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::core::data::enums::{LongEdgeOrderingStrategy, NodeType, OrderingStrategy, PortSide};
use crate::layered::lgraph::LGraph;

/// `Integer.MAX_VALUE`: the order of a target node that has no edge yet, and of a dummy under
/// `DUMMY_NODE_OVER`.
const INTEGER_MAX: i64 = i32::MAX as i64;

/// `InternalProperties.MODEL_ORDER` of an edge as an `int`. The importer gives every edge an
/// order when the input order is used, so the zero fallback is not reached on those graphs.
fn edge_order(graph: &LGraph, edge: usize) -> i64 {
    graph.edges[edge]
        .model_order
        .map_or(0, |order| order as i64)
}

/// `InternalProperties.MODEL_ORDER` of a node, when it has one.
fn node_order(graph: &LGraph, node: usize) -> Option<i64> {
    graph.nodes[node].model_order.map(|order| order as i64)
}

/// `PortSide.ordinal()`, the order `PortSideComparator` compares.
fn side_ordinal(side: PortSide) -> usize {
    side as usize
}

/// The node an edge leaves from.
fn source_node(graph: &LGraph, edge: usize) -> usize {
    graph.ports[graph.edges[edge].source].node
}

/// The first outgoing edge of a node, in the order of its ports: `LNode.getOutgoingEdges().iterator().next()`.
fn first_outgoing_edge(graph: &LGraph, node: usize) -> Option<usize> {
    graph.nodes[node]
        .ports
        .iter()
        .find_map(|&port| graph.ports[port].outgoing.first().copied())
}

/// `SortByInputModelProcessor.getTargetNode`: the normal node that the first outgoing edge of
/// a port reaches, through the dummy nodes of a long edge. `None` when a dummy has no way on.
fn target_node(graph: &LGraph, port: usize) -> Option<usize> {
    let mut edge = graph.ports[port].outgoing[0];
    loop {
        let node = graph.ports[graph.edges[edge].target].node;
        if let Some(target) = graph.nodes[node].long_edge_target {
            return Some(graph.ports[target].node);
        }
        if graph.nodes[node].node_type == NodeType::NORMAL {
            return Some(node);
        }
        edge = first_outgoing_edge(graph, node)?;
    }
}

/// `LONG_EDGE_TARGET_NODE` of a port: the target of a port with outgoing edges. Java sets it
/// on those ports when the node's targets are preprocessed; the graph does not change while
/// the ports are sorted, so it is computed here instead.
fn long_edge_target_node(graph: &LGraph, port: usize) -> Option<usize> {
    if graph.ports[port].outgoing.is_empty() {
        return None;
    }
    target_node(graph, port)
}

/// `SortByInputModelProcessor.longEdgeTargetNodePreprocessing`: for each target node of the
/// node's ports, the smallest model order of the edges that lead to it. Reversed edges do not count.
///
/// Java keeps the result on the node as `TARGET_NODE_MODEL_ORDER`. The processor asks once
/// per node, and the sweep's copy of this count is only reached with a model order counter, so
/// the result is not kept.
pub fn long_edge_target_node_preprocessing(graph: &LGraph, node: usize) -> HashMap<usize, i64> {
    let mut target_node_model_order = HashMap::new();
    for &port in &graph.nodes[node].ports {
        if graph.ports[port].outgoing.is_empty() {
            continue;
        }
        let Some(target) = target_node(graph, port) else {
            continue;
        };
        let previous_order = target_node_model_order
            .get(&target)
            .copied()
            .unwrap_or(INTEGER_MAX);
        let edge = graph.ports[port].outgoing[0];
        if !graph.edges[edge].reversed {
            target_node_model_order.insert(target, edge_order(graph, edge).min(previous_order));
        }
    }
    target_node_model_order
}

/// Sentinel for an empty slot in [`SlotTable`].
const EMPTY_KEY: usize = usize::MAX;

/// Compact open-addressing map from arbitrary `usize` graph indices to dense local slots `0..len`.
/// Avoids cryptographic SipHash overhead in comparator hot paths.
#[derive(Debug, Default)]
struct SlotTable {
    entries: Vec<(usize, usize)>,
    len: usize,
}

impl SlotTable {
    #[inline]
    fn hash_index(key: usize, mask: usize) -> usize {
        (((key as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as usize) & mask
    }

    #[inline]
    fn get(&self, key: usize) -> Option<usize> {
        let cap = self.entries.len();
        if cap == 0 {
            return None;
        }
        let mask = cap - 1;
        let mut idx = Self::hash_index(key, mask);
        loop {
            let (k, v) = self.entries[idx];
            if k == key {
                return Some(v);
            }
            if k == EMPTY_KEY {
                return None;
            }
            idx = (idx + 1) & mask;
        }
    }

    fn insert(&mut self, key: usize, value: usize) {
        if (self.len + 1) * 2 > self.entries.len() {
            self.grow();
        }
        let mask = self.entries.len() - 1;
        let mut idx = Self::hash_index(key, mask);
        loop {
            let entry = &mut self.entries[idx];
            if entry.0 == EMPTY_KEY {
                *entry = (key, value);
                self.len += 1;
                return;
            }
            idx = (idx + 1) & mask;
        }
    }

    fn grow(&mut self) {
        let new_cap = (self.entries.len() * 2).max(16);
        let mut next = vec![(EMPTY_KEY, 0); new_cap];
        let mask = new_cap - 1;
        for &(k, v) in &self.entries {
            if k != EMPTY_KEY {
                let mut idx = Self::hash_index(k, mask);
                while next[idx].0 != EMPTY_KEY {
                    idx = (idx + 1) & mask;
                }
                next[idx] = (k, v);
            }
        }
        self.entries = next;
    }
}

/// The orders a comparator has established: for each node or port, the ones it is bigger
/// than and the ones it is smaller than. Java's `biggerThan` and `smallerThan`.
///
/// Stored as a flat bitset matrix over dense local indices (`0..len`) so transitive closure
/// runs as word-wise bitwise ORs instead of cloning and extending `HashSet<usize>`s.
#[derive(Debug, Default)]
struct Relations {
    slots: SlotTable,
    words_per_row: usize,
    bigger_than: Vec<u64>,
    smaller_than: Vec<u64>,
    sb_scratch: Vec<u64>,
    bs_scratch: Vec<u64>,
}

impl Relations {
    #[inline]
    fn slot(&mut self, id: usize) -> usize {
        if let Some(slot) = self.slots.get(id) {
            return slot;
        }
        let slot = self.slots.len;
        self.slots.insert(id, slot);
        let needed_words = (slot + 1).div_ceil(64);
        if needed_words > self.words_per_row {
            self.grow_words(needed_words);
        }
        let new_len = (slot + 1) * self.words_per_row;
        if self.bigger_than.len() < new_len {
            self.bigger_than.resize(new_len, 0);
            self.smaller_than.resize(new_len, 0);
        }
        slot
    }

    fn grow_words(&mut self, needed_words: usize) {
        let old_w = self.words_per_row;
        let new_w = needed_words.max(old_w * 2).max(1);
        let rows = self.bigger_than.len().checked_div(old_w).unwrap_or(0);
        let mut next_big = vec![0u64; rows * new_w];
        let mut next_small = vec![0u64; rows * new_w];
        for r in 0..rows {
            next_big[r * new_w..r * new_w + old_w]
                .copy_from_slice(&self.bigger_than[r * old_w..(r + 1) * old_w]);
            next_small[r * new_w..r * new_w + old_w]
                .copy_from_slice(&self.smaller_than[r * old_w..(r + 1) * old_w]);
        }
        self.bigger_than = next_big;
        self.smaller_than = next_small;
        self.words_per_row = new_w;
    }

    #[inline]
    fn has_bit(matrix: &[u64], w: usize, row: usize, col: usize) -> bool {
        (matrix[row * w + (col >> 6)] >> (col & 63)) & 1 != 0
    }

    /// The first checks of both comparators: an order established earlier answers the
    /// comparison, and each element gets its entries.
    #[inline]
    fn known_order(&mut self, first: usize, second: usize) -> Option<Ordering> {
        let a = self.slot(first);
        let b = self.slot(second);
        let w = self.words_per_row;
        if Self::has_bit(&self.bigger_than, w, a, b) {
            return Some(Ordering::Greater);
        }
        if Self::has_bit(&self.bigger_than, w, b, a) {
            return Some(Ordering::Less);
        }
        if Self::has_bit(&self.smaller_than, w, a, b) {
            return Some(Ordering::Less);
        }
        None
    }

    /// `updateBiggerAndSmallerAssociations`: records that `bigger` comes after `smaller`, and
    /// closes the relation over what both already relate to.
    fn record(&mut self, bigger: usize, smaller: usize) {
        let b = self.slot(bigger);
        let s = self.slot(smaller);
        let w = self.words_per_row;
        if w == 1 {
            // Fast path for layers with <= 64 elements (1 word per row, zero scratch traffic).
            let sb = self.bigger_than[s];
            let bs = self.smaller_than[b];
            let s_mask = sb | (1u64 << s);
            let b_mask = bs | (1u64 << b);
            self.bigger_than[b] |= s_mask;
            self.smaller_than[s] |= b_mask;
            let mut rem = sb;
            while rem != 0 {
                let vs = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                self.smaller_than[vs] |= b_mask;
            }
            let mut rem = bs;
            while rem != 0 {
                let vb = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                self.bigger_than[vb] |= s_mask;
            }
            return;
        }

        // General path for layers with > 64 elements: snapshot source rows into reusable scratch.
        self.sb_scratch.clear();
        self.sb_scratch
            .extend_from_slice(&self.bigger_than[s * w..(s + 1) * w]);
        self.bs_scratch.clear();
        self.bs_scratch
            .extend_from_slice(&self.smaller_than[b * w..(b + 1) * w]);

        let b_word = b >> 6;
        let b_bit = 1u64 << (b & 63);
        let s_word = s >> 6;
        let s_bit = 1u64 << (s & 63);

        // bigger_than[b] |= sb | {s}
        let b_row = &mut self.bigger_than[b * w..(b + 1) * w];
        for (dst, &src) in b_row.iter_mut().zip(self.sb_scratch.iter()) {
            *dst |= src;
        }
        b_row[s_word] |= s_bit;

        // smaller_than[s] |= bs | {b}
        let s_row = &mut self.smaller_than[s * w..(s + 1) * w];
        for (dst, &src) in s_row.iter_mut().zip(self.bs_scratch.iter()) {
            *dst |= src;
        }
        s_row[b_word] |= b_bit;

        // For every very_small in sb: smaller_than[very_small] |= bs | {b}
        for (wi, &word) in self.sb_scratch.iter().enumerate() {
            let mut rem = word;
            let base = wi << 6;
            while rem != 0 {
                let vs = base + rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let row = &mut self.smaller_than[vs * w..(vs + 1) * w];
                for (dst, &src) in row.iter_mut().zip(self.bs_scratch.iter()) {
                    *dst |= src;
                }
                row[b_word] |= b_bit;
            }
        }

        // For every very_big in bs: bigger_than[very_big] |= sb | {s}
        for (wi, &word) in self.bs_scratch.iter().enumerate() {
            let mut rem = word;
            let base = wi << 6;
            while rem != 0 {
                let vb = base + rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let row = &mut self.bigger_than[vb * w..(vb + 1) * w];
                for (dst, &src) in row.iter_mut().zip(self.sb_scratch.iter()) {
                    *dst |= src;
                }
                row[s_word] |= s_bit;
            }
        }
    }
}

/// `ModelOrderPortComparator`: orders the ports of one node by their edges' model order, or,
/// for ports whose edges lead to the same long edge target, by that target.
pub struct ModelOrderPortComparator {
    /// The target nodes of the ports, with their model order, from
    /// `long_edge_target_node_preprocessing`.
    target_node_model_order: HashMap<usize, i64>,
    /// `CONSIDER_MODEL_ORDER_PORT_MODEL_ORDER`.
    port_model_order: bool,
    /// The nodes of the previous layer, in their order.
    previous_layer: Vec<usize>,
    strategy: OrderingStrategy,
    relations: Relations,
}

impl ModelOrderPortComparator {
    pub fn new(
        previous_layer: Vec<usize>,
        strategy: OrderingStrategy,
        target_node_model_order: HashMap<usize, i64>,
        port_model_order: bool,
    ) -> Self {
        ModelOrderPortComparator {
            target_node_model_order,
            port_model_order,
            previous_layer,
            strategy,
            relations: Relations::default(),
        }
    }

    /// `ModelOrderPortComparator.compare`, on indices into `LGraph::ports`.
    pub fn compare(&mut self, graph: &LGraph, first: usize, second: usize) -> Ordering {
        let (mut p1, mut p2) = (first, second);
        // The WEST ports sort descending, so the pair is exchanged there.
        if !crate::elkjs_0_12::active()
            && self.port_model_order
            && graph.ports[p1].side == PortSide::WEST
            && graph.ports[p2].side == PortSide::WEST
        {
            (p1, p2) = (p2, p1);
        }
        if let Some(order) = self.relations.known_order(p1, p2) {
            return order;
        }
        let (side1, side2) = (graph.ports[p1].side, graph.ports[p2].side);
        if side1 != side2 {
            let result = side_ordinal(side1).cmp(&side_ordinal(side2));
            if result == Ordering::Less {
                self.relations.record(p2, p1);
            } else {
                self.relations.record(p1, p2);
            }
            return result;
        }
        if crate::elkjs_0_12::active() {
            let order = self.compare_edges_0_12(graph, p1, p2);
            if order == Ordering::Greater {
                self.relations.record(p1, p2);
            } else {
                self.relations.record(p2, p1);
            }
            return order;
        }
        let in1 = &graph.ports[p1].incoming;
        let in2 = &graph.ports[p2].incoming;
        let out1 = &graph.ports[p1].outgoing;
        let out2 = &graph.ports[p2].outgoing;

        // Incoming edges: the ports order by the model order of their edges, or by the
        // position of their source nodes in the previous layer.
        if !in1.is_empty() && !in2.is_empty() {
            let p1_node = source_node(graph, in1[0]);
            let p2_node = source_node(graph, in2[0]);
            if p1_node == p2_node {
                let (p1_order, p2_order) = (edge_order(graph, in1[0]), edge_order(graph, in2[0]));
                if p1_order > p2_order {
                    self.relations.record(p1, p2);
                } else {
                    self.relations.record(p2, p1);
                }
                return p1_order.cmp(&p2_order);
            }
            for &previous in &self.previous_layer {
                if previous == p1_node {
                    self.relations.record(p1, p2);
                    return Ordering::Greater;
                } else if previous == p2_node {
                    self.relations.record(p2, p1);
                    return Ordering::Less;
                }
            }
        }

        // Outgoing edges: the ports order by the target of their edges, and then by the
        // model order of the edges, as the Java does.
        if !out1.is_empty() && !out2.is_empty() {
            let target1 = long_edge_target_node(graph, p1);
            let target2 = long_edge_target_node(graph, p2);
            if self.strategy == OrderingStrategy::PREFER_NODES
                && let (Some(t1), Some(t2)) = (target1, target2)
                && let (Some(order1), Some(order2)) = (node_order(graph, t1), node_order(graph, t2))
            {
                if order1 > order2 {
                    self.relations.record(p1, p2);
                } else {
                    self.relations.record(p2, p1);
                }
                return order1.cmp(&order2);
            }
            let mut p1_order = edge_order(graph, out1[0]);
            // Java reads the second port's order from the first port's edge. The port order
            // `p2Order` depends on is kept as it is written.
            let mut p2_order = if graph.edges[out2[0]].model_order.is_some() {
                edge_order(graph, out1[0])
            } else {
                0
            };
            if target1.is_some() && target1 == target2 {
                let reversed1 = graph.edges[out1[0]].reversed;
                let reversed2 = graph.edges[out2[0]].reversed;
                if reversed1 && !reversed2 {
                    self.relations.record(p1, p2);
                    return Ordering::Greater;
                } else if !reversed1 && reversed2 {
                    self.relations.record(p2, p1);
                    return Ordering::Less;
                }
                if p1_order > p2_order {
                    self.relations.record(p1, p2);
                } else {
                    self.relations.record(p2, p1);
                }
                return p1_order.cmp(&p2_order);
            }
            if let Some(&order) = target1.and_then(|t| self.target_node_model_order.get(&t)) {
                p1_order = order;
            }
            if let Some(&order) = target2.and_then(|t| self.target_node_model_order.get(&t)) {
                p2_order = order;
            }
            if p1_order > p2_order {
                self.relations.record(p1, p2);
            } else {
                self.relations.record(p2, p1);
            }
            return p1_order.cmp(&p2_order);
        }

        // Outgoing ports go before incoming ones.
        if !in1.is_empty() && !out2.is_empty() {
            self.relations.record(p1, p2);
            Ordering::Greater
        } else if !out1.is_empty() && !in2.is_empty() {
            self.relations.record(p2, p1);
            Ordering::Less
        } else {
            // Ports without edges on both sides carry no model order (see the module note).
            self.relations.record(p2, p1);
            Ordering::Less
        }
    }

    /// elkjs 0.12.0, ModelOrderPortComparator.compare. Ports run clockwise around
    /// the node, so the direction of comparison depends on side and edge direction.
    fn compare_edges_0_12(&self, graph: &LGraph, p1: usize, p2: usize) -> Ordering {
        let first = &graph.ports[p1];
        let second = &graph.ports[p2];
        if let (Some(&e1), Some(&e2)) = (first.incoming.first(), second.incoming.first()) {
            let source1 = graph.edges[e1].source;
            let source2 = graph.edges[e2].source;
            let node1 = &graph.nodes[graph.ports[source1].node];
            let node2 = &graph.nodes[graph.ports[source2].node];
            let reverse = matches!(
                first.side,
                PortSide::WEST | PortSide::NORTH | PortSide::SOUTH
            );
            let (items, key1, key2, reverse) =
                if graph.ports[source1].node == graph.ports[source2].node {
                    (&node1.ports, source1, source2, reverse)
                } else {
                    let same_layer = node1.node_type == NodeType::LONG_EDGE
                        && node2.node_type == NodeType::LONG_EDGE
                        && node1.layer == node2.layer
                        && node1.layer == graph.nodes[first.node].layer;
                    let layer = if same_layer { node1.layer } else { None };
                    (
                        layer.map_or(&self.previous_layer, |index| &graph.layers[index]),
                        graph.ports[source1].node,
                        graph.ports[source2].node,
                        reverse || (same_layer && first.side == PortSide::EAST),
                    )
                };
            if let Some(&key) = items.iter().find(|&&id| id == key1 || id == key2) {
                return if (key == key1) != reverse {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
        }
        if let (Some(&e1), Some(&e2)) = (first.outgoing.first(), second.outgoing.first()) {
            let target1 = long_edge_target_node(graph, p1);
            let target2 = long_edge_target_node(graph, p2);
            let compare = |a: i64, b: i64| {
                let reverse = matches!(first.side, PortSide::WEST | PortSide::SOUTH);
                if (a > b) != reverse {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            };
            if self.strategy == OrderingStrategy::PREFER_NODES
                && let (Some(t1), Some(t2)) = (target1, target2)
                && let (Some(a), Some(b)) = (node_order(graph, t1), node_order(graph, t2))
            {
                return compare(a, b);
            }
            // Each port takes its own edge order, even when both share one target.
            let order = |target: Option<usize>, edge| {
                if target1 != target2
                    && let Some(&value) = target.and_then(|t| self.target_node_model_order.get(&t))
                {
                    return value;
                }
                edge_order(graph, edge)
            };
            return compare(order(target1, e1), order(target2, e2));
        }
        if !first.incoming.is_empty() && !second.outgoing.is_empty() {
            Ordering::Greater
        } else {
            Ordering::Less
        }
    }
}

/// `ModelOrderNodeComparator`: orders the nodes of one layer by their model order. Nodes without
/// one (the dummies) and the `PREFER_EDGES` strategy order them by the nodes they connect to.
pub struct ModelOrderNodeComparator {
    /// The nodes of the previous layer, in their order.
    previous_layer: Vec<usize>,
    ordering_strategy: OrderingStrategy,
    /// The order of nodes that have no connection to the previous layer.
    long_edge_node_order: LongEdgeOrderingStrategy,
    relations: Relations,
}

impl ModelOrderNodeComparator {
    pub fn new(
        previous_layer: Vec<usize>,
        ordering_strategy: OrderingStrategy,
        long_edge_node_order: LongEdgeOrderingStrategy,
    ) -> Self {
        ModelOrderNodeComparator {
            previous_layer,
            ordering_strategy,
            long_edge_node_order,
            relations: Relations::default(),
        }
    }

    /// `ModelOrderNodeComparator.compare`, on indices into `LGraph::nodes`.
    pub fn compare(&mut self, graph: &LGraph, n1: usize, n2: usize) -> Ordering {
        if let Some(order) = self.relations.known_order(n1, n2) {
            return order;
        }
        let has1 = graph.nodes[n1].model_order.is_some();
        let has2 = graph.nodes[n2].model_order.is_some();
        if self.ordering_strategy == OrderingStrategy::PREFER_EDGES || !has1 || !has2 {
            // The first port of each node that connects to another layer decides.
            if let (Some(source1), Some(source2)) = (
                previous_layer_source(graph, n1),
                previous_layer_source(graph, n2),
            ) {
                let p1_node = graph.ports[source1].node;
                let p2_node = graph.ports[source2].node;
                if p1_node == p2_node {
                    // Both connect to one node: the port order there says which comes first.
                    for &port in &graph.nodes[p1_node].ports {
                        if port == source1 {
                            self.relations.record(n2, n1);
                            return Ordering::Less;
                        } else if port == source2 {
                            self.relations.record(n1, n2);
                            return Ordering::Greater;
                        }
                    }
                    return self
                        .connected_order(graph, n1)
                        .cmp(&self.connected_order(graph, n2));
                }
                // Otherwise the nodes they connect to decide, as the previous layer is ordered.
                for &previous in &self.previous_layer {
                    if previous == p1_node {
                        self.relations.record(n2, n1);
                        return Ordering::Less;
                    } else if previous == p2_node {
                        self.relations.record(n1, n2);
                        return Ordering::Greater;
                    }
                }
            }
            // One node has no model order, so the edges decide.
            if !has1 || !has2 {
                let order1 = self.connected_order(graph, n1);
                let order2 = self.connected_order(graph, n2);
                if order1 > order2 {
                    self.relations.record(n1, n2);
                } else {
                    self.relations.record(n2, n1);
                }
                return order1.cmp(&order2);
            }
            // Both are normal nodes that do not connect to the previous layer: their model order
            // decides below.
        }
        let order1 = node_order(graph, n1).unwrap_or(0);
        let order2 = node_order(graph, n2).unwrap_or(0);
        if order1 > order2 {
            self.relations.record(n1, n2);
        } else {
            self.relations.record(n2, n1);
        }
        order1.cmp(&order2)
    }

    /// `ModelOrderNodeComparator.getModelOrderFromConnectedEdges`: the model order of the first
    /// incoming edge of the node, or the long edge order when there is none.
    fn connected_order(&self, graph: &LGraph, node: usize) -> i64 {
        let source_port = graph.nodes[node]
            .ports
            .iter()
            .copied()
            .find(|&port| !graph.ports[port].incoming.is_empty());
        if let Some(port) = source_port {
            return edge_order(graph, graph.ports[port].incoming[0]);
        }
        match self.long_edge_node_order {
            LongEdgeOrderingStrategy::DUMMY_NODE_OVER => INTEGER_MAX,
            LongEdgeOrderingStrategy::DUMMY_NODE_UNDER => -1,
            LongEdgeOrderingStrategy::EQUAL => 0,
        }
    }
}

/// The port of a node that connects to another layer, as `ModelOrderNodeComparator` finds it:
/// elkjs 0.12 takes the first port from the preceding layer. The 0.9.3 corpus uses
/// the last port whose first incoming edge comes from a different layer.
fn previous_layer_source(graph: &LGraph, node: usize) -> Option<usize> {
    let mut source = None;
    for &port in &graph.nodes[node].ports {
        if let Some(&edge) = graph.ports[port].incoming.first() {
            let source_port = graph.edges[edge].source;
            let source_layer = graph.nodes[graph.ports[source_port].node].layer;
            if crate::elkjs_0_12::active() {
                if source_layer.is_some_and(|layer| Some(layer + 1) == graph.nodes[node].layer) {
                    return Some(source_port);
                }
            } else if source_layer != graph.nodes[node].layer {
                source = Some(source_port);
            }
        }
    }
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relations_transitive_closure_across_bitset_word_boundaries() {
        for count in [63usize, 64, 65, 129] {
            let mut relations = Relations::default();
            // Use sparse, non-contiguous graph IDs to exercise SlotTable hashing and growth.
            let ids: Vec<usize> = (0..count).map(|i| i * 17 + 5).collect();
            for pair in ids.windows(2) {
                relations.record(pair[1], pair[0]);
            }
            for i in 0..count {
                for j in (i + 1)..count {
                    assert_eq!(
                        relations.known_order(ids[j], ids[i]),
                        Some(Ordering::Greater),
                        "count={count}, i={i}, j={j}"
                    );
                    assert_eq!(
                        relations.known_order(ids[i], ids[j]),
                        Some(Ordering::Less),
                        "count={count}, i={i}, j={j}"
                    );
                }
            }
            // Unrelated ID remains unknown.
            assert_eq!(relations.known_order(ids[0], 999_999), None);
        }
    }
}
