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
//! An edge is a member where it carries no label, is visible, and connects two nodes that are
//! not groups, outside any cycle: ELK would turn a cyclic edge around and give it the other end of
//! its port. Two edges between the same two nodes keep their own ports, as do edges that differ
//! in their line, their classes, their styles or the arrowhead at that end.

use std::collections::{HashMap, HashSet};

use ferrigura_elk::json::{JsonNode, JsonPort, LayoutOptions};
use serde_json::Value as Json;

use crate::unified::Config;
use crate::unified::data::{Edge, LayoutData};
use crate::unified::geom::Point;

/// How close two coordinates must be to count as one.
const EPSILON: f64 = 0.5;

/// The room a shared port into a node keeps beyond the room of a turn, so that a rounded join
/// ends clear of the arrowhead.
const JOIN_ROOM: f64 = 12.0;

/// The margin ELK keeps around the ports of a side (`PORTS_SURROUNDING_MARGIN` of the drawing).
const SPREAD_MARGIN: f64 = 12.0;

/// Whether a flowchart's edges merge in this view: in the default look, unless `elk.mergeEdges`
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
    let groups_of: HashSet<&str> = data
        .nodes
        .iter()
        .filter(|node| node.is_group)
        .map(|node| node.id.as_str())
        .collect();
    let known: HashSet<&str> = data.nodes.iter().map(|node| node.id.as_str()).collect();
    let mut pairs: HashMap<(&str, &str), usize> = HashMap::new();
    for edge in &data.edges {
        *pairs.entry((&edge.start, &edge.end)).or_default() += 1;
    }
    let cyclic = cyclic_edges(data);
    let eligible = |(index, edge): &(usize, &Edge)| {
        edge.label.trim().is_empty()
            && edge.terminals.is_empty()
            && edge.start != edge.end
            && edge.thickness != "invisible"
            && known.contains(edge.start.as_str())
            && known.contains(edge.end.as_str())
            && !groups_of.contains(edge.start.as_str())
            && !groups_of.contains(edge.end.as_str())
            && pairs[&(edge.start.as_str(), edge.end.as_str())] == 1
            && !cyclic[*index]
    };
    let mut groups: Vec<Group> = Vec::new();
    let mut found: HashMap<(&str, bool, String), usize> = HashMap::new();
    for (index, edge) in data.edges.iter().enumerate().filter(eligible) {
        for incoming in [true, false] {
            let node = if incoming { &edge.end } else { &edge.start };
            let key = (node.as_str(), incoming, style_key(edge, incoming));
            match found.get(&key) {
                Some(&group) => groups[group].edges.push(index),
                None => {
                    found.insert(key, groups.len());
                    groups.push(Group {
                        node: node.clone(),
                        incoming,
                        edges: vec![index],
                    });
                }
            }
        }
    }
    groups.retain(|group| group.edges.len() > 1);
    truthful(data, groups)
}

/// The groups whose lines tell no lies. ELK routes the edges that share ports through one
/// another as one hyperedge, so an edge in a group at each end chains the two groups into one
/// line. That line claims every source of the chain reaches every target, which holds only where
/// the chain connects each of its sources to each of its targets. Any other chain gives each
/// edge one group at most: the larger groups first, the groups into a node before the groups
/// out of one, and a group left with fewer than two edges goes.
fn truthful(data: &LayoutData, groups: Vec<Group>) -> Vec<Group> {
    let mut chain: Vec<usize> = (0..groups.len()).collect();
    fn root(chain: &mut [usize], mut at: usize) -> usize {
        while chain[at] != at {
            chain[at] = chain[chain[at]];
            at = chain[at];
        }
        at
    }
    let mut first_group: HashMap<usize, usize> = HashMap::new();
    for (at, group) in groups.iter().enumerate() {
        for &edge in &group.edges {
            if let Some(&other) = first_group.get(&edge) {
                let (a, b) = (root(&mut chain, at), root(&mut chain, other));
                chain[a] = b;
            } else {
                first_group.insert(edge, at);
            }
        }
    }
    let mut chains: HashMap<usize, Vec<usize>> = HashMap::new();
    for at in 0..groups.len() {
        chains.entry(root(&mut chain, at)).or_default().push(at);
    }
    let mut keep: Vec<Option<Vec<usize>>> = vec![None; groups.len()];
    for members in chains.values() {
        let edges: HashSet<usize> = members
            .iter()
            .flat_map(|&at| groups[at].edges.iter().copied())
            .collect();
        let sources: HashSet<&str> = edges
            .iter()
            .map(|&e| data.edges[e].start.as_str())
            .collect();
        let targets: HashSet<&str> = edges.iter().map(|&e| data.edges[e].end.as_str()).collect();
        if members.len() == 1 || edges.len() == sources.len() * targets.len() {
            for &at in members {
                keep[at] = Some(groups[at].edges.clone());
            }
            continue;
        }
        let mut order = members.clone();
        order.sort_by_key(|&at| {
            (
                std::cmp::Reverse(groups[at].edges.len()),
                !groups[at].incoming,
                at,
            )
        });
        let mut taken: HashSet<usize> = HashSet::new();
        for at in order {
            let left: Vec<usize> = groups[at]
                .edges
                .iter()
                .copied()
                .filter(|edge| !taken.contains(edge))
                .collect();
            if left.len() > 1 {
                taken.extend(left.iter().copied());
                keep[at] = Some(left);
            }
        }
    }
    groups
        .into_iter()
        .zip(keep)
        .filter_map(|(group, edges)| edges.map(|edges| Group { edges, ..group }))
        .collect()
}

/// What must be equal for two ends to share a port: the line, the classes, the styles, the
/// animation and the arrowhead at that end.
fn style_key(edge: &Edge, incoming: bool) -> String {
    let arrow = if incoming {
        &edge.arrow_type_end
    } else {
        &edge.arrow_type_start
    };
    [
        edge.thickness.as_str(),
        edge.pattern.as_str(),
        edge.classes.as_str(),
        &edge.css_compiled_styles.join(";"),
        &edge.style.join(";"),
        arrow,
        &format!("{:?}", edge.animate),
        edge.animation.as_deref().unwrap_or(""),
        edge.look.as_str(),
    ]
    .join("\u{1}")
}

/// Whether each edge lies on a cycle of the graph that its nodes' lowest common group lays out,
/// where each node stands for the child of that group that holds it.
fn cyclic_edges(data: &LayoutData) -> Vec<bool> {
    let parent: HashMap<&str, &str> = data
        .nodes
        .iter()
        .filter_map(|node| Some((node.id.as_str(), node.parent_id.as_deref()?)))
        .collect();
    let chain = |id: &str| -> Vec<String> {
        let mut chain = vec![id.to_owned()];
        let mut current = id;
        while let Some(&up) = parent.get(current) {
            if chain.len() > parent.len() + 1 {
                break;
            }
            chain.push(up.to_owned());
            current = up;
        }
        chain
    };
    // The level of each edge and its two ends there.
    let mut levels: HashMap<Option<String>, Vec<(usize, String, String)>> = HashMap::new();
    for (index, edge) in data.edges.iter().enumerate() {
        if edge.start == edge.end {
            continue;
        }
        let (from, to) = (chain(&edge.start), chain(&edge.end));
        let shared = from.iter().find(|id| to.contains(id)).cloned();
        let below = |chain: &[String]| match &shared {
            Some(level) => chain
                .iter()
                .position(|id| id == level)
                .and_then(|at| at.checked_sub(1))
                .map(|at| chain[at].clone()),
            None => chain.last().cloned(),
        };
        let (Some(from), Some(to)) = (below(&from), below(&to)) else {
            continue;
        };
        levels.entry(shared).or_default().push((index, from, to));
    }
    let mut cyclic = vec![false; data.edges.len()];
    for edges in levels.values() {
        let component = components(
            edges
                .iter()
                .map(|(_, from, to)| (from.as_str(), to.as_str())),
        );
        for (index, from, to) in edges {
            if from != to && component[from.as_str()] == component[to.as_str()] {
                cyclic[*index] = true;
            }
        }
    }
    cyclic
}

/// The strongly connected component of every node of a directed graph, by Kosaraju's method.
fn components<'a>(
    edges: impl Iterator<Item = (&'a str, &'a str)> + Clone,
) -> HashMap<&'a str, usize> {
    let mut forward: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut backward: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut nodes: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (from, to) in edges {
        forward.entry(from).or_default().push(to);
        backward.entry(to).or_default().push(from);
        for node in [from, to] {
            if seen.insert(node) {
                nodes.push(node);
            }
        }
    }
    // The nodes in the order their depth-first searches finish.
    let mut finished: Vec<&str> = Vec::with_capacity(nodes.len());
    let mut visited: HashSet<&str> = HashSet::new();
    for &root in &nodes {
        if !visited.insert(root) {
            continue;
        }
        let mut stack: Vec<(&str, usize)> = vec![(root, 0)];
        while let Some((node, next)) = stack.pop() {
            let after = forward.get(node).map_or(&[][..], Vec::as_slice);
            if let Some(&child) = after.get(next) {
                stack.push((node, next + 1));
                if visited.insert(child) {
                    stack.push((child, 0));
                }
            } else {
                finished.push(node);
            }
        }
    }
    let mut component: HashMap<&str, usize> = HashMap::new();
    for (count, &root) in finished.iter().rev().enumerate() {
        if component.contains_key(root) {
            continue;
        }
        component.insert(root, count);
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            for &before in backward.get(node).into_iter().flatten() {
                if !component.contains_key(before) {
                    component.insert(before, count);
                    stack.push(before);
                }
            }
        }
    }
    component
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
        // A port into a node reaches out from it along the flow, so that the layout keeps the
        // junction that far further off: the joins then end clear of the arrowhead. A node too
        // small to spread its ports over its side (a start or stop circle) keeps a flat port:
        // the drawing moves such a node onto the port's end, which must then lie on its border.
        let across = matches!(data.direction.as_str(), "LR" | "RL");
        let side = data
            .nodes
            .iter()
            .find(|node| node.id == group.node)
            .and_then(|node| if across { node.height } else { node.width })
            .unwrap_or(0.0);
        let depth = if group.incoming && side >= 2.0 * SPREAD_MARGIN {
            JOIN_ROOM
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
/// orders them; any order draws the same lines, so each twin takes the place, and each of its
/// edges the route, that the order of the text gives it.
fn keep_twin_order(graph: &mut JsonNode, data: &LayoutData, groups: &[Group]) {
    // The group of each end of each edge, by edge index: (at its start, at its end).
    let mut grouped: HashMap<(usize, bool), usize> = HashMap::new();
    for (at, group) in groups.iter().enumerate() {
        for &edge in &group.edges {
            grouped.insert((edge, group.incoming), at);
        }
    }
    // Each end of a node: the node at the other end, the group there, and whether its own end
    // is in a group.
    type End<'a> = (&'a str, Option<usize>, bool);
    let mut ends: HashMap<&str, (Vec<End<'_>>, Vec<End<'_>>)> = HashMap::new();
    let mut unfit: HashSet<&str> = data
        .nodes
        .iter()
        .filter(|node| node.is_group)
        .map(|node| node.id.as_str())
        .collect();
    let mut edge_of: HashMap<(&str, &str), &str> = HashMap::new();
    for (index, edge) in data.edges.iter().enumerate() {
        let (start, end) = (edge.start.as_str(), edge.end.as_str());
        if start == end || !edge.label.trim().is_empty() || !edge.terminals.is_empty() {
            unfit.extend([start, end]);
        }
        if edge_of.insert((start, end), edge.id.as_str()).is_some() {
            unfit.extend([start, end]);
        }
        let (at_start, at_end) = (grouped.get(&(index, false)), grouped.get(&(index, true)));
        ends.entry(end)
            .or_default()
            .0
            .push((start, at_start.copied(), at_end.is_some()));
        ends.entry(start)
            .or_default()
            .1
            .push((end, at_end.copied(), at_start.is_some()));
    }
    let mut boxes: HashMap<String, [f64; 4]> = HashMap::new();
    collect_boxes(graph, &mut boxes);
    // Twins share their group, the ends of their edges and their size.
    type Class<'a> = (Option<&'a str>, Vec<End<'a>>, Vec<End<'a>>);
    let mut classes: HashMap<Class<'_>, Vec<&str>> = HashMap::new();
    for node in &data.nodes {
        let id = node.id.as_str();
        let Some((incoming, outgoing)) = ends.get(id) else {
            continue;
        };
        if unfit.contains(id) || !boxes.contains_key(id) {
            continue;
        }
        let (mut incoming, mut outgoing) = (incoming.clone(), outgoing.clone());
        incoming.sort_unstable();
        outgoing.sort_unstable();
        classes
            .entry((node.parent_id.as_deref(), incoming, outgoing))
            .or_default()
            .push(id);
    }
    let mut places: HashMap<String, String> = HashMap::new();
    let mut routes: HashMap<String, String> = HashMap::new();
    for ((_, incoming, outgoing), members) in &classes {
        let mut rows: Vec<Vec<&str>> = Vec::new();
        for &member in members {
            let at = boxes[member];
            match rows.iter_mut().find(|row| {
                let other = boxes[row[0]];
                (other[2] - at[2]).abs() < EPSILON
                    && (other[3] - at[3]).abs() < EPSILON
                    && ((other[0] - at[0]).abs() < EPSILON || (other[1] - at[1]).abs() < EPSILON)
            }) {
                Some(row) => row.push(member),
                None => rows.push(vec![member]),
            }
        }
        for row in rows.into_iter().filter(|row| row.len() > 1) {
            let across = usize::from((boxes[row[0]][1] - boxes[row[1]][1]).abs() < EPSILON);
            let mut slots = row.clone();
            slots.sort_by(|a, b| boxes[*a][1 - across].total_cmp(&boxes[*b][1 - across]));
            for (&member, &slot) in row.iter().zip(&slots) {
                if member == slot {
                    continue;
                }
                places.insert(member.to_owned(), slot.to_owned());
                for &(other, _, _) in incoming {
                    routes.insert(
                        edge_of[&(other, member)].to_owned(),
                        edge_of[&(other, slot)].to_owned(),
                    );
                }
                for &(other, _, _) in outgoing {
                    routes.insert(
                        edge_of[&(member, other)].to_owned(),
                        edge_of[&(slot, other)].to_owned(),
                    );
                }
            }
        }
    }
    if places.is_empty() {
        return;
    }
    let mut nodes: HashMap<String, JsonNode> = HashMap::new();
    let mut edges: HashMap<String, ferrigura_elk::json::JsonEdge> = HashMap::new();
    collect_copies(graph, &places, &routes, &mut nodes, &mut edges);
    move_twins(graph, &places, &routes, &nodes, &edges);
}

/// The place and size of every node, `[x, y, width, height]`, relative to its group.
fn collect_boxes(graph: &JsonNode, boxes: &mut HashMap<String, [f64; 4]>) {
    for child in &graph.children {
        if let (Some(x), Some(y), Some(width), Some(height)) =
            (child.x, child.y, child.width, child.height)
        {
            boxes.insert(child.id.clone(), [x, y, width, height]);
        }
        collect_boxes(child, boxes);
    }
}

fn collect_copies(
    graph: &JsonNode,
    places: &HashMap<String, String>,
    routes: &HashMap<String, String>,
    nodes: &mut HashMap<String, JsonNode>,
    edges: &mut HashMap<String, ferrigura_elk::json::JsonEdge>,
) {
    let wanted_places: HashSet<&String> = places.values().collect();
    let wanted_routes: HashSet<&String> = routes.values().collect();
    for child in &graph.children {
        if wanted_places.contains(&child.id) {
            nodes.insert(child.id.clone(), child.clone());
        }
        collect_copies(child, places, routes, nodes, edges);
    }
    for edge in &graph.edges {
        if wanted_routes.contains(&edge.id) {
            edges.insert(edge.id.clone(), edge.clone());
        }
    }
}

fn move_twins(
    graph: &mut JsonNode,
    places: &HashMap<String, String>,
    routes: &HashMap<String, String>,
    nodes: &HashMap<String, JsonNode>,
    edges: &HashMap<String, ferrigura_elk::json::JsonEdge>,
) {
    for child in &mut graph.children {
        if let Some(slot) = places.get(&child.id).and_then(|slot| nodes.get(slot)) {
            child.x = slot.x;
            child.y = slot.y;
            if child.ports.len() == slot.ports.len() {
                for (port, from) in child.ports.iter_mut().zip(&slot.ports) {
                    port.x = from.x;
                    port.y = from.y;
                }
            }
        }
        move_twins(child, places, routes, nodes, edges);
    }
    for edge in &mut graph.edges {
        if let Some(route) = routes.get(&edge.id).and_then(|route| edges.get(route)) {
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
/// it: the ends into nodes first, then the ends out of them.
pub(crate) fn join(edges: &mut [Edge], groups: &[Group]) {
    for incoming in [true, false] {
        for group in groups.iter().filter(|group| group.incoming == incoming) {
            join_group(edges, &group.edges, incoming);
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

fn join_group(edges: &mut [Edge], members: &[usize], incoming: bool) {
    let toward = |edge: &Edge| -> Vec<Point> {
        let points: Vec<Point> = if incoming {
            edge.points.clone()
        } else {
            edge.points.iter().rev().copied().collect()
        };
        straighten_steps(simplify(&points))
    };
    let mut routes: Vec<Route> = members
        .iter()
        .map(|&index| Route {
            index,
            points: toward(&edges[index]),
        })
        .filter(|route| route.points.len() >= 2)
        .collect();
    let Some(end) = routes
        .first()
        .and_then(|route| route.points.last().copied())
    else {
        return;
    };
    if routes.len() < 2
        || routes
            .iter()
            .any(|route| route.points[route.points.len() - 1].distance(end) > EPSILON)
    {
        return;
    }
    // The lead draws the route with the fewest turns, the longest of those: a route that runs
    // straight through a junction draws it, and the routes that turn there join it with their
    // corners. The others stop where they meet what is drawn, the one that runs longest on its
    // own first, so that each meets a line where it turns onto it.
    let lead = (0..routes.len())
        .min_by(|&a, &b| {
            let (x, y) = (&routes[a].points, &routes[b].points);
            x.len()
                .cmp(&y.len())
                .then(length(y).total_cmp(&length(x)))
                .then(a.cmp(&b))
        })
        .unwrap_or(0);
    let lead = routes.remove(lead);
    edges[lead.index].merged = true;
    for route in &routes {
        edges[route.index].merged = true;
    }
    // The lead draws its route without the steps taken out of it.
    edges[lead.index].points = if incoming {
        lead.points.clone()
    } else {
        lead.points.iter().rev().copied().collect()
    };
    let mut drawn: Vec<(Point, Point)> = segments(&lead.points);
    while !routes.is_empty() {
        let best = routes
            .iter()
            .enumerate()
            .filter_map(|(at, route)| contact(&route.points, &drawn).map(|contact| (at, contact)))
            .max_by(|(a, x), (b, y)| x.length.total_cmp(&y.length).then(b.cmp(a)));
        let Some((at, contact)) = best else {
            break;
        };
        let route = routes.remove(at);
        let edge = &mut edges[route.index];
        let mut kept = contact.kept;
        let mut joined = false;
        match (contact.turn, translucent_width(edge)) {
            (Some(direction), None) => {
                let corner = *kept.last().unwrap_or(&end);
                let reach = crate::style::TURN_ROOM.min(contact.room);
                kept.push(Point::new(
                    direction.x.mul_add(reach, corner.x),
                    direction.y.mul_add(reach, corner.y),
                ));
                joined = true;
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
                if let Some(reach) = corner_reach(&kept, &drawn)
                    && let [.., before, last] = kept.as_mut_slice()
                {
                    let along = unit(*before, *last);
                    *last = Point::new(
                        along.x.mul_add(reach, last.x),
                        along.y.mul_add(reach, last.y),
                    );
                }
            }
        }
        drawn.extend(segments(&kept));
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

/// How far a route that runs straight onto the drawn lines `drawn` must go on past its last point
/// to meet them: where it stops at a turn of a drawn line, that line rounds the turn and starts
/// on the route's own line only where its corner ends. `None` where the route stops at no turn.
fn corner_reach(kept: &[Point], drawn: &[(Point, Point)]) -> Option<f64> {
    let [.., before, last] = kept else {
        return None;
    };
    let along = unit(*before, *last);
    let off = |p: Point| {
        (p.x - last.x)
            .mul_add(along.y, -((p.y - last.y) * along.x))
            .abs()
    };
    let ahead = |p: Point| (p.x - last.x).mul_add(along.x, (p.y - last.y) * along.y);
    let from_last = |(c, d): &(Point, Point)| {
        if c.distance(*last) <= EPSILON {
            Some((*c, *d))
        } else if d.distance(*last) <= EPSILON {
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

/// Where a route meets the drawn lines `drawn` such that it runs on them up to its end; `None`
/// where its last part is not drawn, or where all of it is.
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
    let (at, from) = start?;
    let (a, b) = (route[at], route[at + 1]);
    let run = a.distance(b);
    let point = if from <= EPSILON {
        a
    } else {
        Point::new(
            (b.x - a.x).mul_add(from / run, a.x),
            (b.y - a.y).mul_add(from / run, a.y),
        )
    };
    let mut kept = route[..=at].to_vec();
    if from > EPSILON {
        kept.push(point);
    }
    if kept.len() < 2 {
        return None;
    }
    // A route that reaches the line at one of its own turns turns onto it there.
    let turn = (from <= EPSILON)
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
        room: run,
    })
}

/// How far from `a` the part of the segment from `a` to `b` begins that the drawn lines cover up
/// to `b`; `None` where they do not cover `b`.
fn covered_tail(a: Point, b: Point, drawn: &[(Point, Point)]) -> Option<f64> {
    let run = a.distance(b);
    if run <= EPSILON {
        return None;
    }
    let along = unit(a, b);
    let off = |p: Point| (p.x - a.x).mul_add(along.y, -((p.y - a.y) * along.x)).abs();
    let at = |p: Point| (p.x - a.x).mul_add(along.x, (p.y - a.y) * along.y);
    let spans: Vec<(f64, f64)> = drawn
        .iter()
        .filter(|(c, d)| off(*c) <= EPSILON && off(*d) <= EPSILON)
        .map(|(c, d)| {
            let (s, e) = (at(*c), at(*d));
            (s.min(e), s.max(e))
        })
        .filter(|(s, e)| *e >= -EPSILON && *s <= run + EPSILON)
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

    #[test]
    fn members_stop_where_they_turn_onto_the_drawn_line() {
        let mut edges = vec![
            edge(&[(64.0, 58.0), (64.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
            edge(&[(212.0, 58.0), (212.0, 114.0)]),
            edge(&[(384.0, 58.0), (384.0, 88.0), (212.0, 88.0), (212.0, 114.0)]),
        ];
        join_group(&mut edges, &[0, 1, 2], true);
        assert!(edges.iter().all(|edge| edge.merged));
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
        join_group(&mut edges, &[0, 1], true);
        assert!(edges.iter().all(|edge| !edge.merged));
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
        let kept = [p(206.0, 300.0), p(206.0, 506.0)];
        let reach = corner_reach(&kept, &drawn).expect("a reach");
        assert!((reach - crate::style::TURN_ROOM / 2.0).abs() < 1e-9);
        // A member that meets the drawn line away from a turn stops where it meets it.
        let straight = [(p(206.0, 400.0), p(206.0, 578.0))];
        assert_eq!(corner_reach(&kept, &straight), None);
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
        join_group(&mut edges, &[0, 1, 2], false);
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
        join_group(&mut edges, &[0, 1, 2], true);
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
        join_group(&mut edges, &[0, 1], true);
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
        join_group(&mut edges, &[0, 1], true);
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
        join_group(&mut edges, &[0, 1], true);
        assert_eq!(edges[1].points.last(), Some(&p(0.0, 40.0)));
    }

    #[test]
    fn a_member_the_lead_covers_whole_keeps_its_route() {
        let mut edges = vec![
            edge(&[(0.0, -80.0), (0.0, 100.0)]),
            edge(&[(0.0, -50.0), (0.0, 100.0)]),
        ];
        join_group(&mut edges, &[0, 1], true);
        assert_eq!(edges[1].points, vec![p(0.0, -50.0), p(0.0, 100.0)]);
        assert_eq!(edges[1].arrow_type_end, "arrow_point");
    }

    #[test]
    fn a_group_without_a_shared_end_is_left_alone() {
        let mut edges = vec![
            edge(&[(0.0, 0.0), (0.0, 100.0)]),
            edge(&[(50.0, 0.0), (50.0, 100.0)]),
        ];
        let before = edges.clone();
        join_group(&mut edges, &[], true);
        join_group(&mut edges, &[0, 1], true);
        assert_eq!(
            edges.iter().map(|edge| &edge.points).collect::<Vec<_>>(),
            before.iter().map(|edge| &edge.points).collect::<Vec<_>>()
        );
    }

    #[test]
    fn degenerate_routes_meet_nothing() {
        assert_eq!(corner_reach(&[p(0.0, 0.0)], &[]), None);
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
        assert_eq!(cyclic_edges(&data), vec![false, true, true, false]);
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
}
