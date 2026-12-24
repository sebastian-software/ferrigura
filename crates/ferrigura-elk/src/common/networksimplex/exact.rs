//! The exchanges of a run whose weights are all integers, with the choices of Java's
//! `NetworkSimplex.exchange`. Not ported from ELK.
//! SPDX-License-Identifier: EPL-2.0
//!
//! An exchange works on the cycle that the entering edge closes and on the smaller of the two
//! components that the leaving edge joins (Gansner et al., section 2.4), so the tree is kept in a
//! form that gives both without a look at the edges beside them: each node knows its parent, its
//! children and the size of its subtree. The nodes and the edges are numbered by their internal
//! ids. The outgoing edges of a node have consecutive ids.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::{FUZZY_ST_ZERO, NetworkSimplex, no_entering_edge};
use crate::LayoutError;

/// Sentinel for an absent node or edge.
const NONE: u32 = u32::MAX;

/// A node of the graph and of the rooted spanning tree.
#[derive(Clone)]
struct Node {
    layer: i32,
    /// The parent in the tree and the tree edge to it; [`NONE`] for the root.
    parent: u32,
    parent_edge: u32,
    /// The children, as a doubly linked list in no particular order.
    first_child: u32,
    next: u32,
    previous: u32,
    /// The number of nodes in the subtree.
    size: u32,
    /// The exchange that last had this node in the smaller component.
    mark: u32,
}

#[derive(Clone)]
struct Edge {
    source: u32,
    target: u32,
    delta: i32,
    in_tree: bool,
}

/// The state of the exchanges of one run.
struct Tree {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    root: u32,
    /// Where the outgoing edges of each node start among the edges.
    outgoing: Vec<u32>,
    /// The incoming edges of all nodes, and where those of each node start.
    incoming: Vec<u32>,
    incoming_start: Vec<u32>,
    cutvalue: Vec<f64>,
    /// When each edge last joined the tree: Java searches the leaving edge in this order.
    joined: Vec<u64>,
    joins: u64,
    /// The tree edges with a negative cut value, as `(joined, edge)`. An entry whose edge has left
    /// the tree or has no negative cut value any more is dropped when it comes up.
    negative: BinaryHeap<Reverse<(u64, u32)>>,
    /// The nodes of the smaller component of the current exchange.
    small: Vec<u32>,
    epoch: u32,
    /// How far Java's layers are past the layers here, where an exchange moved the head component
    /// instead of the tail.
    drift: i32,
}

/// Exchanges tree edges until no tree edge has a negative cut value or the iteration limit is
/// reached, and writes Java's layers, to the bit, into the graph.
pub(super) fn exchange_all(simplex: &mut NetworkSimplex<'_>) -> Result<(), LayoutError> {
    let mut negative = BinaryHeap::new();
    let mut current = simplex.tree_edges.head;
    while current != super::NONE {
        if simplex.cutvalue[current] < FUZZY_ST_ZERO {
            negative.push(Reverse((simplex.tree_edges.seq[current], current as u32)));
        }
        current = simplex.tree_edges.next[current];
    }
    if negative.is_empty() {
        return Ok(());
    }
    let mut tree = Tree::new(simplex, negative);
    let mut iter = 0;
    while iter < simplex.iteration_limit
        && let Some(leave) = tree.leave_edge()
    {
        tree.exchange(leave)?;
        iter += 1;
    }
    for (&node, state) in simplex.graph.node_order.iter().zip(&tree.nodes) {
        simplex.graph.nodes[node].layer = state.layer.wrapping_add(tree.drift);
    }
    Ok(())
}

impl Tree {
    /// The tight tree of `simplex` with its cut values, rooted at the first node.
    fn new(simplex: &mut NetworkSimplex<'_>, negative: BinaryHeap<Reverse<(u64, u32)>>) -> Self {
        let graph = &*simplex.graph;
        let count = graph.node_order.len();
        let mut nodes = Vec::with_capacity(count);
        let mut outgoing = Vec::with_capacity(count + 1);
        let mut incoming = Vec::with_capacity(simplex.edges.len());
        let mut incoming_start = Vec::with_capacity(count + 1);
        let mut out = 0;
        for &node in &graph.node_order {
            let node = &graph.nodes[node];
            nodes.push(Node {
                layer: node.layer,
                parent: NONE,
                parent_edge: NONE,
                first_child: NONE,
                next: NONE,
                previous: NONE,
                size: 1,
                mark: 0,
            });
            outgoing.push(out);
            out += node.outgoing.len() as u32;
            incoming_start.push(incoming.len() as u32);
            incoming.extend(
                node.incoming
                    .iter()
                    .map(|&edge| graph.edges[edge].internal_id as u32),
            );
        }
        outgoing.push(out);
        incoming_start.push(incoming.len() as u32);
        let edges = simplex
            .edges
            .iter()
            .map(|&edge| {
                let edge = &graph.edges[edge];
                Edge {
                    source: graph.nodes[edge.source].internal_id as u32,
                    target: graph.nodes[edge.target].internal_id as u32,
                    delta: edge.delta,
                    in_tree: edge.tree_edge,
                }
            })
            .collect();
        let mut tree = Tree {
            nodes,
            edges,
            root: 0,
            outgoing,
            incoming,
            incoming_start,
            cutvalue: std::mem::take(&mut simplex.cutvalue),
            joined: std::mem::take(&mut simplex.tree_edges.seq),
            joins: simplex.tree_edges.count,
            negative,
            small: Vec::with_capacity(count),
            epoch: 0,
            drift: 0,
        };
        tree.hang_nodes();
        tree
    }

    /// The incoming edges of a node.
    fn incoming(&self, node: u32) -> &[u32] {
        let start = self.incoming_start[node as usize] as usize;
        let end = self.incoming_start[node as usize + 1] as usize;
        &self.incoming[start..end]
    }

    /// The outgoing edges of a node.
    fn outgoing(&self, node: u32) -> std::ops::Range<u32> {
        self.outgoing[node as usize]..self.outgoing[node as usize + 1]
    }

    /// Hangs the nodes from the root along the tree edges, and counts the subtrees.
    fn hang_nodes(&mut self) {
        let mut order = std::mem::take(&mut self.small);
        order.push(self.root);
        let mut next = 0;
        while let Some(&node) = order.get(next) {
            next += 1;
            let above = self.nodes[node as usize].parent_edge;
            let hang = |tree: &mut Self, order: &mut Vec<u32>, edge: u32, child: u32| {
                if edge != above && tree.edges[edge as usize].in_tree {
                    tree.link(child, node, edge);
                    order.push(child);
                }
            };
            for edge in self.outgoing(node) {
                let child = self.edges[edge as usize].target;
                hang(self, &mut order, edge, child);
            }
            for index in 0..self.incoming(node).len() {
                let edge = self.incoming(node)[index];
                let child = self.edges[edge as usize].source;
                hang(self, &mut order, edge, child);
            }
        }
        for &node in order[1..].iter().rev() {
            let Node { parent, size, .. } = self.nodes[node as usize];
            self.nodes[parent as usize].size += size;
        }
        self.small = order;
    }

    /// Makes `child` a child of `parent` through the tree edge `edge`.
    fn link(&mut self, child: u32, parent: u32, edge: u32) {
        let next = std::mem::replace(&mut self.nodes[parent as usize].first_child, child);
        let node = &mut self.nodes[child as usize];
        node.parent = parent;
        node.parent_edge = edge;
        node.next = next;
        node.previous = NONE;
        if next != NONE {
            self.nodes[next as usize].previous = child;
        }
    }

    /// Takes `child` out of the list of its parent's children.
    fn unlink(&mut self, child: u32) {
        let Node {
            parent,
            next,
            previous,
            ..
        } = self.nodes[child as usize];
        if previous == NONE {
            self.nodes[parent as usize].first_child = next;
        } else {
            self.nodes[previous as usize].next = next;
        }
        if next != NONE {
            self.nodes[next as usize].previous = previous;
        }
    }

    /// Java `leaveEdge()`: the tree edge with a negative cut value that joined the tree first.
    fn leave_edge(&mut self) -> Option<u32> {
        while let Some(&Reverse((joined, edge))) = self.negative.peek() {
            let index = edge as usize;
            if self.edges[index].in_tree
                && self.joined[index] == joined
                && self.cutvalue[index] < FUZZY_ST_ZERO
            {
                return Some(edge);
            }
            self.negative.pop();
        }
        None
    }

    /// Lists the nodes of the subtree of `start` in [`Self::small`], without the subtree of
    /// `except`, and marks them.
    fn collect(&mut self, start: u32, except: u32) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            for node in &mut self.nodes {
                node.mark = 0;
            }
            self.epoch = 1;
        }
        self.small.clear();
        self.small.push(start);
        let mut next = 0;
        while let Some(&node) = self.small.get(next) {
            next += 1;
            let node = &mut self.nodes[node as usize];
            node.mark = self.epoch;
            let mut child = node.first_child;
            while child != NONE {
                if child != except {
                    self.small.push(child);
                }
                child = self.nodes[child as usize].next;
            }
        }
    }

    /// Whether a node is in the component that [`Self::collect`] listed.
    fn in_small(&self, node: u32) -> bool {
        self.nodes[node as usize].mark == self.epoch
    }

    /// `target.layer - source.layer - delta`.
    fn slack(&self, edge: &Edge) -> i32 {
        self.nodes[edge.target as usize]
            .layer
            .wrapping_sub(self.nodes[edge.source as usize].layer)
            .wrapping_sub(edge.delta)
    }

    /// Java `enterEdge(leave)`: the non-tree edge from the head to the tail component of the
    /// leaving edge with the least slack, and of those the first in edge order. Every such edge
    /// meets the smaller component, at its target when that one is the tail.
    fn enter_edge(&self, small_is_tail: bool) -> Option<(i32, u32)> {
        let mut best: Option<(i32, u32)> = None;
        let mut consider = |id: u32| {
            let edge = &self.edges[id as usize];
            let other = if small_is_tail {
                edge.source
            } else {
                edge.target
            };
            if edge.in_tree || self.in_small(other) {
                return;
            }
            let key = (self.slack(edge), id);
            if best.is_none_or(|best| key < best) {
                best = Some(key);
            }
        };
        for &node in &self.small {
            if small_is_tail {
                self.incoming(node).iter().copied().for_each(&mut consider);
            } else {
                self.outgoing(node).for_each(&mut consider);
            }
        }
        best
    }

    /// One exchange, Java's `enterEdge` and `exchange` with the same choices. The tree edges on
    /// the cycle that the entering edge closes change their cut value by the cut value of `leave`,
    /// the entering edge takes its negation, and the smaller component moves.
    fn exchange(&mut self, leave: u32) -> Result<(), LayoutError> {
        let leaving = self.edges[leave as usize].clone();
        // The end of `leave` whose subtree is one of the two components.
        let below_is_source = self.nodes[leaving.source as usize].parent_edge == leave;
        let below = if below_is_source {
            leaving.source
        } else {
            leaving.target
        };
        let moved = self.nodes[below as usize].size;
        let below_is_small = moved as usize <= self.nodes.len() - moved as usize;
        if below_is_small {
            self.collect(below, NONE);
        } else {
            self.collect(self.root, below);
        }
        // The component below is the tail when its end of `leave` is the source.
        let small_is_tail = below_is_small == below_is_source;
        let (slack, enter) = self
            .enter_edge(small_is_tail)
            .ok_or_else(no_entering_edge)?;
        let entering = self.edges[enter as usize].clone();
        let (hanging, holder) = if self.in_small(entering.source) == below_is_small {
            (entering.source, entering.target)
        } else {
            (entering.target, entering.source)
        };

        // The cycle: the paths from both ends of `enter` up to the lowest node above both. The
        // subtree of a node is smaller than its parent's, so of two nodes the one with the smaller
        // subtree is not above the other. An edge of the cycle counts `enter` as running with it
        // where `enter` leaves the part of the tree below the edge at the edge's source.
        let leave_value = self.cutvalue[leave as usize];
        let (mut from_hanging, mut from_holder) = (hanging, holder);
        let mut below_passed = false;
        while from_hanging != from_holder {
            let on_hanging =
                self.nodes[from_hanging as usize].size <= self.nodes[from_holder as usize].size;
            let at = if on_hanging {
                &mut from_hanging
            } else {
                &mut from_holder
            };
            let node = *at;
            *at = self.nodes[node as usize].parent;
            let edge = self.nodes[node as usize].parent_edge;
            if edge != leave {
                let end = if on_hanging { hanging } else { holder };
                let with = (self.edges[edge as usize].source == node) == (end == entering.source);
                self.add_to_cutvalue(edge, if with { leave_value } else { -leave_value });
            }
            // The subtree of `below` leaves the nodes above it and joins those above `holder`.
            if !on_hanging {
                self.nodes[node as usize].size += moved;
            } else if below_passed {
                self.nodes[node as usize].size -= moved;
            }
            below_passed |= node == below;
        }
        // The subtree of `below` hangs from `enter`: the edges on the way from `hanging` up to
        // `below` turn around.
        let (mut node, mut parent, mut edge, mut size) = (hanging, holder, enter, moved);
        loop {
            let old = self.nodes[node as usize].clone();
            self.unlink(node);
            self.link(node, parent, edge);
            self.nodes[node as usize].size = size;
            if node == below {
                break;
            }
            // What is not below `node` in the old tree is below its old parent now.
            size = moved - old.size;
            (parent, edge, node) = (node, old.parent_edge, old.parent);
        }

        self.edges[leave as usize].in_tree = false;
        self.edges[enter as usize].in_tree = true;
        self.joined[enter as usize] = self.joins;
        self.joins += 1;
        self.cutvalue[enter as usize] = 0.0;
        self.add_to_cutvalue(enter, -leave_value);

        // Java moves the tail component towards the head; moving the head component the other way
        // gives the same lengths, and the normalization the same layers.
        let shift = if small_is_tail {
            slack.wrapping_neg()
        } else {
            self.drift = self.drift.wrapping_sub(slack);
            slack
        };
        for &node in &self.small {
            let layer = &mut self.nodes[node as usize].layer;
            *layer = layer.wrapping_add(shift);
        }
        Ok(())
    }

    /// Adds `change` to the cut value of a tree edge, and keeps [`Self::negative`] in step.
    fn add_to_cutvalue(&mut self, edge: u32, change: f64) {
        let index = edge as usize;
        let old = self.cutvalue[index];
        let new = old + change;
        self.cutvalue[index] = new;
        if old >= FUZZY_ST_ZERO && new < FUZZY_ST_ZERO {
            self.negative.push(Reverse((self.joined[index], edge)));
        }
    }
}
