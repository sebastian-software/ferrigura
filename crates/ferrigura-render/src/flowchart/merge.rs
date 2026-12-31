//! Merged edges of the default rendering (`docs/diagrams/flowchart.md#merged-edges`): the edges
//! that meet one side of a node alike run together. The edges into a side join into one line with
//! one arrowhead; the edges out of a side leave as one line and split later.
//!
//! The layout does the merging. Before it, the edges of a node that end at it alike become a
//! group ([`groups`]), and each group gets one port of the node that all its edges name
//! ([`share_ports`]). ELK then routes the edges of a port as one hyperedge: their long edge dummies
//! merge, and the router gives them one shared segment with junction points. Every other step of
//! the layout, the node placement of [`super::placement`] among them, sees one port where it saw
//! one per edge. Groups that chain into a line claiming connections the diagram does not have
//! are broken up ([`truthful`]), and siblings that the shared port leaves to chance go back into
//! the order of the text after the layout ([`restore_ends`]).
//!
//! The drawing keeps one path per edge, so each edge keeps its id, its classes, its styles and its
//! accessibility text. Where the routes of a group run on one line, one member, the lead, draws
//! it and keeps the arrowhead; every other member stops where it meets a line already drawn
//! ([`join`]): at a turn onto that line, the path ends where its rounded corner ends, so the join
//! rounds as a corner does ([`Edge::joins`]).
//!
//! TALA runs edges together on its own, and only this last step applies there: the edges that are
//! alike and that TALA leads into one point of a node, or out of one, draw the line they share once,
//! and no route moves (`join_routed`).
//!
//! An edge is a member where it carries no label, is visible, and connects two nodes that are
//! not groups, outside any cycle: ELK would turn a cyclic edge around and give it the other end of
//! its port. Two edges between the same two nodes keep their own ports, as do edges that differ
//! in their line, their classes, their styles or the arrowhead at that end.

use std::collections::{HashMap, HashSet};

use ferrigura_elk::json::{JsonNode, JsonPort, LayoutOptions};
use serde_json::Value as Json;

use crate::state::notes::is_connector;
use crate::unified::Config;
use crate::unified::data::{Edge, LayoutData, Node};
use crate::unified::geom::Point;
use crate::unified::{markers, shapes, terminal};

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// The room a shared port into a node keeps beyond the room of a turn, so that a rounded join
/// ends clear of the arrowhead.
const JOIN_ROOM: f64 = 12.0;

/// The margin ELK keeps around the ports of a side (`PORTS_SURROUNDING_MARGIN` of the drawing).
const SPREAD_MARGIN: f64 = 12.0;

/// The shortest run between two turns that an edge shares with a drawn line. On a shorter one the
/// drawn line has either left the run to round its next corner, or rounds a corner too small for
/// an edge that turns only once.
const SHARED_RUN: f64 = 12.0;

/// How far into the rounding of a turn a line is still on its run: less than half a pixel beside it.
const ON_ROUNDING: f64 = 4.0;

/// The length of a marker that [`JOIN_ROOM`] has room for: an arrowhead's.
const ARROW_LENGTH: f64 = 10.0;

/// Whether a diagram's edges merge in this view: in the default look, unless `elk.mergeEdges`
/// is `false`. The classic and hand-drawn looks leave the option to ELK, as Mermaid does.
#[must_use]
pub(crate) fn wanted(config: &Config<'_>) -> bool {
    config.globals.look == "neo" && config.section.elk.merge_edges != Some(false)
}

/// The edges that share a port: the ones that meet `node` alike, into it with `incoming`, or out
/// of it. Indices into the layout data's edges, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub node: String,
    pub incoming: bool,
    pub edges: Vec<usize>,
}

/// The groups of a diagram's edges, by node and end, in the order of their first edges. A group
/// has two members at least.
#[must_use]
pub(crate) fn groups(data: &LayoutData) -> Vec<Group> {
    if data.edges.len() < 2 {
        return Vec::new();
    }
    let graph = &Numbered::of(data);
    let alone = graph.edges_without_twin();
    let cyclic = graph.cyclic_edges();
    // The bar of a fork or a join stands for several lines, which it draws one by one.
    let bars = graph.shaped(data, shapes::is_fork_or_join);
    let choices = graph.shaped(data, shapes::is_choice);
    let relations = relations(data);
    let mut ends: Vec<NodeEnd> = Vec::with_capacity(2 * data.edges.len());
    for (index, edge) in data.edges.iter().enumerate() {
        let (start, end) = graph.edges[index];
        let eligible = start != end
            && graph.leaf[start]
            && graph.leaf[end]
            && alone[index]
            && !cyclic[index]
            && terminal::texts(edge).next().is_none()
            && !is_connector(edge)
            && edge.thickness != "invisible"
            && edge.label.trim().is_empty()
            && !(relations && is_generalization(edge));
        if eligible {
            let both = [(start, true, index), (end, false, index)];
            ends.extend(both.into_iter().filter(|&(node, ..)| !bars[node]));
        }
    }
    let mut groups = alike_groups(data, ends);
    // The branches of a choice run together only where all of them are alike. Else each branch
    // without a guard shows as one of its own.
    let whole = |group: &Group| {
        let (node, _) = graph.edges[group.edges[0]];
        group.incoming || !choices[node] || group.edges.len() == graph.leaving(data, node)
    };
    groups.retain(whole);
    let mut groups = truthful(graph, groups);
    groups.retain(whole);
    groups
}

/// Draws the line that alike edges share under TALA once ([`join`]). TALA's router decides which edges
/// run together, so any alike edges can share a line, those with a label and those on a cycle too. An
/// edge that TALA draws as one curve has no part to share.
///
/// A chain of groups that connects each of its sources to each of its targets is one line, as in
/// the ELK layout ([`truthful`]). The groups of any other chain keep a line each, so that two of its
/// edges that cross hop over one another instead of forking.
pub(crate) fn join_routed(data: &mut LayoutData) {
    let graph = &Numbered::of(data);
    let mut ends: Vec<NodeEnd> = Vec::with_capacity(2 * data.edges.len());
    for (index, edge) in data.edges.iter().enumerate() {
        let (start, end) = graph.edges[index];
        if start != end && edge.thickness != "invisible" && !edge.cubic_route {
            ends.extend([(start, true, index), (end, false, index)]);
        }
    }
    let groups = alike_groups(data, ends);
    let mut lines = chains(&groups, graph.edges.len());
    for members in chained(&groups, graph.edges.len()) {
        if !connects_all(graph, &groups, &members) {
            for at in members {
                lines[at] = at;
            }
        }
    }
    join_on(&mut data.edges, &groups, &lines, simplify);
}

/// An end of an edge: its node, whether the edge leaves there, and the edge. In order, the ends that
/// meet a node on one side stand together.
type NodeEnd = (usize, bool, usize);

/// Whether the edges are the relations of a class or an ER diagram.
fn relations(data: &LayoutData) -> bool {
    matches!(data.diagram_type.as_str(), markers::CLASS | markers::ER)
}

/// The groups of the edges that meet a node alike at `ends`.
fn alike_groups(data: &LayoutData, mut ends: Vec<NodeEnd>) -> Vec<Group> {
    let relations = relations(data);
    ends.sort_unstable();
    let mut groups: Vec<Group> = Vec::new();
    for side in ends.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        if side.len() < 2 {
            continue;
        }
        let (_, leaving, first) = side[0];
        let incoming = !leaving;
        let edge = &data.edges[first];
        let mut add = |edges: Vec<usize>| {
            if edges.len() > 1 {
                groups.push(Group {
                    node: if incoming { &edge.end } else { &edge.start }.clone(),
                    incoming,
                    edges,
                });
            }
        };
        if side[1..]
            .iter()
            .all(|&(_, _, other)| alike(edge, &data.edges[other], incoming, relations))
        {
            add(side.iter().map(|&(_, _, index)| index).collect());
        } else {
            let mut by_style: HashMap<String, Vec<usize>> = HashMap::new();
            for &(_, _, index) in side {
                by_style
                    .entry(style_key(&data.edges[index], incoming, relations))
                    .or_default()
                    .push(index);
            }
            by_style.into_values().for_each(&mut add);
        }
    }
    groups.sort_unstable_by_key(|group| (group.edges[0], !group.incoming));
    groups
}

/// The groups whose lines tell no lies. ELK routes the edges that share ports through one
/// another as one hyperedge, so an edge in a group at each end chains the two groups into one
/// line. That line claims every source of the chain reaches every target, which holds only where
/// the chain connects each of its sources to each of its targets. Any other chain gives each
/// edge one group at most: the larger groups first, the groups into a node before the groups
/// out of one, and a group left with fewer than two edges goes.
fn truthful(graph: &Numbered, mut groups: Vec<Group>) -> Vec<Group> {
    for mut members in chained(&groups, graph.edges.len()) {
        if connects_all(graph, &groups, &members) {
            continue;
        }
        members.sort_by_key(|&at| {
            (
                std::cmp::Reverse(groups[at].edges.len()),
                !groups[at].incoming,
                at,
            )
        });
        let mut taken: HashSet<usize> = HashSet::new();
        for at in members {
            let left = &mut groups[at].edges;
            left.retain(|edge| !taken.contains(edge));
            if left.len() > 1 {
                taken.extend(left.iter().copied());
            }
        }
    }
    groups.retain(|group| group.edges.len() > 1);
    groups
}

/// The groups of each chain of more than one.
fn chained(groups: &[Group], edges: usize) -> Vec<Vec<usize>> {
    let mut chained: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    for (at, chain) in chains(groups, edges).into_iter().enumerate() {
        chained[chain].push(at);
    }
    chained.retain(|members| members.len() > 1);
    chained
}

/// Whether the edges of the groups `members` connect each of their sources to each of their targets.
fn connects_all(graph: &Numbered, groups: &[Group], members: &[usize]) -> bool {
    // Parallel edges connect their two nodes once.
    let pairs: HashSet<(usize, usize)> = members
        .iter()
        .flat_map(|&at| &groups[at].edges)
        .map(|&edge| graph.edges[edge])
        .collect();
    let sources: HashSet<usize> = pairs.iter().map(|&(source, _)| source).collect();
    let targets: HashSet<usize> = pairs.iter().map(|&(_, target)| target).collect();
    pairs.len() == sources.len() * targets.len()
}

/// The chain of each group, by number: groups that have an edge in common are in one chain.
fn chains(groups: &[Group], edges: usize) -> Vec<usize> {
    fn root(chain: &mut [usize], mut at: usize) -> usize {
        while chain[at] != at {
            chain[at] = chain[chain[at]];
            at = chain[at];
        }
        at
    }
    let mut chain: Vec<usize> = (0..groups.len()).collect();
    let mut first_group: Vec<Option<usize>> = vec![None; edges];
    for (at, group) in groups.iter().enumerate() {
        for &edge in &group.edges {
            if let Some(other) = first_group[edge] {
                let (a, b) = (root(&mut chain, at), root(&mut chain, other));
                chain[a] = b;
            } else {
                first_group[edge] = Some(at);
            }
        }
    }
    (0..groups.len()).map(|at| root(&mut chain, at)).collect()
}

/// Whether an edge has a triangle at one of its ends. The generalizations of a class diagram have a
/// tree of their own (`crate::class::tree`).
fn is_generalization(edge: &Edge) -> bool {
    [&edge.arrow_type_start, &edge.arrow_type_end]
        .into_iter()
        .any(|arrow| arrow == "extension")
}

/// Whether two edges agree in everything [`style_key`] tells apart.
fn alike(edge: &Edge, other: &Edge, incoming: bool, relations: bool) -> bool {
    edge.thickness == other.thickness
        && edge.pattern == other.pattern
        && edge.classes == other.classes
        && edge.css_compiled_styles == other.css_compiled_styles
        && edge.style == other.style
        && (edge.arrow_type_end == other.arrow_type_end || !(incoming || relations))
        && (edge.arrow_type_start == other.arrow_type_start || (incoming && !relations))
        && edge.animate == other.animate
        && edge.animation == other.animation
        && edge.look == other.look
}

/// What must be equal for two ends to share a port: the line, the classes, the styles, the
/// animation and the arrowhead at that end. The two markers of a relation, in a class or an ER
/// diagram, together say what it is, so `relations` compares the marker of the other end too.
fn style_key(edge: &Edge, incoming: bool, relations: bool) -> String {
    let arrow = |at_end: bool, arrow| if at_end || relations { arrow } else { "" };
    [
        edge.thickness.as_str(),
        edge.pattern.as_str(),
        edge.classes.as_str(),
        &edge.css_compiled_styles.join(";"),
        &edge.style.join(";"),
        arrow(!incoming, &edge.arrow_type_start),
        arrow(incoming, &edge.arrow_type_end),
        &format!("{:?}", edge.animate),
        edge.animation.as_deref().unwrap_or(""),
        edge.look.as_str(),
    ]
    .join("\u{1}")
}

/// The nodes and the edges of a diagram by number, so that every id is looked up once. A name that
/// only a parent or the end of an edge gives has a number too.
struct Numbered {
    /// The number of each node.
    nodes: Vec<usize>,
    /// Whether each number is a node that is not a group.
    leaf: Vec<bool>,
    /// The group of each number.
    parent: Vec<Option<usize>>,
    /// The start and the end of each edge.
    edges: Vec<(usize, usize)>,
}

impl Numbered {
    fn of(data: &LayoutData) -> Self {
        fn number<'a>(
            numbers: &mut HashMap<&'a str, usize>,
            parent: &mut Vec<Option<usize>>,
            id: &'a str,
        ) -> usize {
            *numbers.entry(id).or_insert_with(|| {
                parent.push(None);
                parent.len() - 1
            })
        }
        let mut numbers: HashMap<&str, usize> = HashMap::with_capacity(data.nodes.len());
        let mut parent: Vec<Option<usize>> = Vec::with_capacity(data.nodes.len());
        let mut groups: Vec<bool> = Vec::with_capacity(data.nodes.len());
        let mut nodes: Vec<usize> = Vec::with_capacity(data.nodes.len());
        for node in &data.nodes {
            let at = number(&mut numbers, &mut parent, &node.id);
            nodes.push(at);
            if at == groups.len() {
                groups.push(node.is_group);
            } else {
                groups[at] |= node.is_group;
            }
        }
        for (node, &at) in data.nodes.iter().zip(&nodes) {
            if let Some(id) = &node.parent_id {
                let up = number(&mut numbers, &mut parent, id);
                parent[at] = Some(up);
            }
        }
        let edges = data
            .edges
            .iter()
            .map(|edge| {
                (
                    number(&mut numbers, &mut parent, &edge.start),
                    number(&mut numbers, &mut parent, &edge.end),
                )
            })
            .collect();
        let mut leaf: Vec<bool> = groups.into_iter().map(|group| !group).collect();
        leaf.resize(parent.len(), false);
        Self {
            nodes,
            leaf,
            parent,
            edges,
        }
    }

    /// Whether each number is a node of a shape that `is` tells.
    fn shaped(&self, data: &LayoutData, is: impl Fn(&Node) -> bool) -> Vec<bool> {
        let mut shaped = vec![false; self.parent.len()];
        for (node, &at) in data.nodes.iter().zip(&self.nodes) {
            shaped[at] = is(node);
        }
        shaped
    }

    /// How many edges lead from a node to another one, apart from the connector of a note. The
    /// layout runs without the self-loops and without the notes it places itself, so counting
    /// either would give it other groups than the drawing.
    fn leaving(&self, data: &LayoutData, node: usize) -> usize {
        self.edges
            .iter()
            .zip(&data.edges)
            .filter(|&(&(start, end), edge)| start == node && end != node && !is_connector(edge))
            .count()
    }

    /// Whether each edge is the only one from its start to its end.
    fn edges_without_twin(&self) -> Vec<bool> {
        let mut order: Vec<usize> = (0..self.edges.len()).collect();
        order.sort_unstable_by_key(|&index| self.edges[index]);
        let mut alone = vec![true; self.edges.len()];
        for pair in order.windows(2) {
            if self.edges[pair[0]] == self.edges[pair[1]] {
                alone[pair[0]] = false;
                alone[pair[1]] = false;
            }
        }
        alone
    }

    /// Whether each edge lies on a cycle of the graph that its nodes' lowest common group lays out,
    /// where each node stands for the child of that group that holds it. A node is the child of one
    /// group, so the graphs of all groups have no node in common and are searched as one.
    fn cyclic_edges(&self) -> Vec<bool> {
        // The two ends of each edge in the graph of its group; the same number twice for an edge
        // that has no place in one, such as an edge from a node to its own group.
        let mut chains: (Vec<usize>, Vec<usize>) = Default::default();
        let mut placed: Vec<(usize, usize)> = Vec::with_capacity(self.edges.len());
        for &(start, end) in &self.edges {
            if start == end || self.parent[start] == self.parent[end] {
                placed.push((start, end));
                continue;
            }
            self.chain(start, &mut chains.0);
            self.chain(end, &mut chains.1);
            let (from, to) = (&chains.0, &chains.1);
            let shared = from.iter().find(|id| to.contains(id));
            let below = |chain: &[usize]| match shared {
                Some(level) => chain
                    .iter()
                    .position(|id| id == level)
                    .and_then(|at| at.checked_sub(1))
                    .map(|at| chain[at]),
                None => chain.last().copied(),
            };
            placed.push(match (below(from), below(to)) {
                (Some(from), Some(to)) => (from, to),
                _ => (start, start),
            });
        }
        let component = components(self.parent.len(), &placed);
        placed
            .iter()
            .map(|&(from, to)| from != to && component[from] == component[to])
            .collect()
    }

    /// A node and the groups around it, from the inside out.
    fn chain(&self, node: usize, chain: &mut Vec<usize>) {
        chain.clear();
        chain.push(node);
        let mut current = node;
        while let Some(up) = self.parent[current] {
            if chain.len() > self.parent.len() {
                break;
            }
            chain.push(up);
            current = up;
        }
    }
}

/// The strongly connected component of every node of a directed graph, by Kosaraju's method.
fn components(nodes: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let forward = Adjacency::of(nodes, edges.iter().copied());
    let backward = Adjacency::of(nodes, edges.iter().map(|&(from, to)| (to, from)));
    // The nodes in the order their depth-first searches finish.
    let mut finished: Vec<usize> = Vec::with_capacity(nodes);
    let mut visited = vec![false; nodes];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..nodes {
        if std::mem::replace(&mut visited[root], true) {
            continue;
        }
        stack.push((root, 0));
        while let Some((node, next)) = stack.pop() {
            if let Some(&child) = forward.after(node).get(next) {
                stack.push((node, next + 1));
                if !std::mem::replace(&mut visited[child], true) {
                    stack.push((child, 0));
                }
            } else {
                finished.push(node);
            }
        }
    }
    let mut component = vec![usize::MAX; nodes];
    let mut stack: Vec<usize> = Vec::new();
    for (count, &root) in finished.iter().rev().enumerate() {
        if component[root] != usize::MAX {
            continue;
        }
        component[root] = count;
        stack.push(root);
        while let Some(node) = stack.pop() {
            for &before in backward.after(node) {
                if component[before] == usize::MAX {
                    component[before] = count;
                    stack.push(before);
                }
            }
        }
    }
    component
}

/// The nodes that the edges of each node lead to, one list after the other.
struct Adjacency {
    /// Where the list of each node starts, and the end of the last one.
    starts: Vec<usize>,
    targets: Vec<usize>,
}

impl Adjacency {
    fn of(nodes: usize, edges: impl Iterator<Item = (usize, usize)> + Clone) -> Self {
        let mut starts = vec![0; nodes + 1];
        for (from, _) in edges.clone() {
            starts[from] += 1;
        }
        let mut end = 0;
        for start in &mut starts {
            end += *start;
            *start = end;
        }
        let mut targets = vec![0; end];
        for (from, to) in edges {
            starts[from] -= 1;
            targets[starts[from]] = to;
        }
        Self { starts, targets }
    }

    fn after(&self, node: usize) -> &[usize] {
        &self.targets[self.starts[node]..self.starts[node + 1]]
    }
}

/// The side of a node that the edges into it meet in a layout of `direction`, and the side the
/// edges out of it leave from, as ELK names them. ELK takes the sides of the ports of a node with
/// free port sides from their edges again; the importer asks for one.
fn port_sides(direction: &str) -> (&'static str, &'static str) {
    match direction {
        "BT" => ("SOUTH", "NORTH"),
        "LR" => ("WEST", "EAST"),
        "RL" => ("EAST", "WEST"),
        _ => ("NORTH", "SOUTH"),
    }
}

/// Gives each group of `data`'s edges a port of its node in the ELK graph and lets its members
/// end there.
pub(crate) fn share_ports(graph: &mut JsonNode, data: &LayoutData, groups: &[Group]) {
    if groups.is_empty() {
        return;
    }
    let (into, out_of) = port_sides(&data.direction);
    let mut ports: HashMap<&str, Vec<JsonPort>> = HashMap::new();
    let mut ends: HashMap<&str, (Option<String>, Option<String>)> = HashMap::new();
    for group in groups {
        let list = ports.entry(group.node.as_str()).or_default();
        let id = format!(
            "{}\u{1}{}{}",
            group.node,
            if group.incoming { "in" } else { "out" },
            list.len()
        );
        let mut options = LayoutOptions::default();
        options.insert(
            "elk.port.side".to_owned(),
            Json::from(if group.incoming { into } else { out_of }),
        );
        // A port with a marker reaches out from its node along the flow, so that the layout keeps
        // the junction that far further off: the joins then end clear of the marker. A node too
        // small to spread its ports over its side (a start or stop circle) keeps a flat port:
        // the drawing moves such a node onto the port's end, which must then lie on its border.
        let across = matches!(data.direction.as_str(), "LR" | "RL");
        let side = data
            .nodes
            .iter()
            .find(|node| node.id == group.node)
            .and_then(|node| if across { node.height } else { node.width })
            .unwrap_or(0.0);
        let edge = &data.edges[group.edges[0]];
        let marker = markers::length(if group.incoming {
            &edge.arrow_type_end
        } else {
            &edge.arrow_type_start
        });
        let depth = if (group.incoming || marker > 0.0) && side >= 2.0 * SPREAD_MARGIN {
            JOIN_ROOM + (marker - ARROW_LENGTH).max(0.0)
        } else {
            0.0
        };
        list.push(JsonPort {
            id: id.clone(),
            width: Some(if across { depth } else { 0.0 }),
            height: Some(if across { 0.0 } else { depth }),
            layout_options: Some(options),
            ..JsonPort::default()
        });
        for &index in &group.edges {
            let end = ends.entry(data.edges[index].id.as_str()).or_default();
            if group.incoming {
                end.1 = Some(id.clone());
            } else {
                end.0 = Some(id.clone());
            }
        }
    }
    add_ports(graph, &mut ports);
    rename_ends(graph, &mut |edge| {
        if let Some((source, target)) = ends.get(edge.id.as_str()) {
            if let Some(source) = source {
                edge.sources = vec![source.clone()];
            }
            if let Some(target) = target {
                edge.targets = vec![target.clone()];
            }
        }
    });
}

/// Adds the ports to their nodes, wherever these stand in the graph.
fn add_ports(graph: &mut JsonNode, ports: &mut HashMap<&str, Vec<JsonPort>>) {
    for child in &mut graph.children {
        if let Some(list) = ports.remove(child.id.as_str()) {
            child.ports.extend(list);
        }
        add_ports(child, ports);
    }
}

/// Calls `rename` on every edge of the graph and of its nodes.
fn rename_ends(graph: &mut JsonNode, rename: &mut impl FnMut(&mut ferrigura_elk::json::JsonEdge)) {
    for edge in &mut graph.edges {
        rename(edge);
    }
    for child in &mut graph.children {
        rename_ends(child, rename);
    }
}

/// Names the nodes of the shared ports as the ends of their edges again, after the layout, as the
/// steps after it read them. `groups` are the groups that share the ports.
pub(crate) fn restore_ends(graph: &mut JsonNode, data: &LayoutData, groups: &[Group]) {
    let mut owners: HashMap<String, String> = HashMap::new();
    collect_owners(graph, &mut owners);
    if owners.is_empty() {
        return;
    }
    keep_twin_order(graph, data, groups);
    rename_ends(graph, &mut |edge| {
        for end in edge.sources.iter_mut().chain(edge.targets.iter_mut()) {
            if let Some(node) = owners.get(end.as_str()) {
                end.clone_from(node);
            }
        }
    });
}

/// Puts twins back in the order of the diagram text. Twins are nodes of one group and one size,
/// side by side, whose unlabeled edges connect each of them once to the same other nodes. Where
/// they share a port, the barycenters of the crossing minimization tie and its random noise
/// orders them; any order draws the same lines, so each twin takes the place that the order of the
/// text gives it, and each of its edges the route between the places of its two ends, which may
/// both be twins.
fn keep_twin_order(graph: &mut JsonNode, data: &LayoutData, groups: &[Group]) {
    let numbered = Numbered::of(data);
    let ends = numbered.twin_ends(data, groups);
    // Twins share their group, the ends of their edges and their size.
    let mut candidates: Vec<(usize, usize)> = numbered
        .nodes
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, node)| !ends.of(node).is_empty())
        .collect();
    let class = |&(_, node): &(usize, usize)| {
        (
            numbered.parent[node],
            ends.of(node).iter().map(End::same_for_twins),
        )
    };
    let compare = |a: &(usize, usize), b: &(usize, usize)| {
        let (a, b) = (class(a), class(b));
        a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1))
    };
    candidates.sort_by(compare);
    let mut classes: Vec<&[(usize, usize)]> = candidates
        .chunk_by(|a, b| compare(a, b).is_eq())
        .filter(|members| members.len() > 1)
        .collect();
    if classes.is_empty() {
        return;
    }
    classes.sort_unstable_by_key(|members| members[0].0);
    let mut boxes: HashMap<&str, [f64; 4]> = HashMap::new();
    collect_boxes(graph, &mut boxes);
    let mut places: HashMap<&str, &str> = HashMap::new();
    // The node whose place each node takes: its own, but for the twins that move.
    let mut slot_of: Vec<usize> = (0..numbered.parent.len()).collect();
    for class in classes {
        // Each member: its id, its number and its box.
        type Member<'a> = (&'a str, usize, [f64; 4]);
        let mut rows: Vec<Vec<Member<'_>>> = Vec::new();
        for &(index, number) in class {
            let id = data.nodes[index].id.as_str();
            let Some(&at) = boxes.get(id) else {
                continue;
            };
            match rows.iter_mut().find(|row| {
                let other = row[0].2;
                (other[2] - at[2]).abs() < EPSILON
                    && (other[3] - at[3]).abs() < EPSILON
                    && ((other[0] - at[0]).abs() < EPSILON || (other[1] - at[1]).abs() < EPSILON)
            }) {
                Some(row) => row.push((id, number, at)),
                None => rows.push(vec![(id, number, at)]),
            }
        }
        for row in rows.into_iter().filter(|row| row.len() > 1) {
            let across = usize::from((row[0].2[1] - row[1].2[1]).abs() < EPSILON);
            let mut slots = row.clone();
            slots.sort_by(|a, b| a.2[1 - across].total_cmp(&b.2[1 - across]));
            for (&(member, from, _), &(slot, to, _)) in row.iter().zip(&slots) {
                if member == slot {
                    continue;
                }
                places.insert(member, slot);
                slot_of[from] = to;
            }
        }
    }
    if places.is_empty() {
        return;
    }
    // A twin has one edge at most to or from any node, and its twins have the same ones, so
    // exactly one edge runs between the two places of an edge that moves.
    let between: HashMap<(usize, usize), usize> = numbered
        .edges
        .iter()
        .enumerate()
        .map(|(edge, &ends)| (ends, edge))
        .collect();
    let mut routes: HashMap<&str, &str> = HashMap::new();
    for (edge, &(start, end)) in numbered.edges.iter().enumerate() {
        let slots = (slot_of[start], slot_of[end]);
        if slots != (start, end)
            && let Some(&given) = between.get(&slots)
        {
            routes.insert(data.edges[edge].id.as_str(), data.edges[given].id.as_str());
        }
    }
    let mut copies = Copies {
        places: places.values().copied().collect(),
        routes: routes.values().copied().collect(),
        nodes: HashMap::new(),
        edges: HashMap::new(),
    };
    copies.collect(graph);
    move_twins(graph, &places, &routes, &copies);
}

/// One end of an edge at a node that may have twins.
struct End {
    node: usize,
    /// Whether the edge leaves the node.
    leaving: bool,
    /// The node at the other end.
    other: usize,
    /// The group the edge is in there.
    group: Option<usize>,
    /// Whether the edge is in a group at its own end.
    grouped: bool,
}

impl End {
    /// What the ends of twins have in common.
    fn same_for_twins(&self) -> (bool, usize, Option<usize>, bool) {
        (self.leaving, self.other, self.group, self.grouped)
    }
}

/// The ends of the nodes that may have twins, node by node, those of the edges into a node first
/// and then by the node at the other end.
struct Ends {
    ends: Vec<End>,
    /// Where the ends of each node start, and the end of the last one.
    starts: Vec<usize>,
}

impl Ends {
    fn of(&self, node: usize) -> &[End] {
        &self.ends[self.starts[node]..self.starts[node + 1]]
    }
}

impl Numbered {
    /// The ends of every node that may have twins: one that is not a group, whose edges have no
    /// labels and connect it once to other nodes.
    fn twin_ends(&self, data: &LayoutData, groups: &[Group]) -> Ends {
        // The group of each edge: at its start, at its end.
        let mut grouped: Vec<(Option<usize>, Option<usize>)> = vec![(None, None); self.edges.len()];
        for (at, group) in groups.iter().enumerate() {
            for &edge in &group.edges {
                if group.incoming {
                    grouped[edge].1 = Some(at);
                } else {
                    grouped[edge].0 = Some(at);
                }
            }
        }
        let mut fit = self.leaf.clone();
        let alone = self.edges_without_twin();
        for (index, edge) in data.edges.iter().enumerate() {
            let (start, end) = self.edges[index];
            if start == end
                || !alone[index]
                || !edge.terminals.is_empty()
                || !edge.label.trim().is_empty()
            {
                fit[start] = false;
                fit[end] = false;
            }
        }
        let mut ends: Vec<End> = Vec::with_capacity(2 * self.edges.len());
        for (&(start, end), &(at_start, at_end)) in self.edges.iter().zip(&grouped) {
            for (node, leaving, other, group, own) in [
                (end, false, start, at_start, at_end),
                (start, true, end, at_end, at_start),
            ] {
                if fit[node] {
                    ends.push(End {
                        node,
                        leaving,
                        other,
                        group,
                        grouped: own.is_some(),
                    });
                }
            }
        }
        ends.sort_unstable_by_key(|end| (end.node, end.leaving, end.other));
        let mut starts = Vec::with_capacity(fit.len() + 1);
        let mut at = 0;
        for node in 0..=fit.len() {
            while ends.get(at).is_some_and(|end| end.node < node) {
                at += 1;
            }
            starts.push(at);
        }
        Ends { ends, starts }
    }
}

/// The place and size of every node, `[x, y, width, height]`, relative to its group.
fn collect_boxes<'a>(graph: &'a JsonNode, boxes: &mut HashMap<&'a str, [f64; 4]>) {
    for child in &graph.children {
        if let (Some(x), Some(y), Some(width), Some(height)) =
            (child.x, child.y, child.width, child.height)
        {
            boxes.insert(&child.id, [x, y, width, height]);
        }
        collect_boxes(child, boxes);
    }
}

/// The nodes and the edges whose places and routes twins take, as the layout left them.
struct Copies<'a> {
    places: HashSet<&'a str>,
    routes: HashSet<&'a str>,
    nodes: HashMap<String, JsonNode>,
    edges: HashMap<String, ferrigura_elk::json::JsonEdge>,
}

impl Copies<'_> {
    fn collect(&mut self, graph: &JsonNode) {
        for child in &graph.children {
            if self.places.contains(child.id.as_str()) {
                self.nodes.insert(child.id.clone(), child.clone());
            }
            self.collect(child);
        }
        for edge in &graph.edges {
            if self.routes.contains(edge.id.as_str()) {
                self.edges.insert(edge.id.clone(), edge.clone());
            }
        }
    }
}

fn move_twins(
    graph: &mut JsonNode,
    places: &HashMap<&str, &str>,
    routes: &HashMap<&str, &str>,
    copies: &Copies<'_>,
) {
    for child in &mut graph.children {
        if let Some(slot) = places
            .get(child.id.as_str())
            .and_then(|&slot| copies.nodes.get(slot))
        {
            child.x = slot.x;
            child.y = slot.y;
            if child.ports.len() == slot.ports.len() {
                for (port, from) in child.ports.iter_mut().zip(&slot.ports) {
                    port.x = from.x;
                    port.y = from.y;
                }
            }
        }
        move_twins(child, places, routes, copies);
    }
    for edge in &mut graph.edges {
        if let Some(route) = routes
            .get(edge.id.as_str())
            .and_then(|&route| copies.edges.get(route))
        {
            edge.sections.clone_from(&route.sections);
            edge.junction_points.clone_from(&route.junction_points);
            for (label, from) in edge.labels.iter_mut().zip(&route.labels) {
                label.x = from.x;
                label.y = from.y;
            }
        }
    }
}

/// The node of every port of the graph.
fn collect_owners(graph: &JsonNode, owners: &mut HashMap<String, String>) {
    for child in &graph.children {
        for port in &child.ports {
            owners.insert(port.id.clone(), child.id.clone());
        }
        collect_owners(child, owners);
    }
}

/// Lets the members of each group that run on a line another member draws stop where they meet
/// it: the ends into nodes first, then the ends out of them. The groups of a chain run on one line
/// ([`Edge::line`]).
pub(crate) fn join(edges: &mut [Edge], groups: &[Group]) {
    let line_of = |route: &[Point]| straighten_steps(simplify(route));
    join_on(edges, groups, &chains(groups, edges.len()), line_of);
}

/// [`join`] with the number of the line that each group runs on, and with what `line_of` makes of the
/// route of an edge toward the end of its group.
fn join_on(
    edges: &mut [Edge],
    groups: &[Group],
    lines: &[usize],
    line_of: impl Fn(&[Point]) -> Vec<Point>,
) {
    let mut sizes = vec![0; groups.len()];
    for &line in lines {
        sizes[line] += 1;
    }
    for incoming in [true, false] {
        for (group, &line) in groups.iter().zip(lines) {
            if group.incoming == incoming {
                join_group(edges, group, line, sizes[line] > 1, &line_of);
            }
        }
    }
}

/// A member's route toward the group's end, with its index.
struct Route {
    index: usize,
    points: Vec<Point>,
}

/// Where a route meets the lines already drawn and runs on them up to its end.
struct Contact {
    /// The part of the route before it, the point included.
    kept: Vec<Point>,
    /// The length of that part.
    length: f64,
    /// The direction of the drawn line the route runs on from there, where it turns onto it.
    turn: Option<Point>,
    /// The room the drawn line gives along that direction.
    room: f64,
}

impl Route {
    fn end(&self) -> Point {
        self.points[self.points.len() - 1]
    }
}

/// Joins the members of a group that meet its node in one point. A branch of a decision that has
/// left from a side tip (`super::turns`) runs on its own.
fn join_group(
    edges: &mut [Edge],
    group: &Group,
    line: usize,
    chained: bool,
    line_of: &impl Fn(&[Point]) -> Vec<Point>,
) {
    let incoming = group.incoming;
    let toward = |edge: &Edge| -> Vec<Point> {
        let points: Vec<Point> = if incoming {
            edge.points.clone()
        } else {
            edge.points.iter().rev().copied().collect()
        };
        line_of(&points)
    };
    let mut routes: Vec<Route> = group
        .edges
        .iter()
        .map(|&index| Route {
            index,
            points: toward(&edges[index]),
        })
        .filter(|route| route.points.len() >= 2)
        .collect();
    while !routes.is_empty() {
        let first = routes.remove(0);
        let end = first.end();
        let (near, apart): (Vec<Route>, Vec<Route>) = routes
            .into_iter()
            .partition(|route| route.end().distance(end) <= EPSILON);
        let together = std::iter::once(first).chain(near).collect();
        join_routes(edges, together, incoming, line, chained);
        routes = apart;
    }
}

/// Joins routes that end in one point.
fn join_routes(
    edges: &mut [Edge],
    mut routes: Vec<Route>,
    incoming: bool,
    line: usize,
    chained: bool,
) {
    if routes.len() < 2 {
        return;
    }
    let end = routes[0].end();
    // The lead draws the route with the fewest turns, the longest of those: a route that runs
    // straight through a junction draws it, and the routes that turn there join it with their
    // corners. In a chain it is the shortest of those: the leads of a chain keep their arrowheads
    // and so draw their routes whole, and the shortest have no run in common. The others stop where
    // they meet what is drawn, the one that runs longest on its own first, so that each meets a
    // line where it turns onto it.
    let lead = (0..routes.len())
        .min_by(|&a, &b| {
            let (x, y) = (&routes[a].points, &routes[b].points);
            let longer = length(y).total_cmp(&length(x));
            x.len()
                .cmp(&y.len())
                .then(if chained { longer.reverse() } else { longer })
                .then(a.cmp(&b))
        })
        .unwrap_or(0);
    let lead = routes.remove(lead);
    edges[lead.index].line = Some(line);
    for route in &routes {
        edges[route.index].line = Some(line);
    }
    // The lead draws its route without the steps taken out of it.
    edges[lead.index].points = if incoming {
        lead.points.clone()
    } else {
        lead.points.iter().rev().copied().collect()
    };
    // The lines drawn so far, with the corners that the drawing rounds.
    let mut drawn: Vec<(Point, Point)> = segments(&lead.points);
    let mut contacts: Vec<Option<Contact>> = routes
        .iter()
        .map(|route| contact(&route.points, &drawn))
        .collect();
    loop {
        let best = contacts
            .iter()
            .enumerate()
            .filter_map(|(at, contact)| contact.as_ref().map(|contact| (at, contact.length)))
            .max_by(|(a, x), (b, y)| x.total_cmp(y).then(b.cmp(a)));
        let next = best.and_then(|(at, _)| Some((routes.remove(at), contacts.remove(at)?)));
        let Some((route, contact)) = next else {
            break;
        };
        let edge = &mut edges[route.index];
        let mut kept = contact.kept;
        let mut own = segments(&kept);
        own.retain(|&(a, b)| covered_tail(a, b, &drawn).is_none_or(|from| from > EPSILON));
        let corner = *kept.last().unwrap_or(&end);
        // Where the drawn line comes out of a turn there, it is on the run only a little further on.
        let gap = contact
            .turn
            .and_then(|direction| rounding_left(corner, direction, &drawn));
        // A translucent member ends square only at a line that is there.
        let square = translucent_width(edge).filter(|_| gap.is_none());
        let mut joined = false;
        match (contact.turn, square) {
            (Some(direction), None) => {
                let mut reach = crate::style::TURN_ROOM.min(contact.room);
                joined = true;
                // Where the drawn line turns again soon, the corner ends before that turn's rounding
                // has left the run, or the end of the member would stand out beside it.
                let ahead = Point::new(
                    direction.x.mul_add(contact.room, corner.x),
                    direction.y.mul_add(contact.room, corner.y),
                );
                let back = Point::new(-direction.x, -direction.y);
                if let Some(rounding) = corner_reach(ahead, back, &drawn) {
                    reach = reach.min(2.0 * (contact.room - rounding + ON_ROUNDING));
                }
                // A member that comes from a short step aside has a smaller corner than the turn the
                // drawn line comes out of, and draws the piece between the two, but no more: dashes
                // would show on dashes.
                let step = kept[..]
                    .last_chunk::<2>()
                    .map_or(0.0, |[a, b]| a.distance(*b));
                if let Some(gap) = gap
                    && step / 2.0 < gap - EPSILON
                {
                    reach = reach.min(gap);
                    joined = false;
                }
                kept.push(Point::new(
                    direction.x.mul_add(reach, corner.x),
                    direction.y.mul_add(reach, corner.y),
                ));
            }
            (Some(_), Some(width)) => {
                // A translucent stroke would show where a rounded join runs on the line it joins:
                // the member ends square at the near edge of that line instead.
                if let [.., before, last] = kept.as_mut_slice() {
                    let run = before.distance(*last);
                    if run > width {
                        let back = width / 2.0 / run;
                        *last = Point::new(
                            (before.x - last.x).mul_add(back, last.x),
                            (before.y - last.y).mul_add(back, last.y),
                        );
                    }
                }
            }
            (None, _) => {
                if let [.., before, last] = kept.as_mut_slice()
                    && let along = unit(*before, *last)
                    && let Some(reach) = corner_reach(*last, along, &drawn)
                {
                    *last = Point::new(
                        along.x.mul_add(reach, last.x),
                        along.y.mul_add(reach, last.y),
                    );
                }
            }
        }
        // Another route meets the drawn lines elsewhere now only if a new one runs on it.
        drawn.extend(&own);
        for (route, contact) in routes.iter().zip(&mut contacts) {
            if own.iter().any(|&line| runs_on(&route.points, line)) {
                *contact = self::contact(&route.points, &drawn);
            }
        }
        let arrow = if incoming {
            edge.points = kept;
            edge.joins.1 = joined;
            &mut edge.arrow_type_end
        } else {
            edge.points = kept.into_iter().rev().collect();
            edge.joins.0 = joined;
            &mut edge.arrow_type_start
        };
        // The lead's arrowhead stands for all of them.
        "none".clone_into(arrow);
    }
}

/// How far a route that runs on along `along` from its point `last` on the drawn lines `drawn` must
/// go past that point to meet them: where a drawn line turns there, it rounds the turn and starts
/// on the route's own line only where its corner ends. `None` where no drawn line turns there, or
/// where one runs straight on.
fn corner_reach(last: Point, along: Point, drawn: &[(Point, Point)]) -> Option<f64> {
    let off = |p: Point| {
        (p.x - last.x)
            .mul_add(along.y, -((p.y - last.y) * along.x))
            .abs()
    };
    let ahead = |p: Point| (p.x - last.x).mul_add(along.x, (p.y - last.y) * along.y);
    let through = |(c, d): &(Point, Point)| {
        off(*c) <= EPSILON
            && off(*d) <= EPSILON
            && ahead(*c).min(ahead(*d)) < -EPSILON
            && ahead(*c).max(ahead(*d)) > EPSILON
    };
    if drawn.iter().any(through) {
        return None;
    }
    let from_last = |(c, d): &(Point, Point)| {
        if c.distance(last) <= EPSILON {
            Some((*c, *d))
        } else if d.distance(last) <= EPSILON {
            Some((*d, *c))
        } else {
            None
        }
    };
    let on = drawn
        .iter()
        .filter_map(from_last)
        .filter(|(_, far)| off(*far) <= EPSILON && ahead(*far) > EPSILON)
        .map(|(near, far)| near.distance(far))
        .reduce(f64::max)?;
    let side = drawn
        .iter()
        .filter_map(from_last)
        .filter(|(_, far)| off(*far) > EPSILON)
        .map(|(near, far)| near.distance(far))
        .reduce(f64::max)?;
    Some(
        (crate::style::TURN_ROOM / 2.0)
            .min(on / 2.0)
            .min(side / 2.0),
    )
}

/// How far beyond `at` the drawn lines that run along `along` there are still in the rounding of a
/// turn that they come out of, at `at` or shortly before it. `None` where one is on its run.
fn rounding_left(at: Point, along: Point, drawn: &[(Point, Point)]) -> Option<f64> {
    let next = Point::new(at.x + along.x, at.y + along.y);
    drawn
        .iter()
        .filter_map(|&line| span_on(at, next, line))
        .filter(|&(start, end)| start <= EPSILON && end > EPSILON)
        .map(|(start, _)| {
            let turn = Point::new(along.x.mul_add(start, at.x), along.y.mul_add(start, at.y));
            corner_reach(turn, along, drawn).map_or(0.0, |rounding| rounding + start)
        })
        .reduce(f64::min)
        .filter(|&left| left > EPSILON)
}

/// Where a route meets the drawn lines `drawn` such that it runs on them up to its end; `None`
/// where its last part is not drawn.
///
/// Where the route turns again less than [`SHARED_RUN`] behind that point, it goes on to that turn.
/// Where all of the route is drawn, it has only its marker to lose, and stops halfway through its
/// first part.
fn contact(route: &[Point], drawn: &[(Point, Point)]) -> Option<Contact> {
    let mut start = None;
    for at in (0..route.len() - 1).rev() {
        let (a, b) = (route[at], route[at + 1]);
        let Some(from) = covered_tail(a, b, drawn) else {
            break;
        };
        start = Some((at, from));
        if from > EPSILON {
            break;
        }
    }
    let (mut at, mut from) = start?;
    // Whether the route reaches the line at one of its own turns.
    let mut turns = from <= EPSILON;
    if at == 0 && turns {
        from = route[0].distance(route[1]) / 2.0;
        turns = false;
    } else {
        while at + 2 < route.len() && route[at].distance(route[at + 1]) - from < SHARED_RUN {
            (at, from, turns) = (at + 1, 0.0, true);
        }
    }
    let (a, b) = (route[at], route[at + 1]);
    let mut kept = route[..=at].to_vec();
    if !turns {
        let along = unit(a, b);
        kept.push(Point::new(
            along.x.mul_add(from, a.x),
            along.y.mul_add(from, a.y),
        ));
    }
    // Such a route turns onto the line there.
    let turn = turns
        .then(|| {
            let before = kept[kept.len() - 2];
            let (incoming, outgoing) = (unit(before, a), unit(a, b));
            let across = incoming.x.mul_add(outgoing.y, -(incoming.y * outgoing.x));
            (across.abs() > 0.5).then_some(outgoing)
        })
        .flatten();
    Some(Contact {
        length: length(&kept),
        kept,
        turn,
        room: a.distance(b),
    })
}

/// How far from `a` the part of the segment from `a` to `b` begins that the drawn lines cover up
/// to `b`; `None` where they do not cover `b`.
fn covered_tail(a: Point, b: Point, drawn: &[(Point, Point)]) -> Option<f64> {
    let run = a.distance(b);
    if run <= EPSILON {
        return None;
    }
    let spans: Vec<(f64, f64)> = drawn
        .iter()
        .filter_map(|&line| span_on(a, b, line))
        .collect();
    // Walk back from `b` over the spans that reach the part covered so far, each at most once.
    let mut from = run;
    let mut used = vec![false; spans.len()];
    while let Some(next) = (0..spans.len()).find(|&at| {
        !used[at] && spans[at].1 >= from - EPSILON && spans[at].0.max(0.0) < from - EPSILON
    }) {
        used[next] = true;
        from = spans[next].0.max(0.0);
    }
    // A line that only touches `b` covers nothing of the segment.
    (from < run - EPSILON).then_some(from)
}

/// Where a drawn line lies on the segment from `a` to `b`: the distances of its ends from `a`, the
/// nearer one first. `None` where it does not run along the segment, or lies beside it.
fn span_on(a: Point, b: Point, (c, d): (Point, Point)) -> Option<(f64, f64)> {
    let along = unit(a, b);
    let off = |p: Point| (p.x - a.x).mul_add(along.y, -((p.y - a.y) * along.x)).abs();
    let at = |p: Point| (p.x - a.x).mul_add(along.x, (p.y - a.y) * along.y);
    if off(c) > EPSILON || off(d) > EPSILON {
        return None;
    }
    let (start, end) = (at(c).min(at(d)), at(c).max(at(d)));
    (end >= -EPSILON && start <= a.distance(b) + EPSILON).then_some((start, end))
}

/// Whether a drawn line lies on a part of a route.
fn runs_on(route: &[Point], line: (Point, Point)) -> bool {
    route
        .windows(2)
        .any(|pair| span_on(pair[0], pair[1], line).is_some())
}

/// The unit vector from `a` towards `b`.
fn unit(a: Point, b: Point) -> Point {
    let run = a.distance(b);
    if run == 0.0 {
        Point::default()
    } else {
        Point::new((b.x - a.x) / run, (b.y - a.y) / run)
    }
}

/// The segments of a route.
fn segments(route: &[Point]) -> Vec<(Point, Point)> {
    route.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// The length of a route.
fn length(route: &[Point]) -> f64 {
    route.windows(2).map(|pair| pair[0].distance(pair[1])).sum()
}

/// The longest sideways step that [`straighten_steps`] takes out of a route.
const STEP: f64 = 6.0;

/// A route toward the shared end of its group without its short sideways steps: where a run
/// steps aside by less than [`STEP`] and goes on in its direction, the run before the step moves
/// onto the line after it. The placement leaves such steps where a long edge meets the line it
/// merges into, and a step that short turns on two cramped corners, or meets the line inside the
/// rounding of a corner. The first run, which leaves the far node, keeps its place.
fn straighten_steps(mut points: Vec<Point>) -> Vec<Point> {
    let mut at = points.len().saturating_sub(3);
    while at >= 2 {
        let (before, from, to, after) =
            (points[at - 1], points[at], points[at + 1], points[at + 2]);
        let step = from.distance(to);
        let (run, next, aside) = (unit(before, from), unit(to, after), unit(from, to));
        let parallel = run.x.mul_add(next.x, run.y * next.y) > 1.0 - 1e-9;
        let square = run.x.mul_add(aside.x, run.y * aside.y).abs() < 1e-9;
        if step > 1e-6 && step < STEP && parallel && square {
            let shift = Point::new(to.x - from.x, to.y - from.y);
            for point in &mut points[at - 1..=at] {
                *point = Point::new(point.x + shift.x, point.y + shift.y);
            }
            points = simplify(&points);
            at = at.min(points.len().saturating_sub(3));
        } else {
            at -= 1;
        }
    }
    points
}

/// A route without repeated points and without points in the middle of a straight run.
fn simplify(points: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &point in points {
        if out.last().is_some_and(|last| last.distance(point) <= 1e-6) {
            continue;
        }
        if let [.., a, b] = out.as_slice() {
            let (u, v) = (unit(*a, *b), unit(*b, point));
            let across = u.x.mul_add(v.y, -(u.y * v.x));
            let ahead = u.x.mul_add(v.x, u.y * v.y);
            if across.abs() < 1e-9 && ahead > 0.0 {
                out.pop();
            }
        }
        out.push(point);
    }
    out
}

/// The stroke width of an edge whose style makes its stroke translucent: an `opacity` or a
/// `stroke-opacity` below 1 in its classes or its own style. `None` for an opaque stroke.
fn translucent_width(edge: &Edge) -> Option<f64> {
    let declarations = || {
        edge.css_compiled_styles
            .iter()
            .chain(&edge.style)
            .flat_map(|style| style.split(';'))
            .filter_map(|declaration| declaration.split_once(':'))
            .map(|(name, value)| {
                (
                    name.trim(),
                    value.trim().trim_end_matches("!important").trim(),
                )
            })
    };
    let translucent = declarations().any(|(name, value)| {
        matches!(name, "opacity" | "stroke-opacity")
            && value.parse::<f64>().is_ok_and(|opacity| opacity < 1.0)
    });
    if !translucent {
        return None;
    }
    let width = declarations()
        .filter(|(name, _)| *name == "stroke-width")
        .filter_map(|(_, value)| value.trim_end_matches("px").parse::<f64>().ok())
        .next_back();
    Some(width.unwrap_or(if edge.thickness == "thick" { 3.0 } else { 1.5 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    fn edge(points: &[(f64, f64)]) -> Edge {
        Edge {
            points: points.iter().map(|&(x, y)| p(x, y)).collect(),
            arrow_type_end: "arrow_point".to_owned(),
            ..Edge::default()
        }
    }

    /// Joins the edges of one group.
    fn join_all(edges: &mut [Edge], incoming: bool) {
        let group = Group {
            node: "N".to_owned(),
            incoming,
            edges: (0..edges.len()).collect(),
        };
        join(edges, &[group]);
    }

    #[test]
    fn members_stop_where_they_turn_onto_the_drawn_line() {
        let mut edges = vec![
            edge(&[(64.0, 58.0), (64.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
            edge(&[(212.0, 58.0), (212.0, 114.0)]),
            edge(&[(384.0, 58.0), (384.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
        ];
        join_all(&mut edges, true);
        assert!(edges.iter().all(|edge| edge.line == Some(0)));
        // The straight member leads; the others turn onto its line with a rounded join.
        assert_eq!(edges[1].points.len(), 2);
        assert_eq!(edges[1].arrow_type_end, "arrow_point");
        for turned in [0, 2] {
            assert_eq!(edges[turned].joins, (false, true));
            assert_eq!(edges[turned].arrow_type_end, "none");
            assert_eq!(edges[turned].points.last(), Some(&p(212.0, 114.0)));
        }
    }

    #[test]
    fn routes_that_end_apart_do_not_merge() {
        let mut edges = vec![
            edge(&[(0.0, 0.0), (0.0, 100.0)]),
            edge(&[(50.0, 0.0), (50.0, 100.0)]),
        ];
        join_all(&mut edges, true);
        assert!(edges.iter().all(|edge| edge.line.is_none()));
    }

    #[test]
    fn the_branches_left_at_one_corner_of_a_decision_run_together() {
        // The first branch has moved to a side tip; the other two still leave from the bottom.
        let mut edges = vec![
            edge(&[(-50.0, 0.0), (-100.0, 0.0), (-100.0, 90.0)]),
            edge(&[(0.0, 20.0), (0.0, 90.0)]),
            edge(&[(0.0, 20.0), (0.0, 50.0), (100.0, 50.0), (100.0, 90.0)]),
        ];
        join_all(&mut edges, false);
        assert_eq!(edges[0].line, None);
        assert_eq!((edges[1].line, edges[2].line), (Some(0), Some(0)));
        assert_eq!(edges[2].joins, (true, false));
    }

    /// The edges from two sources at the top to three targets at the bottom, with the bus at 50,
    /// by source and target.
    fn connect(sources: [f64; 2], targets: [f64; 3]) -> (Vec<Edge>, Vec<Group>) {
        let mut edges = Vec::new();
        for from in sources {
            for to in targets {
                edges.push(edge(&[(from, 0.0), (from, 50.0), (to, 50.0), (to, 100.0)]));
            }
        }
        let group = |incoming, edges| Group {
            node: String::new(),
            incoming,
            edges,
        };
        let groups = vec![
            group(true, vec![0, 3]),
            group(true, vec![1, 4]),
            group(true, vec![2, 5]),
            group(false, vec![0, 1, 2]),
            group(false, vec![3, 4, 5]),
        ];
        (edges, groups)
    }

    /// The indices of the edges that keep their arrowheads.
    fn leads(edges: &[Edge]) -> Vec<usize> {
        (0..edges.len())
            .filter(|&index| edges[index].arrow_type_end != "none")
            .collect()
    }

    #[test]
    fn the_leads_of_a_chain_have_no_run_in_common() {
        // The outer targets stand beyond the sources: each takes the arrowhead of the edge from
        // the nearer one, though the other runs longer.
        let (mut edges, groups) = connect([100.0, 200.0], [0.0, 150.0, 300.0]);
        join(&mut edges, &groups);
        assert_eq!(leads(&edges), [0, 1, 5]);
        assert!(edges.iter().all(|edge| edge.line == edges[0].line));
        assert!(edges[0].line.is_some());
    }

    #[test]
    fn a_member_goes_on_past_a_run_too_short_to_share() {
        // The lead comes down x = 0 and turns right at y = 100. The member meets it just above
        // that turn.
        let meet = |above: f64| {
            let y = 100.0 - above;
            let mut edges = vec![
                edge(&[(0.0, 0.0), (0.0, 100.0), (200.0, 100.0)]),
                edge(&[
                    (-50.0, 0.0),
                    (-50.0, y),
                    (0.0, y),
                    (0.0, 100.0),
                    (200.0, 100.0),
                ]),
            ];
            join_all(&mut edges, true);
            edges[1].points.clone()
        };
        // On a short run it draws the turn too, up to where the corner of the lead ends.
        assert_eq!(
            meet(8.0)[2..],
            [
                p(0.0, 92.0),
                p(0.0, 100.0),
                p(crate::style::TURN_ROOM / 2.0, 100.0)
            ]
        );
        // On a longer one it stops where its first corner ends.
        assert_eq!(
            meet(60.0)[2..],
            [p(0.0, 40.0), p(0.0, 40.0 + crate::style::TURN_ROOM)]
        );
        // Where the line turns again before the whole corner has room, the corner ends where the
        // rounding of that turn is still on the run.
        let short = meet(14.0)[3].y - 86.0;
        assert!((short - 2.0 * (14.0 - crate::style::TURN_ROOM / 2.0 + ON_ROUNDING)).abs() < 1e-9);
        // One that comes straight down onto the line goes on as well.
        let lead = [
            (p(-50.0, 92.0), p(0.0, 92.0)),
            (p(0.0, 92.0), p(0.0, 100.0)),
        ];
        let last = (p(0.0, 100.0), p(200.0, 100.0));
        let route = [p(0.0, 0.0), last.0, last.1];
        let contact = contact(&route, &[lead[0], lead[1], last]).expect("a contact");
        assert_eq!(contact.kept, route[..2]);
        assert_eq!(contact.turn, Some(p(1.0, 0.0)));
    }

    #[test]
    fn a_drawn_line_covers_the_tail_it_overlaps() {
        let drawn = [(p(-20.0, 0.0), p(40.0, 0.0)), (p(30.0, 0.0), p(100.0, 0.0))];
        assert_eq!(covered_tail(p(0.0, 0.0), p(100.0, 0.0), &drawn), Some(0.0));
        assert_eq!(
            covered_tail(p(0.0, 0.0), p(100.0, 0.0), &drawn[1..]),
            Some(30.0)
        );
        let touch = [(p(100.0, 0.0), p(100.0, 50.0))];
        assert_eq!(covered_tail(p(0.0, 0.0), p(100.0, 0.0), &touch), None);
    }

    #[test]
    fn a_member_that_meets_a_drawn_turn_runs_on_to_where_its_corner_ends() {
        // The drawn line comes in from the right and turns down at (206, 506); a member coming
        // down x = 206 stops at the turn, where the rounded corner has not reached its line yet.
        let drawn = [
            (p(252.0, 506.0), p(206.0, 506.0)),
            (p(206.0, 506.0), p(206.0, 578.0)),
        ];
        let (last, down) = (p(206.0, 506.0), p(0.0, 1.0));
        let reach = corner_reach(last, down, &drawn).expect("a reach");
        assert!((reach - crate::style::TURN_ROOM / 2.0).abs() < 1e-9);
        // A member that meets the drawn line away from a turn stops where it meets it.
        let straight = (p(206.0, 400.0), p(206.0, 578.0));
        assert_eq!(corner_reach(last, down, &[straight]), None);
        // So does one where another line turns onto a drawn line that runs straight on.
        assert_eq!(
            corner_reach(last, down, &[drawn[0], drawn[1], straight]),
            None
        );
    }

    #[test]
    fn a_member_from_a_short_step_draws_the_line_up_to_the_corner_of_the_other() {
        // Both leave (0, 0) to the right and turn at (60, 0): the lead far up, the other a step of
        // 10 down. The corner of the step takes 5 of the shared line, that of the lead 14.
        let lead = [(0.0, 0.0), (60.0, 0.0), (60.0, -80.0), (120.0, -80.0)];
        let stepped = |step: f64| {
            let mut edges = vec![
                edge(&lead),
                edge(&[(0.0, 0.0), (60.0, 0.0), (60.0, step), (100.0, step)]),
            ];
            join_all(&mut edges, false);
            assert_eq!(edges[0].points.len(), 4);
            (edges[1].points[0], edges[1].joins)
        };
        let corner = crate::style::TURN_ROOM / 2.0;
        assert_eq!(stepped(10.0), (p(60.0 - corner, 0.0), (false, false)));
        assert_eq!(stepped(20.0), (p(60.0 - corner, 0.0), (false, false)));
        // A step with the room for a whole corner joins the line where that ends.
        assert_eq!(
            stepped(40.0),
            (p(60.0 - crate::style::TURN_ROOM, 0.0), (true, false))
        );
    }

    /// Three edges into `(212, 114)`: one straight down, two that turn onto its line at y = 88.
    fn fan() -> Vec<Edge> {
        vec![
            edge(&[(64.0, 58.0), (64.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
            edge(&[(212.0, 58.0), (212.0, 114.0)]),
            edge(&[(384.0, 58.0), (384.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
        ]
    }

    #[test]
    fn members_of_an_outgoing_group_leave_the_drawn_line_where_they_turn_off_it() {
        let mut edges: Vec<Edge> = fan()
            .into_iter()
            .map(|mut edge| {
                edge.points.reverse();
                edge.arrow_type_start = "arrow_point".to_owned();
                edge
            })
            .collect();
        join_all(&mut edges, false);
        assert_eq!(edges[1].points, vec![p(212.0, 114.0), p(212.0, 58.0)]);
        assert_eq!(edges[1].arrow_type_start, "arrow_point");
        for (turned, x) in [(0, 64.0), (2, 384.0)] {
            // Each turns off the lead's line with a rounded split at y = 88, which takes up the
            // 26 of the drawn line up to their shared start.
            assert_eq!(edges[turned].joins, (true, false));
            assert_eq!(edges[turned].arrow_type_start, "none");
            assert_eq!(
                edges[turned].points,
                vec![p(212.0, 114.0), p(212.0, 88.0), p(x, 88.0), p(x, 58.0)]
            );
        }
    }

    #[test]
    fn a_translucent_member_ends_square_at_the_near_edge_of_the_line() {
        let mut edges = fan();
        for turned in [0, 2] {
            edges[turned].style = vec![
                "stroke-opacity: 0.5".to_owned(),
                "stroke-width: 4px".to_owned(),
            ];
        }
        join_all(&mut edges, true);
        for (turned, x) in [(0, 210.0), (2, 214.0)] {
            assert_eq!(edges[turned].joins, (false, false));
            assert_eq!(edges[turned].arrow_type_end, "none");
            assert_eq!(edges[turned].points.last(), Some(&p(x, 88.0)));
        }
        // A run onto the line no longer than the stroke is wide keeps its end.
        let mut edges = vec![
            edge(&[(212.0, 58.0), (212.0, 114.0)]),
            edge(&[(209.0, 58.0), (209.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
        ];
        edges[1].style = vec!["opacity: 0.5".to_owned(), "stroke-width: 4".to_owned()];
        join_all(&mut edges, true);
        assert_eq!(edges[1].points.last(), Some(&p(212.0, 88.0)));
    }

    #[test]
    fn a_translucent_stroke_is_read_from_the_classes_and_the_style() {
        let mut edge = Edge::default();
        assert_eq!(translucent_width(&edge), None);
        edge.style = vec!["opacity: 1".to_owned()];
        assert_eq!(translucent_width(&edge), None);
        edge.css_compiled_styles = vec!["stroke-opacity:0.4 !important".to_owned()];
        assert_eq!(translucent_width(&edge), Some(1.5));
        edge.thickness = "thick".to_owned();
        assert_eq!(translucent_width(&edge), Some(3.0));
        edge.style.push("stroke-width: 6px; color: red".to_owned());
        assert_eq!(translucent_width(&edge), Some(6.0));
    }

    #[test]
    fn a_member_that_runs_straight_into_a_drawn_turn_runs_on_past_it() {
        // The lead comes in from the right and turns down at (0, 40); the member comes down
        // x = 0 and meets it there.
        let mut edges = vec![
            edge(&[(100.0, 0.0), (100.0, 40.0), (0.0, 40.0), (0.0, 100.0)]),
            edge(&[(-20.0, -10.0), (-20.0, 0.0), (0.0, 0.0), (0.0, 100.0)]),
        ];
        join_all(&mut edges, true);
        assert_eq!(edges[0].arrow_type_end, "arrow_point");
        assert_eq!(edges[1].arrow_type_end, "none");
        assert_eq!(edges[1].joins, (false, false));
        let reach = crate::style::TURN_ROOM / 2.0;
        assert_eq!(edges[1].points.last(), Some(&p(0.0, 40.0 + reach)));
        // Where the drawn line starts on the member's line, the member stops there.
        let mut edges = vec![
            edge(&[(0.0, 40.0), (0.0, 100.0)]),
            edge(&[(-20.0, -10.0), (-20.0, 0.0), (0.0, 0.0), (0.0, 100.0)]),
        ];
        join_all(&mut edges, true);
        assert_eq!(edges[1].points.last(), Some(&p(0.0, 40.0)));
    }

    #[test]
    fn a_member_the_drawn_line_covers_whole_loses_its_marker() {
        let mut edges = vec![
            edge(&[(0.0, -80.0), (0.0, 100.0)]),
            edge(&[(0.0, -50.0), (0.0, 100.0)]),
        ];
        join_all(&mut edges, true);
        assert_eq!(edges[0].arrow_type_end, "arrow_point");
        assert_eq!(edges[1].points, vec![p(0.0, -50.0), p(0.0, 25.0)]);
        assert_eq!(edges[1].arrow_type_end, "none");
        // However short its first part is.
        let drawn = [(p(0.0, 0.0), p(0.75, 0.0)), (p(0.75, 0.0), p(0.75, 50.0))];
        let contact = contact(&[drawn[0].0, drawn[0].1, drawn[1].1], &drawn).unwrap();
        assert_eq!(contact.kept, [p(0.0, 0.0), p(0.375, 0.0)]);
        assert_eq!(contact.turn, None);
    }

    #[test]
    fn a_member_that_comes_from_another_side_keeps_its_marker() {
        let across = [(80.0, 100.0), (0.0, 100.0)];
        let mut edges = vec![edge(&[(0.0, 0.0), (0.0, 100.0)]), edge(&across)];
        join_all(&mut edges, true);
        assert_eq!(edges[1].points, across.map(|(x, y)| p(x, y)));
        assert_eq!(edges[1].arrow_type_end, "arrow_point");
    }

    #[test]
    fn a_route_without_a_finite_end_runs_on_its_own() {
        let mut edges = vec![
            edge(&[(0.0, 0.0), (f64::NAN, 100.0)]),
            edge(&[(0.0, 0.0), (0.0, 100.0)]),
            edge(&[(50.0, 0.0), (50.0, 40.0), (0.0, 40.0), (0.0, 100.0)]),
        ];
        join_all(&mut edges, true);
        let lines: Vec<_> = edges.iter().map(|edge| edge.line).collect();
        assert_eq!(lines, [None, Some(0), Some(0)]);
    }

    #[test]
    fn a_group_without_a_shared_end_is_left_alone() {
        let mut edges = vec![
            edge(&[(0.0, 0.0), (0.0, 100.0)]),
            edge(&[(50.0, 0.0), (50.0, 100.0)]),
        ];
        let before = edges.clone();
        let group = Group {
            node: "N".to_owned(),
            incoming: true,
            edges: Vec::new(),
        };
        join(&mut edges, &[group]);
        join_all(&mut edges, true);
        assert_eq!(
            edges.iter().map(|edge| &edge.points).collect::<Vec<_>>(),
            before.iter().map(|edge| &edge.points).collect::<Vec<_>>()
        );
    }

    #[test]
    fn degenerate_routes_meet_nothing() {
        assert_eq!(corner_reach(p(0.0, 0.0), p(1.0, 0.0), &[]), None);
        assert_eq!(covered_tail(p(1.0, 1.0), p(1.0, 1.0), &[]), None);
        assert_eq!(unit(p(1.0, 1.0), p(1.0, 1.0)), Point::default());
    }

    #[test]
    fn a_short_sideways_step_between_parallel_runs_is_taken_out() {
        let stepped = vec![
            p(0.0, 0.0),
            p(0.0, 20.0),
            p(10.0, 20.0),
            p(10.0, 50.0),
            p(13.0, 50.0),
            p(13.0, 100.0),
        ];
        assert_eq!(
            straighten_steps(stepped),
            vec![p(0.0, 0.0), p(0.0, 20.0), p(13.0, 20.0), p(13.0, 100.0)]
        );
        // A step of `STEP` or more stays.
        let wide = vec![
            p(0.0, 0.0),
            p(0.0, 20.0),
            p(10.0, 20.0),
            p(10.0, 50.0),
            p(20.0, 50.0),
            p(20.0, 100.0),
        ];
        assert_eq!(straighten_steps(wide.clone()), wide);
    }

    fn node(id: &str, parent: Option<&str>) -> crate::unified::data::Node {
        crate::unified::data::Node {
            id: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            ..Default::default()
        }
    }

    fn link(id: &str, start: &str, end: &str) -> Edge {
        Edge {
            id: id.to_owned(),
            start: start.to_owned(),
            end: end.to_owned(),
            ..Edge::default()
        }
    }

    #[test]
    fn groups_that_hold_each_other_and_self_loops_break_no_cycle_search() {
        let data = LayoutData {
            nodes: vec![node("a", Some("b")), node("b", Some("a")), node("c", None)],
            edges: vec![
                link("aa", "a", "a"),
                link("ac", "a", "c"),
                link("ca", "c", "a"),
                link("ba", "b", "a"),
            ],
            ..LayoutData::default()
        };
        assert_eq!(
            Numbered::of(&data).cyclic_edges(),
            vec![false, true, true, false]
        );
    }

    /// The groups of a diagram of the type `kind`: for each its node, whether the edges run into it,
    /// and the edges, which are given as their start, their end, and the markers there.
    fn grouped(
        kind: &str,
        shaped: Option<(&str, &str)>,
        edges: &[(&str, &str, &str, &str)],
    ) -> Vec<(String, bool, Vec<usize>)> {
        let mut ids: Vec<&str> = edges.iter().flat_map(|edge| [edge.0, edge.1]).collect();
        ids.sort_unstable();
        ids.dedup();
        let shape = |id: &str| shaped.filter(|(at, _)| *at == id).map(|(_, shape)| shape);
        let data = LayoutData {
            diagram_type: kind.to_owned(),
            nodes: ids
                .into_iter()
                .map(|id| Node {
                    shape: shape(id).unwrap_or("rect").to_owned(),
                    ..node(id, None)
                })
                .collect(),
            edges: edges
                .iter()
                .enumerate()
                .map(|(index, &(start, end, at_start, at_end))| Edge {
                    arrow_type_start: at_start.to_owned(),
                    arrow_type_end: at_end.to_owned(),
                    ..link(&index.to_string(), start, end)
                })
                .collect(),
            ..LayoutData::default()
        };
        groups(&data)
            .into_iter()
            .map(|group| (group.node, group.incoming, group.edges))
            .collect()
    }

    /// An edge by its start, its end and its route.
    type Routed<'a> = (&'a str, &'a str, &'a [(f64, f64)]);

    /// A flowchart with the edges and their routes, as TALA places them.
    fn tala_layout(edges: &[Routed<'_>]) -> LayoutData {
        let mut ids: Vec<&str> = edges.iter().flat_map(|&(a, b, _)| [a, b]).collect();
        ids.sort_unstable();
        ids.dedup();
        LayoutData {
            diagram_type: markers::FLOWCHART.to_owned(),
            nodes: ids
                .into_iter()
                .map(|id| Node {
                    id: id.to_owned(),
                    ..Node::default()
                })
                .collect(),
            edges: edges
                .iter()
                .map(|&(start, end, points)| Edge {
                    start: start.to_owned(),
                    end: end.to_owned(),
                    ..edge(points)
                })
                .collect(),
            ..LayoutData::default()
        }
    }

    #[test]
    fn a_routed_edge_joins_a_line_at_each_of_its_ends() {
        let step: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (100.0, 100.0)];
        let (above, below): (&[_], &[_]) =
            (&[(0.0, 0.0), (100.0, 0.0)], &[(0.0, 100.0), (100.0, 100.0)]);
        let mut data = tala_layout(&[("a", "s", step), ("a", "d", above), ("b", "s", below)]);
        join_routed(&mut data);
        let [both, out, into] = <&[Edge; 3]>::try_from(&data.edges[..]).expect("three edges");
        let reach = crate::style::TURN_ROOM;
        let ends = [
            p(50.0 - reach, 0.0),
            p(50.0, 0.0),
            p(50.0, 100.0),
            p(50.0 + reach, 100.0),
        ];
        assert_eq!(both.points, ends);
        assert_eq!(
            (both.joins, both.arrow_type_end.as_str()),
            ((true, true), "none")
        );
        assert_eq!((out.points.len(), into.points.len()), (2, 2));
        // `b` has no edge to `d`, so the edges of the two groups do not run on one line.
        assert_ne!(out.line, into.line);

        // With that edge, all of them do.
        let back: &[(f64, f64)] = &[(0.0, 100.0), (50.0, 100.0), (50.0, 0.0), (100.0, 0.0)];
        let mut data = tala_layout(&[
            ("a", "s", step),
            ("a", "d", above),
            ("b", "s", below),
            ("b", "d", back),
        ]);
        join_routed(&mut data);
        assert!(
            data.edges
                .iter()
                .all(|edge| edge.line == data.edges[0].line)
        );
    }

    #[test]
    fn a_curve_an_invisible_edge_and_a_loop_join_no_line() {
        let route: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (100.0, 100.0)];
        let mut data = tala_layout(&[("a", "s", route), ("b", "s", route), ("s", "s", route)]);
        for change in [(|edge| edge.cubic_route = true) as fn(&mut Edge), |edge| {
            "invisible".clone_into(&mut edge.thickness)
        }] {
            let mut data = data.clone();
            change(&mut data.edges[0]);
            let before = data.edges.clone();
            join_routed(&mut data);
            for (edge, before) in data.edges.iter().zip(&before) {
                assert_eq!(edge.points, before.points);
                assert_eq!(edge.line, None);
            }
        }
        join_routed(&mut data);
        assert!(data.edges[0].line.is_some() && data.edges[2].line.is_none());
    }

    #[test]
    fn a_translucent_member_joins_a_line_that_turns_with_its_corner() {
        // Both edges turn into `s` at one point, one from above and one from below.
        let above: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (150.0, 100.0)];
        let below: &[(f64, f64)] = &[(0.0, 200.0), (50.0, 200.0), (50.0, 100.0), (150.0, 100.0)];
        let mut data = tala_layout(&[("a", "s", above), ("b", "s", below)]);
        for edge in &mut data.edges {
            edge.style = vec!["stroke-opacity: 0.5".to_owned()];
        }
        join_routed(&mut data);
        let member = &data.edges[1];
        let end = p(50.0 + crate::style::TURN_ROOM, 100.0);
        assert_eq!((member.points.last(), member.joins.1), (Some(&end), true));
    }

    #[test]
    fn a_member_meets_a_line_that_has_just_turned_where_its_rounding_ends() {
        let turn: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 160.0), (150.0, 160.0)];
        let reach = crate::style::TURN_ROOM;
        let member = |route: &[(f64, f64)], style: &str| {
            let mut data = tala_layout(&[("a", "s", turn), ("b", "s", route)]);
            for edge in &mut data.edges {
                edge.style = vec![style.to_owned()];
            }
            join_routed(&mut data);
            let edge = &data.edges[1];
            (edge.points.last().copied(), edge.joins.1)
        };
        // One pixel behind the turn, the line is still in its corner.
        let near: &[(f64, f64)] = &[(0.0, 310.0), (51.0, 310.0), (51.0, 160.0), (150.0, 160.0)];
        let end = Some(p(51.0 + reach, 160.0));
        assert_eq!(member(near, "stroke-opacity: 0.5"), (end, true));
        assert_eq!(member(near, ""), (end, true));
        // A short step has a smaller corner, and goes on to the end of the line's.
        let step: &[(f64, f64)] = &[(0.0, 164.0), (51.0, 164.0), (51.0, 160.0), (150.0, 160.0)];
        let end = Some(p(50.0 + reach / 2.0, 160.0));
        assert_eq!(member(step, "stroke-opacity: 0.5"), (end, false));
        assert_eq!(member(step, ""), (end, false));
        // Behind the corner, the line is on its run.
        let far: &[(f64, f64)] = &[(0.0, 310.0), (90.0, 310.0), (90.0, 160.0), (150.0, 160.0)];
        let end = Some(p(90.0, 160.75));
        assert_eq!(member(far, "stroke-opacity: 0.5"), (end, false));
    }

    #[test]
    fn a_translucent_member_joins_another_one_that_ends_square() {
        let lead: &[(f64, f64)] = &[(0.0, 0.0), (200.0, 0.0)];
        let long: &[(f64, f64)] = &[(0.0, 200.0), (100.0, 200.0), (100.0, 0.0), (200.0, 0.0)];
        let short: &[(f64, f64)] = &[(0.0, 100.0), (100.0, 100.0), (100.0, 0.0), (200.0, 0.0)];
        let mut data = tala_layout(&[("a", "s", lead), ("b", "s", long), ("c", "s", short)]);
        for edge in &mut data.edges {
            edge.style = vec!["opacity: 0.5".to_owned()];
        }
        join_routed(&mut data);
        assert_eq!(data.edges[1].points.last(), Some(&p(100.0, 0.75)));
        // The third edge draws nothing of the line that the second one draws.
        assert_eq!(data.edges[2].points, [p(0.0, 100.0), p(99.25, 100.0)]);
    }

    #[test]
    fn a_routed_edge_keeps_its_sideways_steps() {
        let step: &[(f64, f64)] = &[
            (0.0, 0.0),
            (46.0, 0.0),
            (46.0, 70.0),
            (50.0, 70.0),
            (50.0, 160.0),
            (200.0, 160.0),
        ];
        let below: &[(f64, f64)] = &[(0.0, 320.0), (50.0, 320.0), (50.0, 160.0), (200.0, 160.0)];
        let mut data = tala_layout(&[("a", "s", step), ("b", "s", below)]);
        join_routed(&mut data);
        let kept: Vec<Point> = step.iter().map(|&(x, y)| p(x, y)).collect();
        assert_eq!(data.edges[0].points[..4], kept[..4]);
        assert!(data.edges.iter().all(|edge| edge.line.is_some()));
    }

    #[test]
    fn parallel_edges_do_not_stand_for_a_missing_one() {
        // `b` has no edge to `d`, but there are as many edges as sources times targets.
        let into: &[(f64, f64)] = &[(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (100.0, 100.0)];
        let mut data = tala_layout(&[
            ("a", "s", into),
            ("a", "d", &[(0.0, 0.0), (100.0, 0.0)]),
            ("b", "s", &[(50.0, -50.0), (50.0, 100.0), (100.0, 100.0)]),
            ("a", "s", into),
        ]);
        join_routed(&mut data);
        assert_ne!(data.edges[1].line, data.edges[2].line);
    }

    #[test]
    fn many_edges_join_one_line() {
        let routes: Vec<[(f64, f64); 4]> = (1..=1000)
            .map(|at| 50.0 * f64::from(at))
            .map(|y| [(0.0, y), (50.0, y), (50.0, 0.0), (100.0, 0.0)])
            .collect();
        let names: Vec<String> = (0..routes.len()).map(|at| format!("n{at}")).collect();
        let edges: Vec<Routed<'_>> = names
            .iter()
            .zip(&routes)
            .map(|(name, route)| (name.as_str(), "s", &route[..]))
            .collect();
        let mut data = tala_layout(&edges);
        join_routed(&mut data);
        // The longest edge draws the line, and every other one its own first part and a corner.
        let own = data.edges.iter().filter(|edge| edge.points.len() == 3);
        assert_eq!(own.count(), 999);
        assert_eq!(data.edges[999].points.len(), 4);

        // Edges on one route have nothing of their own to draw.
        let mut data = tala_layout(&vec![("a", "s", &[(0.0, 0.0), (100.0, 0.0)][..]); 1000]);
        join_routed(&mut data);
        // Two of them draw one half each, the first the one with the marker.
        assert_eq!(data.edges[0].points, [p(50.0, 0.0), p(100.0, 0.0)]);
        assert_eq!(data.edges[1].points, [p(0.0, 0.0), p(50.0, 0.0)]);
        let rest = [p(25.0, 0.0), p(50.0, 0.0)];
        assert!(data.edges[2..].iter().all(|edge| edge.points == rest));
    }

    #[test]
    fn a_relation_merges_only_with_its_own_kind() {
        // Two relations of `x` have the same marker there, and a third one differs at its far end.
        let edges = [
            ("x", "a", "only_one", "zero_or_more"),
            ("x", "b", "only_one", "zero_or_more"),
            ("x", "c", "only_one", "one_or_more"),
        ];
        let two = [("x".to_owned(), false, vec![0, 1])];
        assert_eq!(grouped(markers::ER, None, &edges), two);
        assert_eq!(grouped(markers::CLASS, None, &edges), two);
        // The far end of any other edge says nothing about the end it shares.
        let all = [("x".to_owned(), false, vec![0, 1, 2])];
        assert_eq!(grouped(markers::FLOWCHART, None, &edges), all);
    }

    #[test]
    fn a_generalization_is_left_to_the_tree() {
        let edges = [
            ("x", "a", "extension", "none"),
            ("x", "b", "extension", "none"),
            ("x", "c", "composition", "none"),
            ("x", "d", "composition", "none"),
        ];
        let parts = [("x".to_owned(), false, vec![2, 3])];
        assert_eq!(grouped(markers::CLASS, None, &edges), parts);
    }

    #[test]
    fn the_bar_of_a_fork_keeps_its_lines_apart() {
        let edges = [
            ("a", "bar", "none", "arrow_barb"),
            ("b", "bar", "none", "arrow_barb"),
            ("bar", "c", "none", "arrow_barb"),
            ("bar", "d", "none", "arrow_barb"),
            ("c", "e", "none", "arrow_barb"),
            ("d", "e", "none", "arrow_barb"),
        ];
        let at_e = [("e".to_owned(), true, vec![4, 5])];
        for shape in ["fork", "join"] {
            assert_eq!(grouped("stateDiagram", Some(("bar", shape)), &edges), at_e);
        }
        assert_eq!(grouped("stateDiagram", None, &edges).len(), 3);
    }

    #[test]
    fn the_branches_of_a_choice_run_together_only_where_all_are_alike() {
        let choice = Some(("c", "choice"));
        let arrow = "arrow_barb";
        let alike = [
            ("a", "c", "none", arrow),
            ("b", "c", "none", arrow),
            ("c", "d", "none", arrow),
            ("c", "e", "none", arrow),
        ];
        let into = ("c".to_owned(), true, vec![0, 1]);
        let both = [into.clone(), ("c".to_owned(), false, vec![2, 3])];
        assert_eq!(grouped("stateDiagram", choice, &alike), both);
        // A third branch of another kind takes a corner of its own, and so do these two.
        let mixed = [&alike[..], &[("c", "f", "arrow_point", arrow)]].concat();
        assert_eq!(grouped("stateDiagram", choice, &mixed), [into]);
        assert_eq!(grouped("stateDiagram", None, &mixed), both);
        // Nor does the line of a state that other states reach too leave the choice two of three.
        let shared = ["d", "e", "f"].map(|end| ("c", end, "none", arrow));
        let others = ["g", "h", "i"].map(|start| (start, "d", "none", arrow));
        let edges = [shared, others].concat();
        let into = ("d".to_owned(), true, vec![0, 3, 4, 5]);
        let both = [into, ("c".to_owned(), false, vec![1, 2])];
        assert_eq!(grouped("stateDiagram", choice, &edges), both[..1]);
        assert_eq!(grouped("stateDiagram", None, &edges), both);
    }

    #[test]
    fn a_port_reaches_past_the_marker_of_its_edges() {
        let depth = |incoming: bool, start: &str, end: &str, width: f64| {
            let data = LayoutData {
                nodes: vec![Node {
                    width: Some(width),
                    ..node("x", None)
                }],
                edges: vec![Edge {
                    arrow_type_start: start.to_owned(),
                    arrow_type_end: end.to_owned(),
                    ..Edge::default()
                }],
                ..LayoutData::default()
            };
            let group = Group {
                node: "x".to_owned(),
                incoming,
                edges: vec![0],
            };
            let mut graph = JsonNode {
                children: vec![placed("x", 0.0, &[])],
                ..JsonNode::default()
            };
            share_ports(&mut graph, &data, &[group]);
            graph.children[0].ports[0].height.expect("a height")
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // The room of an arrowhead, whether or not there is one, and none where the edges leave
        // without a marker or the node is too small.
        assert!(near(depth(true, "none", "arrow_point", 100.0), JOIN_ROOM));
        assert!(near(depth(true, "none", "none", 100.0), JOIN_ROOM));
        assert!(near(depth(false, "none", "arrow_point", 100.0), 0.0));
        assert!(near(depth(true, "none", "arrow_point", 14.0), 0.0));
        // A longer marker takes as much more room, at either end.
        let diamond = JOIN_ROOM + markers::length("composition") - ARROW_LENGTH;
        assert!(diamond > JOIN_ROOM + 7.0);
        assert!(near(depth(false, "composition", "none", 100.0), diamond));
        assert!(near(depth(true, "none", "composition", 100.0), diamond));
    }

    fn placed(id: &str, x: f64, ports: &[f64]) -> JsonNode {
        JsonNode {
            id: id.to_owned(),
            x: Some(x),
            y: Some(60.0),
            width: Some(40.0),
            height: Some(20.0),
            ports: ports
                .iter()
                .map(|&px| JsonPort {
                    id: format!("{id}-port"),
                    x: Some(px),
                    y: Some(0.0),
                    ..JsonPort::default()
                })
                .collect(),
            ..JsonNode::default()
        }
    }

    fn routed(id: &str, section: &str) -> ferrigura_elk::json::JsonEdge {
        ferrigura_elk::json::JsonEdge {
            id: id.to_owned(),
            sections: vec![ferrigura_elk::json::JsonEdgeSection {
                id: section.to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn twins_take_the_places_and_routes_of_the_order_of_the_text() {
        // `a` comes first in the text but stands right of `b`; `c` and `d` hold parallel edges,
        // and `z` has no size: neither are twins.
        let data = LayoutData {
            nodes: ["p", "a", "b", "c", "d", "z", "q", "m", "n"]
                .iter()
                .map(|id| node(id, None))
                .collect(),
            edges: vec![
                link("pa", "p", "a"),
                link("pb", "p", "b"),
                link("cd1", "c", "d"),
                link("cd2", "c", "d"),
                link("qm", "q", "m"),
                link("qn", "q", "n"),
            ],
            ..LayoutData::default()
        };
        let mut graph = JsonNode {
            children: vec![
                placed("p", 50.0, &[]),
                placed("a", 100.0, &[30.0]),
                placed("b", 0.0, &[10.0]),
                placed("c", 200.0, &[]),
                placed("d", 260.0, &[]),
                JsonNode {
                    id: "z".to_owned(),
                    ..JsonNode::default()
                },
                placed("q", 350.0, &[]),
                placed("m", 400.0, &[5.0]),
                placed("n", 300.0, &[]),
            ],
            edges: vec![routed("pa", "right"), routed("pb", "left")],
            ..JsonNode::default()
        };
        keep_twin_order(&mut graph, &data, &groups(&data));
        let at = |id: &str| {
            let node = graph
                .children
                .iter()
                .find(|node| node.id == id)
                .expect("a node");
            (node.x, node.ports.first().and_then(|port| port.x))
        };
        assert_eq!(at("a"), (Some(0.0), Some(10.0)));
        assert_eq!(at("b"), (Some(100.0), Some(30.0)));
        assert_eq!(at("c"), (Some(200.0), None));
        // A twin with other ports than its slot keeps its own.
        assert_eq!(at("m"), (Some(300.0), Some(5.0)));
        assert_eq!(at("n"), (Some(400.0), None));
        let section = |id: &str| {
            graph
                .edges
                .iter()
                .find(|edge| edge.id == id)
                .expect("an edge")
                .sections[0]
                .id
                .clone()
        };
        assert_eq!(section("pa"), "left");
        assert_eq!(section("pb"), "right");
    }

    #[test]
    fn an_edge_between_two_twins_that_move_takes_the_route_between_their_places() {
        // `a` and `b` have the same edges to `c` and `d`, and both pairs stand against the order
        // of the text.
        let data = LayoutData {
            nodes: ["a", "b", "c", "d"]
                .iter()
                .map(|id| node(id, None))
                .collect(),
            edges: vec![
                link("ac", "a", "c"),
                link("ad", "a", "d"),
                link("bc", "b", "c"),
                link("bd", "b", "d"),
            ],
            ..LayoutData::default()
        };
        let below = |id: &str, x: f64| JsonNode {
            y: Some(160.0),
            ..placed(id, x, &[])
        };
        let mut graph = JsonNode {
            children: vec![
                placed("a", 100.0, &[]),
                placed("b", 0.0, &[]),
                below("c", 100.0),
                below("d", 0.0),
            ],
            edges: ["ac", "ad", "bc", "bd"]
                .iter()
                .map(|id| routed(id, id))
                .collect(),
            ..JsonNode::default()
        };
        keep_twin_order(&mut graph, &data, &groups(&data));
        let xs: Vec<Option<f64>> = graph.children.iter().map(|node| node.x).collect();
        assert_eq!(xs, [Some(0.0), Some(100.0), Some(0.0), Some(100.0)]);
        let routes: Vec<&str> = graph
            .edges
            .iter()
            .map(|edge| edge.sections[0].id.as_str())
            .collect();
        assert_eq!(routes, ["bd", "bc", "ad", "ac"]);
    }
}
