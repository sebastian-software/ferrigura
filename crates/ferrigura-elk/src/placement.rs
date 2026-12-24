//! A node placement of the caller's, in place of ELK's own. Not ported from ELK.
//!
//! ELK Layered decides the layers of the nodes and their order, then where each node stands along
//! its layer, then the routes. [`layout_with`] lets the caller decide the middle step: where a graph
//! uses the network simplex placement, it hands a [`Placement`] the layers as plain data and takes
//! the places back. ELK's placement runs first, unless the caller's can do without it
//! ([`Placement::runs_unplaced`]). The placement itself is the caller's code and lives outside this
//! crate, which stays a port.

use std::cell::RefCell;

use crate::common::networksimplex::{NEdge, NGraph, NNode, NetworkSimplex};
use crate::core::data::enums::{NodeType, PortSide};
use crate::layered::lgraph::LGraph;
use crate::layered::options;
use crate::layered::p4nodes::bk::access::{is_in_layer_edge, is_self_loop};
use crate::layered::spacings;
use crate::{Layout, LayoutError, json};

thread_local! {
    /// The placement of the layout that runs on this thread, if it has one.
    static PLACEMENT: RefCell<Option<Box<dyn Placement>>> = const { RefCell::new(None) };
}

/// Decides where the nodes of a layered graph stand along their layers.
pub trait Placement {
    /// Sets [`Node::place`] of the nodes, and [`Port::at`] of the ports it moves. The order of the
    /// nodes in a layer and their least distances ([`Node::gap`]) hold: a result that breaks them
    /// is dropped, and the graph keeps ELK's placement.
    fn place(&self, layers: &mut Layers);

    /// Whether [`Self::place`] can do without the places of ELK's node placement: then it may run
    /// before that placement, on layers that are not [`Layers::placed`], and ELK computes its places
    /// only for the graphs whose result breaks the least distances.
    fn runs_unplaced(&self) -> bool {
        false
    }

    /// Share a single layer gap across the two sides of an edge-label layer.
    /// Layers containing actual nodes always keep their normal spacing.
    fn share_label_gap(&self) -> bool {
        false
    }

    /// Use Brandes & Koepf in place of network simplex and skip the caller's refinement.
    /// The counts include dummies and segments that ELK adds for edge labels and long edges.
    /// They conservatively include detached edges such as self-loops still in the arena.
    fn use_brandes_koepf(&self, _layered_nodes: usize, _layered_edges: usize) -> bool {
        false
    }
}

/// What a node of a layer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A node of the graph.
    Node,
    /// The place where a long edge passes a layer.
    Bend,
    /// The label of an edge, which takes room in a layer of its own.
    Label,
    /// The port of the graph around this one, for an edge that leaves it.
    Border,
}

/// The side of a node a port is on, along the flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    /// Towards the layer before.
    Before,
    /// Towards the layer after.
    After,
}

/// A node of a layer.
#[derive(Debug, Clone)]
pub struct Node {
    pub kind: Kind,
    /// Its size along the layer.
    pub size: f64,
    /// Where it starts along the layer.
    pub place: f64,
    /// The least distance of its place from the place of the node before it in the layer, 0 for
    /// the first.
    pub gap: f64,
    /// Its ports, as indices into [`Layers::ports`].
    pub ports: Vec<usize>,
}

/// A port: where edges meet a node.
#[derive(Debug, Clone)]
pub struct Port {
    /// Its node, as an index into [`Layers::nodes`].
    pub node: usize,
    pub side: Side,
    /// Where its edges meet the node along the layer, from the node's place.
    pub at: f64,
    /// Its edges, as indices into [`Layers::edges`].
    pub edges: Vec<usize>,
    /// Whether an edge continues from it into the node's own graph: the port of a group that an
    /// edge crosses. The inner layout has placed the edge's way on, so the port stays.
    pub inside: bool,
}

/// An edge between two layers.
#[derive(Debug, Clone, Copy)]
pub struct Edge {
    /// The port it leaves, as an index into [`Layers::ports`].
    pub source: usize,
    /// The port it enters.
    pub target: usize,
    /// Whether it runs against its direction in the diagram: the layout turned it around to break
    /// a cycle.
    pub reversed: bool,
}

/// A layered graph between its node placement and its edge routing, as plain data.
#[derive(Debug, Clone)]
pub struct Layers {
    /// The layers along the flow, each with its nodes in order, as indices into `nodes`.
    pub layers: Vec<Vec<usize>>,
    pub nodes: Vec<Node>,
    /// The ports that have an edge between two layers.
    pub ports: Vec<Port>,
    /// The edges between two layers. A self-loop is not among them.
    pub edges: Vec<Edge>,
    /// Whether the nodes have the places of ELK's placement. Where they have not, the distance of
    /// two nodes of a layer is a lower bound of their distance in ELK's placement, and the places of
    /// nodes of different layers have no relation.
    pub placed: bool,
    /// The effort the graph asks of the network simplex method (`elk.layered.thoroughness`).
    thoroughness: i32,
}

impl Layers {
    /// Layers built by hand, as a placement's tests build them, with the effort of ELK's default
    /// thoroughness.
    #[must_use]
    pub fn new(
        layers: Vec<Vec<usize>>,
        nodes: Vec<Node>,
        ports: Vec<Port>,
        edges: Vec<Edge>,
    ) -> Self {
        Self {
            layers,
            nodes,
            ports,
            edges,
            placed: true,
            thoroughness: 7,
        }
    }

    /// How far the source end of an edge is past its target end along the layer.
    #[must_use]
    pub fn step(&self, edge: usize) -> f64 {
        let (source, target) = (
            &self.ports[self.edges[edge].source],
            &self.ports[self.edges[edge].target],
        );
        (self.nodes[source.node].place + source.at) - (self.nodes[target.node].place + target.at)
    }

    /// The places at which the weighted lengths of the steps of the edges are least, with the
    /// order and the least distances of the nodes kept: the network simplex method on the graph
    /// that ELK's own placement builds, with the caller's weight for each edge of [`Self::edges`].
    /// If this optional refinement fails, keep the current positions.
    #[must_use]
    pub fn solve(&self, weights: &[f64]) -> Vec<f64> {
        if self.edges.is_empty()
            && let Some(places) = self.stack()
        {
            return places;
        }
        self.solve_network(weights)
    }

    /// [`Self::solve`] by the network simplex method, whatever the edges.
    fn solve_network(&self, weights: &[f64]) -> Vec<f64> {
        let mut network = NGraph::with_capacity(
            self.nodes.len() + self.edges.len(),
            self.nodes.len() + 2 * self.edges.len(),
        );
        let mut rep = vec![usize::MAX; self.nodes.len()];
        for members in &self.layers {
            for (index, &node) in members.iter().enumerate() {
                rep[node] = network.add_node(NNode::new());
                if index > 0 {
                    let mut apart = NEdge::new(rep[members[index - 1]], rep[node]);
                    apart.weight = 0.0;
                    apart.delta = self.nodes[node].gap as i32;
                    network.add_edge(apart);
                }
            }
        }
        for (edge, weight) in self.edges.iter().zip(weights) {
            let (source, target) = (&self.ports[edge.source], &self.ports[edge.target]);
            let between = network.add_node(NNode::new());
            for (end, delta) in [
                (source.node, (target.at - source.at).max(0.0)),
                (target.node, (source.at - target.at).max(0.0)),
            ] {
                let mut pull = NEdge::new(between, rep[end]);
                pull.weight = *weight;
                pull.delta = delta as i32;
                network.add_edge(pull);
            }
        }
        network.make_connected();
        let limit = self.thoroughness.wrapping_mul(network.nodes().len() as i32);
        if NetworkSimplex::for_graph(&mut network)
            .with_iteration_limit(limit)
            .with_balancing(false)
            .execute()
            .is_err()
        {
            return self.nodes.iter().map(|node| node.place).collect();
        }
        rep.iter()
            .map(|&node| {
                if node == usize::MAX {
                    0.0
                } else {
                    f64::from(network.node(node).layer)
                }
            })
            .collect()
    }

    /// The places that [`Self::solve`] finds for layers without an edge between them: every layer
    /// starts at 0, and its nodes keep their least distances. `None` for a distance below zero or
    /// one that does not fit the solver's integers.
    fn stack(&self) -> Option<Vec<f64>> {
        let mut places = vec![0.0; self.nodes.len()];
        for members in &self.layers {
            let mut place = 0_i32;
            for &node in members.iter().skip(1) {
                let gap = self.nodes[node].gap as i32;
                place = place.checked_add(gap).filter(|_| gap >= 0)?;
                places[node] = f64::from(place);
            }
        }
        Some(places)
    }

    /// Puts the nodes of each layer as close together as ELK's placement can. That one keeps the
    /// sizes, margins and spacings that make up a gap, but may round their sum another way.
    fn pack(&mut self) {
        self.placed = false;
        for members in &self.layers {
            let mut place = 0.0;
            for &node in members {
                place += self.nodes[node].gap - 2.0;
                self.nodes[node].place = place;
            }
        }
    }

    /// Whether the lengths of this graph are so small that the network simplex method computes them
    /// exactly: its costs have no negative weight, so it then finds a solution for any weights.
    fn is_small(&self) -> bool {
        let nodes = self
            .nodes
            .iter()
            .map(|node| node.gap.abs() + node.size.abs());
        let edges = self
            .edges
            .iter()
            .map(|edge| self.ports[edge.source].at.abs() + self.ports[edge.target].at.abs());
        nodes.chain(edges).sum::<f64>() < f64::from(1 << 26)
    }

    /// Whether the nodes of every layer keep their least distances.
    fn holds(&self) -> bool {
        self.nodes.iter().all(|node| node.place.is_finite())
            && self.ports.iter().all(|port| port.at.is_finite())
            && self.layers.iter().all(|members| {
                members.windows(2).all(|pair| {
                    self.nodes[pair[1]].place - self.nodes[pair[0]].place
                        >= self.nodes[pair[1]].gap - 1e-6
                })
            })
    }
}

/// Lays out an elkjs JSON graph as [`crate::layout`] does, with the caller's node placement for
/// each graph that uses the network simplex placement. A graph with another placement
/// strategy keeps that strategy's result. The caller can also opt into Brandes & Koepf for a graph
/// through [`Placement::use_brandes_koepf`].
///
/// # Errors
///
/// Returns an error if the graph cannot be imported or laid out.
pub fn layout_with<P: Placement + 'static>(
    graph: &json::JsonNode,
    logging: bool,
    placement: P,
) -> Result<Layout, LayoutError> {
    struct Reset(Option<Box<dyn Placement>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            PLACEMENT.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(PLACEMENT.with(|cell| cell.borrow_mut().replace(Box::new(placement))));
    crate::layout(graph, logging)
}

/// Like [`layout_with`], taking ownership of the graph and skipping trace collection.
///
/// # Errors
///
/// Returns an error if the graph cannot be imported or laid out.
pub fn layout_graph_with_owned<P: Placement + 'static>(
    graph: json::JsonNode,
    placement: P,
) -> Result<json::JsonNode, LayoutError> {
    struct Reset(Option<Box<dyn Placement>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            PLACEMENT.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let _reset = Reset(PLACEMENT.with(|cell| cell.borrow_mut().replace(Box::new(placement))));
    crate::layout_graph_owned(graph)
}

/// Whether the caller wants a label-only layer to share one gap.
pub(crate) fn share_label_gap() -> bool {
    PLACEMENT.with(|cell| cell.borrow().as_ref().is_some_and(|p| p.share_label_gap()))
}

/// Whether the caller chooses Brandes & Koepf for this graph after layering.
pub(crate) fn use_brandes_koepf(graph: &LGraph) -> bool {
    PLACEMENT.with(|cell| {
        cell.borrow().as_ref().is_some_and(|placement| {
            placement.use_brandes_koepf(graph.nodes.len(), graph.edges.len())
        })
    })
}

/// Runs the placement of the layout on this thread on a graph whose nodes ELK has placed. A graph
/// with an edge inside a layer, or with a dummy the view has no kind for, keeps its placement.
pub(crate) fn run(graph: &mut LGraph) {
    PLACEMENT.with(|cell| {
        if let Some(placement) = cell.borrow().as_deref()
            && let Some(view) = view(graph)
        {
            apply(graph, placement, view);
        }
    });
}

/// Runs the placement of the layout on this thread as [`run`] does, on a graph whose nodes ELK has
/// not placed. Returns whether the nodes have their places: not where there is no placement, where
/// it does not run without ELK's places, or where the graph would keep them.
pub(crate) fn run_unplaced(graph: &mut LGraph) -> bool {
    PLACEMENT.with(|cell| {
        let placement = cell.borrow();
        let Some(placement) = placement.as_deref() else {
            return false;
        };
        let Some(mut view) = view(graph) else {
            return false;
        };
        if !placement.runs_unplaced() || !view.0.is_small() {
            return false;
        }
        view.0.pack();
        apply(graph, placement, view)
    })
}

/// Places the view of a graph and writes the places back, unless they break the least distances.
fn apply(
    graph: &mut LGraph,
    placement: &dyn Placement,
    (mut layers, nodes, ports): (Layers, Vec<usize>, Vec<usize>),
) -> bool {
    placement.place(&mut layers);
    if !layers.holds() {
        return false;
    }
    for (index, &node) in nodes.iter().enumerate() {
        graph.nodes[node].position.y = layers.nodes[index].place;
    }
    for (index, &port) in ports.iter().enumerate() {
        graph.ports[port].position.y = layers.ports[index].at - graph.ports[port].anchor.y;
    }
    true
}

/// The graph as plain data, with the nodes and the ports of the graph that its nodes and ports
/// stand for.
fn view(graph: &LGraph) -> Option<(Layers, Vec<usize>, Vec<usize>)> {
    let cached_spacings = spacings::Spacings::for_graph(graph);
    let mut node_of = Vec::new();
    let mut index_of_node = vec![usize::MAX; graph.nodes.len()];
    let mut nodes = Vec::new();
    let mut layers = Vec::new();
    for members in &graph.layers {
        let mut layer = Vec::new();
        for (index, &node) in members.iter().enumerate() {
            let this = &graph.nodes[node];
            let kind = match this.node_type {
                NodeType::NORMAL => Kind::Node,
                NodeType::LONG_EDGE => Kind::Bend,
                NodeType::LABEL => Kind::Label,
                NodeType::EXTERNAL_PORT => Kind::Border,
                NodeType::NORTH_SOUTH_PORT | NodeType::BREAKING_POINT => return None,
            };
            let gap = if index == 0 {
                0.0
            } else {
                let before = &graph.nodes[members[index - 1]];
                (before.size.y
                    + before.margin.bottom
                    + cached_spacings.vertical(before, this)
                    + this.margin.top)
                    .ceil()
            };
            index_of_node[node] = nodes.len();
            layer.push(nodes.len());
            node_of.push(node);
            nodes.push(Node {
                kind,
                size: this.size.y,
                place: this.position.y,
                gap,
                ports: Vec::new(),
            });
        }
        layers.push(layer);
    }

    let mut port_of = Vec::new();
    let mut index_of_port = vec![usize::MAX; graph.ports.len()];
    let mut ports: Vec<Port> = Vec::new();
    let mut edges = Vec::new();
    for (edge, ends) in graph.edges.iter().enumerate() {
        if is_self_loop(graph, edge) {
            continue;
        }
        let (from, to) = (graph.ports[ends.source].node, graph.ports[ends.target].node);
        if index_of_node[from] == usize::MAX || index_of_node[to] == usize::MAX {
            continue;
        }
        if is_in_layer_edge(graph, edge) {
            return None;
        }
        let mut end = |port: usize| -> Option<usize> {
            if index_of_port[port] == usize::MAX {
                let side = match graph.ports[port].side {
                    PortSide::WEST => Side::Before,
                    PortSide::EAST => Side::After,
                    _ => return None,
                };
                let node = index_of_node[graph.ports[port].node];
                index_of_port[port] = ports.len();
                nodes[node].ports.push(ports.len());
                port_of.push(port);
                ports.push(Port {
                    node,
                    side,
                    at: graph.ports[port].position.y + graph.ports[port].anchor.y,
                    edges: Vec::new(),
                    inside: graph.ports[port].inside_connections,
                });
            }
            Some(index_of_port[port])
        };
        let (source, target) = (end(ends.source)?, end(ends.target)?);
        ports[source].edges.push(edges.len());
        ports[target].edges.push(edges.len());
        edges.push(Edge {
            source,
            target,
            reversed: ends.reversed,
        });
    }
    let thoroughness = graph.properties.int_with_default(options::THOROUGHNESS);
    Some((
        Layers {
            layers,
            nodes,
            ports,
            edges,
            placed: true,
            thoroughness,
        },
        node_of,
        port_of,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_without_edges_stack_as_the_network_simplex_method_places_them() {
        let mut state = 3u64;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        // Up to 60 nodes: from 40 on, the solver takes the leaves off first.
        for _ in 0..200 {
            let mut nodes = Vec::new();
            let mut layers = vec![Vec::new(); 1 + random(4) as usize];
            for _ in 0..random(60) {
                let layer = random(layers.len() as u64) as usize;
                let gap = if layers[layer].is_empty() {
                    0.0
                } else {
                    random(300) as f64
                };
                layers[layer].push(nodes.len());
                nodes.push(Node {
                    kind: Kind::Node,
                    size: 0.0,
                    place: 0.0,
                    gap,
                    ports: Vec::new(),
                });
            }
            let layers = Layers::new(layers, nodes, Vec::new(), Vec::new());
            assert_eq!(layers.stack(), Some(layers.solve_network(&[])));
        }
    }
}
