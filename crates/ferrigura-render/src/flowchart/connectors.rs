//! Connectors: the longest edges of a dense flowchart cut in two (`elk.connectors`). A cut edge is
//! left out of the layout. In its place, its source leads to a small exit marker and an entry
//! marker leads to its target, both with the same letter, as the off-page connectors of a classic
//! flowchart. Each marker links to its partner. See `docs/diagrams/flowchart.md#connectors`.
//!
//! The edges to cut are chosen on the diagram as ELK lays it out whole ([`select`]), and the
//! diagram is then laid out again with the markers in their place.

use std::collections::{HashMap, HashSet};

use crate::unified::Config;
use crate::unified::data::{Edge, LayoutData, Node};
use crate::unified::geom::Point;

/// The least number of nodes of a diagram that gets connectors.
pub(crate) const MIN_NODES: usize = 16;
/// The least number of edges of a diagram that gets connectors.
pub(crate) const MIN_EDGES: usize = 20;
/// How many times the median route an edge's route is at least, to start a connector.
pub(crate) const LONG: f64 = 4.0;
/// How many times the median route an edge's route is at least, to join a connector into its
/// target that a longer edge starts.
pub(crate) const SHARE: f64 = 2.0;
/// The most connectors (letters) of one diagram.
pub(crate) const MAX_LETTERS: usize = 6;
/// One connector for this many edges at most.
pub(crate) const EDGES_PER_LETTER: usize = 10;

/// The shape of an exit marker, where a cut edge leaves its source.
pub(crate) const EXIT_SHAPE: &str = "connectorExit";
/// The shape of an entry marker, where a cut edge reaches its target.
pub(crate) const ENTRY_SHAPE: &str = "connectorEntry";

/// Whether a flowchart's long edges are cut in this view: in the default look, when
/// `elk.connectors` is `true`. The caller asks only on the ELK path.
pub(crate) fn wanted(config: &Config<'_>) -> bool {
    config.globals.look == "neo" && config.section.elk.connectors == Some(true)
}

/// The ids of the edges to cut, chosen on the laid-out diagram `data`, in the order of the edges.
///
/// A diagram with fewer than [`MIN_NODES`] nodes or [`MIN_EDGES`] edges keeps all of them. The
/// edges are taken by their target, as a connector is: the edges into one target that are drawn
/// alike share its letter. A target gets a connector when the route of one of its edges is at least
/// [`LONG`] times the median route of the diagram; its edges whose routes are at least [`SHARE`]
/// times the median are cut with that one. The two nodes of a cut edge stand at least [`SHARE`]
/// times the median route apart. The target whose long routes add up to the most comes
/// first. An edge is passed over when cutting it would split the drawing into more separate parts
/// than it has, and a target without a long edge left gets no connector. A diagram gets at most
/// [`MAX_LETTERS`] connectors, and one for each [`EDGES_PER_LETTER`] edges.
pub(crate) fn select(data: &LayoutData) -> Vec<String> {
    let leaves: HashSet<&str> = data
        .nodes
        .iter()
        .filter(|node| !node.is_group)
        .map(|node| node.id.as_str())
        .collect();
    let limit = MAX_LETTERS.min(data.edges.len() / EDGES_PER_LETTER);
    if leaves.len() < MIN_NODES || data.edges.len() < MIN_EDGES || limit == 0 {
        return Vec::new();
    }
    let lengths: Vec<f64> = data.edges.iter().map(|edge| length(&edge.points)).collect();
    let mut sorted: Vec<f64> = lengths.iter().copied().filter(|l| *l > 0.0).collect();
    sorted.sort_by(f64::total_cmp);
    let Some(&median) = sorted.get(sorted.len() / 2) else {
        return Vec::new();
    };
    let (long, share) = (LONG, SHARE);
    let centers: HashMap<&str, Point> = data
        .nodes
        .iter()
        .filter_map(|node| Some((node.id.as_str(), Point::new(node.x?, node.y?))))
        .collect();
    // The nodes of an edge to cut stand far apart, not only its route: a route that goes around
    // between two neighbors is better drawn than jumped.
    let apart = |edge: &Edge| {
        let (Some(a), Some(b)) = (
            centers.get(edge.start.as_str()),
            centers.get(edge.end.as_str()),
        ) else {
            return false;
        };
        ferrigura_jsmath::hypot(a.x - b.x, a.y - b.y) >= share * median
    };

    // The edges that may be cut, by the connector they would share.
    let mut targets: Vec<(EntryKey<'_>, Vec<usize>)> = Vec::new();
    for (index, edge) in data.edges.iter().enumerate() {
        let cuttable = can_cut(edge)
            && leaves.contains(edge.start.as_str())
            && leaves.contains(edge.end.as_str())
            && lengths[index] >= share * median
            && apart(edge);
        if !cuttable {
            continue;
        }
        let key = entry_key(edge);
        match targets.iter_mut().find(|(other, _)| *other == key) {
            Some((_, members)) => members.push(index),
            None => targets.push((key, vec![index])),
        }
    }
    let weight = |members: &[usize]| -> f64 {
        members
            .iter()
            .map(|&index| lengths[index])
            .filter(|&length| length >= long * median)
            .sum()
    };
    targets.retain(|(_, members)| weight(members) > 0.0);
    targets.sort_by(|a, b| {
        weight(&b.1)
            .total_cmp(&weight(&a.1))
            .then(a.1[0].cmp(&b.1[0]))
    });

    let parts = Parts::new(data);
    let whole = parts.count(&HashSet::new());
    let mut cuts = HashSet::new();
    let mut letters = 0;
    for (_, mut members) in targets {
        if letters == limit {
            break;
        }
        members.sort_by(|&a, &b| lengths[b].total_cmp(&lengths[a]).then(a.cmp(&b)));
        let mut taken = Vec::new();
        for index in members {
            cuts.insert(index);
            if parts.count(&cuts) == whole {
                taken.push(index);
            } else {
                cuts.remove(&index);
            }
        }
        if taken.iter().any(|&index| lengths[index] >= long * median) {
            letters += 1;
        } else {
            for index in taken {
                cuts.remove(&index);
            }
        }
    }
    let mut cuts: Vec<usize> = cuts.into_iter().collect();
    cuts.sort_unstable();
    cuts.into_iter()
        .map(|index| data.edges[index].id.clone())
        .collect()
}

/// Whether an edge may be cut at all: a drawn edge between two nodes, not a self-loop.
fn can_cut(edge: &Edge) -> bool {
    edge.start != edge.end && edge.thickness != "invisible"
}

/// The length of a route.
fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|pair| ferrigura_jsmath::hypot(pair[1].x - pair[0].x, pair[1].y - pair[0].y))
        .sum()
}

/// The separate parts of a drawing: the nodes that its edges and its subgraphs hold together.
struct Parts {
    /// The number of nodes, subgraphs included.
    count: usize,
    /// Each subgraph with a member: the member and the subgraph.
    members: Vec<(usize, usize)>,
    /// The ends of each edge, `None` for an edge with an end the layout does not know.
    links: Vec<Option<(usize, usize)>>,
}

impl Parts {
    fn new(data: &LayoutData) -> Self {
        let index: HashMap<&str, usize> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let members = data
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(member, node)| {
                let parent = node.parent_id.as_deref()?;
                Some((member, *index.get(parent)?))
            })
            .collect();
        let links = data
            .edges
            .iter()
            .map(|edge| {
                Some((
                    *index.get(edge.start.as_str())?,
                    *index.get(edge.end.as_str())?,
                ))
            })
            .collect();
        Self {
            count: data.nodes.len(),
            members,
            links,
        }
    }

    /// The number of separate parts when the edges of `cuts` are left out.
    fn count(&self, cuts: &HashSet<usize>) -> usize {
        let mut parent: Vec<usize> = (0..self.count).collect();
        fn root(parent: &mut [usize], mut node: usize) -> usize {
            while parent[node] != node {
                parent[node] = parent[parent[node]];
                node = parent[node];
            }
            node
        }
        let mut parts = self.count;
        let pairs = self.members.iter().copied().chain(
            self.links
                .iter()
                .enumerate()
                .filter(|(index, _)| !cuts.contains(index))
                .filter_map(|(_, link)| *link),
        );
        for (a, b) in pairs {
            let (a, b) = (root(&mut parent, a), root(&mut parent, b));
            if a != b {
                parent[a] = b;
                parts -= 1;
            }
        }
        parts
    }
}

/// The letters of the `n`th connector: `A` to `Z`, then `AA`, `AB` and so on.
pub(crate) fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + u8::try_from(n % 26).unwrap_or(0));
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// What makes the cut edges into one target share an entry marker: the target and how the edge
/// is drawn where it reaches the target.
type EntryKey<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a [String]);

/// The [`EntryKey`] of an edge.
fn entry_key(edge: &Edge) -> EntryKey<'_> {
    (
        edge.end.as_str(),
        edge.edge_type.as_str(),
        edge.thickness.as_str(),
        edge.arrow_type_end.as_str(),
        edge.classes.as_str(),
        edge.style.as_slice(),
    )
}

/// Replaces the edges with the `ids` by markers and the short edges to them. The
/// cut edges into one target that are drawn alike share one entry marker and one letter; the cut
/// edges of one source to that marker share one exit marker. A cut edge keeps its id, its label
/// and its start on the edge to its exit marker, which ends without an arrowhead; the edge from
/// the entry marker takes the first cut edge's look and its arrowhead.
pub(crate) fn cut(data: &mut LayoutData, ids: &[String], svg_id: &str) {
    let cuts: Vec<usize> = data
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| ids.contains(&edge.id))
        .map(|(index, _)| index)
        .collect();
    if cuts.is_empty() {
        return;
    }
    let mut taken: HashSet<String> = data
        .nodes
        .iter()
        .flat_map(|node| [node.id.clone(), node.dom_id.clone()])
        .chain(data.edges.iter().map(|edge| edge.id.clone()))
        .collect();
    let mut fresh = |base: String| {
        let mut id = base.clone();
        let mut n = 1;
        while !taken.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    };
    let label_of = |id: &str| {
        let label = data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .map_or("", |node| node.label.as_str());
        plain(label, id)
    };
    let parent_of = |id: &str| {
        data.nodes
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.parent_id.clone())
    };
    // The direction a marker points in: the nearest subgraph's, else the diagram's.
    let dir_near = |id: &str| {
        let mut current = id;
        // A walk no longer than the nodes, so that a cycle of parents ends.
        for _ in 0..data.nodes.len() {
            let Some(node) = data.nodes.iter().find(|node| node.id == current) else {
                break;
            };
            if node.is_group
                && let Some(dir) = &node.dir
            {
                return dir.clone();
            }
            let Some(parent) = node.parent_id.as_deref() else {
                break;
            };
            current = parent;
        }
        data.direction.clone()
    };

    // The entry markers, one per target and look, lettered in the order of their first cut edge.
    let mut entries: Vec<Entry> = Vec::new();
    let mut exits: Vec<Exit> = Vec::new();
    let mut exit_of_cut: Vec<usize> = Vec::with_capacity(cuts.len());
    for &index in &cuts {
        let edge = &data.edges[index];
        let key = entry_key(edge);
        let entry = match entries
            .iter()
            .position(|entry| entry_key(&data.edges[entry.first]) == key)
        {
            Some(entry) => entry,
            None => {
                let letter = letters(entries.len());
                entries.push(Entry {
                    id: fresh(format!("connector-entry-{letter}")),
                    letter,
                    first: index,
                    sources: Vec::new(),
                });
                entries.len() - 1
            }
        };
        if !entries[entry].sources.contains(&edge.start) {
            entries[entry].sources.push(edge.start.clone());
        }
        let exit = match exits
            .iter()
            .position(|exit| exit.entry == entry && exit.source == edge.start)
        {
            Some(exit) => exit,
            None => {
                let letter = &entries[entry].letter;
                exits.push(Exit {
                    id: fresh(format!("connector-exit-{letter}")),
                    source: edge.start.clone(),
                    entry,
                });
                exits.len() - 1
            }
        };
        exit_of_cut.push(exit);
    }

    let marker =
        |id: &str, letter: &str, shape: &str, near: &str, partner: &str, title: String| Node {
            id: id.to_owned(),
            dom_id: id.to_owned(),
            label: letter.to_owned(),
            parent_id: parent_of(near),
            dir: Some(dir_near(near)),
            css_classes: format!("connector {}", class_of(shape)),
            look: "neo".to_owned(),
            link: Some(format!("#{svg_id}-{partner}")),
            tooltip: Some(title),
            shape: shape.to_owned(),
            ..Node::default()
        };
    let targets: Vec<String> = entries
        .iter()
        .map(|entry| data.edges[entry.first].end.clone())
        .collect();
    let entry_nodes: Vec<Node> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let sources: Vec<String> = entry.sources.iter().map(|id| label_of(id)).collect();
            // An entry marker links to the exit marker of its first cut edge.
            let partner = exits
                .iter()
                .find(|exit| exit.entry == index)
                .map_or("", |exit| exit.id.as_str());
            let target = &targets[index];
            marker(
                &entry.id,
                &entry.letter,
                ENTRY_SHAPE,
                target,
                partner,
                format!("{}: from {}", entry.letter, sources.join(", ")),
            )
        })
        .collect();
    let exit_nodes: Vec<Node> = exits
        .iter()
        .map(|exit| {
            let entry = &entries[exit.entry];
            let target = &targets[exit.entry];
            marker(
                &exit.id,
                &entry.letter,
                EXIT_SHAPE,
                &exit.source,
                &entry.id,
                format!("{}: to {}", entry.letter, label_of(target)),
            )
        })
        .collect();

    // Each cut edge ends at its exit marker; the first edge into an entry marker's letter is
    // followed by the edge from the entry marker.
    let mut entry_edges: Vec<Option<Edge>> = entries
        .iter()
        .map(|entry| {
            let first = &data.edges[entry.first];
            Some(Edge {
                id: fresh(format!("{}-entry", first.id)),
                is_user_defined_id: false,
                start: entry.id.clone(),
                label: String::new(),
                arrow_type_start: "none".to_owned(),
                ..first.clone()
            })
        })
        .collect();
    let mut edges = Vec::with_capacity(data.edges.len() + entries.len());
    let mut next_cut = 0;
    for (index, mut edge) in std::mem::take(&mut data.edges).into_iter().enumerate() {
        if cuts.get(next_cut) != Some(&index) {
            edges.push(edge);
            continue;
        }
        let exit = &exits[exit_of_cut[next_cut]];
        next_cut += 1;
        edge.end.clone_from(&exit.id);
        edge.arrow_type_end = "none".to_owned();
        edges.push(edge);
        if let Some(entry_edge) = entry_edges[exit.entry].take() {
            edges.push(entry_edge);
        }
    }
    data.edges = edges;

    // An exit marker follows its source in the order of the nodes, and an entry marker comes
    // before its target, so that the layout's model order keeps them near.
    let mut nodes = Vec::with_capacity(data.nodes.len() + exit_nodes.len() + entry_nodes.len());
    for node in std::mem::take(&mut data.nodes) {
        let id = node.id.clone();
        nodes.extend(
            targets
                .iter()
                .zip(&entry_nodes)
                .filter(|(target, _)| **target == id)
                .map(|(_, marker)| marker.clone()),
        );
        nodes.push(node);
        nodes.extend(
            exits
                .iter()
                .zip(&exit_nodes)
                .filter(|(exit, _)| exit.source == id)
                .map(|(_, marker)| marker.clone()),
        );
    }
    data.nodes = nodes;
}

/// An entry marker while the cut is planned.
struct Entry {
    id: String,
    letter: String,
    /// The index of the first cut edge into it.
    first: usize,
    /// The sources of its cut edges, in order.
    sources: Vec<String>,
}

/// An exit marker while the cut is planned.
struct Exit {
    id: String,
    source: String,
    /// The index of its entry marker.
    entry: usize,
}

/// The class of a marker's shape.
fn class_of(shape: &str) -> &'static str {
    if shape == EXIT_SHAPE {
        "connector-exit"
    } else {
        "connector-entry"
    }
}

/// A node's label as one line of plain text for a marker's title: its lines joined by spaces and
/// its tags left out. A node without a label is named by its id.
fn plain(label: &str, id: &str) -> String {
    let mut text = String::with_capacity(label.len());
    let mut in_tag = false;
    for c in label.chars() {
        match c {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '\n' => text.push(' '),
            _ => text.push(c),
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { id.to_owned() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node of a chain from top to bottom, 100 apart.
    fn node(id: &str, y: f64) -> Node {
        Node {
            id: id.to_owned(),
            dom_id: format!("flowchart-{id}-0"),
            label: format!("Step {id}"),
            look: "neo".to_owned(),
            shape: "squareRect".to_owned(),
            x: Some(0.0),
            y: Some(y),
            ..Node::default()
        }
    }

    /// An edge with a straight route from `start` to `end` in the layout of [`chain`], going
    /// around to the side when it is not between neighbors.
    fn edge(data: &LayoutData, start: &str, end: &str) -> Edge {
        let at = |id: &str| data.nodes.iter().find(|node| node.id == id).unwrap();
        let (a, b) = (at(start), at(end));
        let (ya, yb) = (a.y.unwrap(), b.y.unwrap());
        Edge {
            id: format!("L_{start}_{end}_0"),
            start: start.to_owned(),
            end: end.to_owned(),
            edge_type: "arrow_point".to_owned(),
            thickness: "normal".to_owned(),
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "arrow_point".to_owned(),
            points: vec![
                Point::new(0.0, ya),
                Point::new(10.0, ya),
                Point::new(10.0, yb),
                Point::new(0.0, yb),
            ],
            ..Edge::default()
        }
    }

    /// A chain of `n` nodes `N0` to `N{n-1}`, each to the next, laid out from top to bottom.
    fn chain(n: usize) -> LayoutData {
        let mut data = LayoutData {
            direction: "TB".to_owned(),
            ..LayoutData::default()
        };
        for i in 0..n {
            data.nodes.push(node(&format!("N{i}"), i as f64 * 100.0));
        }
        for i in 1..n {
            let next = edge(&data, &format!("N{}", i - 1), &format!("N{i}"));
            data.edges.push(next);
        }
        data
    }

    fn add(data: &mut LayoutData, start: &str, end: &str) -> String {
        let new = edge(data, start, end);
        let id = new.id.clone();
        data.edges.push(new);
        id
    }

    #[test]
    fn a_small_diagram_gets_no_connector() {
        let mut data = chain(10);
        add(&mut data, "N9", "N0");
        assert!(select(&data).is_empty());
    }

    #[test]
    fn the_long_edges_are_cut_and_the_short_ones_kept() {
        let mut data = chain(24);
        let back = add(&mut data, "N20", "N1");
        let skip = add(&mut data, "N3", "N5");
        assert_eq!(select(&data), vec![back]);
        assert!(!select(&data).contains(&skip));
    }

    #[test]
    fn the_edges_into_one_target_share_its_connector() {
        let mut data = chain(24);
        let first = add(&mut data, "N20", "N1");
        // Long enough to share the letter, not to start one.
        let second = add(&mut data, "N4", "N1");
        let other = add(&mut data, "N22", "N2");
        let cuts = select(&data);
        assert_eq!(cuts, vec![first, second, other]);
    }

    #[test]
    fn an_edge_that_holds_the_drawing_together_is_kept() {
        let mut data = chain(24);
        // `X` hangs on one long edge only: cutting it would make it an island.
        data.nodes.push(node("X", 2300.0));
        add(&mut data, "N0", "X");
        assert!(select(&data).is_empty());
    }

    #[test]
    fn the_connectors_are_limited() {
        let mut data = chain(30);
        let mut long = Vec::new();
        for i in 0..12 {
            long.push(add(&mut data, &format!("N{}", 29 - i), &format!("N{i}")));
        }
        // 41 edges: four connectors at most, one per ten edges, for the four longest targets.
        let cuts = select(&data);
        assert_eq!(cuts.len(), 4);
        assert!(cuts.iter().all(|id| long[..4].contains(id)));
    }

    #[test]
    fn invisible_edges_self_loops_and_subgraph_edges_are_never_cut() {
        let mut data = chain(24);
        let mut hidden = edge(&data, "N20", "N1");
        hidden.thickness = "invisible".to_owned();
        data.edges.push(hidden);
        data.edges.push(edge(&data, "N7", "N7"));
        data.nodes.push(Node {
            is_group: true,
            ..node("G", 0.0)
        });
        data.edges.push(edge(&data, "N22", "G"));
        assert!(select(&data).is_empty());
    }

    #[test]
    fn a_cut_edge_becomes_two_markers_that_name_each_other() {
        let mut data = chain(4);
        let back = add(&mut data, "N3", "N0");
        data.edges.last_mut().unwrap().label = "retry".to_owned();
        cut(&mut data, std::slice::from_ref(&back), "svg");
        let exit = data.nodes.iter().find(|n| n.shape == EXIT_SHAPE).unwrap();
        let entry = data.nodes.iter().find(|n| n.shape == ENTRY_SHAPE).unwrap();
        assert_eq!((exit.label.as_str(), entry.label.as_str()), ("A", "A"));
        assert_eq!(exit.link.as_deref(), Some("#svg-connector-entry-A"));
        assert_eq!(entry.link.as_deref(), Some("#svg-connector-exit-A"));
        assert_eq!(exit.tooltip.as_deref(), Some("A: to Step N0"));
        assert_eq!(entry.tooltip.as_deref(), Some("A: from Step N3"));
        assert_eq!(exit.dir.as_deref(), Some("TB"));
        // The exit marker follows its source, the entry marker comes before its target.
        let order: Vec<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(
            order,
            [
                "connector-entry-A",
                "N0",
                "N1",
                "N2",
                "N3",
                "connector-exit-A"
            ]
        );
        // The cut edge keeps its id and label and ends at its exit marker without an arrowhead.
        let stub = data.edges.iter().find(|e| e.id == back).unwrap();
        assert_eq!(stub.end, "connector-exit-A");
        assert_eq!(stub.label, "retry");
        assert_eq!(stub.arrow_type_end, "none");
        let from = data.edges.iter().find(|e| e.start == entry.id).unwrap();
        assert_eq!((from.end.as_str(), from.label.as_str()), ("N0", ""));
        assert_eq!(from.id, format!("{back}-entry"));
        assert_eq!(from.arrow_type_end, "arrow_point");
    }

    #[test]
    fn markers_share_by_target_and_take_fresh_ids() {
        let mut data = chain(6);
        // A node that already holds the id a marker would take.
        data.nodes.push(node("connector-exit-A", 900.0));
        let a = add(&mut data, "N5", "N0");
        let b = add(&mut data, "N4", "N0");
        let c = add(&mut data, "N5", "N1");
        cut(&mut data, &[a, b, c], "svg");
        let labels = |shape: &str| -> Vec<(String, String)> {
            data.nodes
                .iter()
                .filter(|n| n.shape == shape)
                .map(|n| (n.id.clone(), n.label.clone()))
                .collect()
        };
        assert_eq!(
            labels(ENTRY_SHAPE),
            [
                ("connector-entry-A".to_owned(), "A".to_owned()),
                ("connector-entry-B".to_owned(), "B".to_owned())
            ]
        );
        assert_eq!(labels(EXIT_SHAPE).len(), 3);
        assert!(
            labels(EXIT_SHAPE)
                .iter()
                .any(|(id, _)| id == "connector-exit-A-1")
        );
        let entry = data
            .nodes
            .iter()
            .find(|n| n.id == "connector-entry-A")
            .unwrap();
        assert_eq!(entry.tooltip.as_deref(), Some("A: from Step N5, Step N4"));
    }

    #[test]
    fn cutting_nothing_changes_nothing() {
        let mut data = chain(4);
        cut(&mut data, &["no-such-edge".to_owned()], "svg");
        assert_eq!(data.nodes.len(), 4);
        assert_eq!(data.edges.len(), 3);
    }

    #[test]
    fn letters_run_on_past_z() {
        assert_eq!(letters(0), "A");
        assert_eq!(letters(25), "Z");
        assert_eq!(letters(26), "AA");
        assert_eq!(letters(27), "AB");
        assert_eq!(letters(26 * 27), "AAA");
    }

    #[test]
    fn a_title_names_a_node_in_plain_text() {
        assert_eq!(plain("Sign <b>in</b>\nnow", "A"), "Sign in now");
        assert_eq!(plain("  ", "A"), "A");
    }

    #[test]
    fn a_marker_points_in_the_direction_of_its_subgraph() {
        let mut data = chain(4);
        data.nodes.push(Node {
            is_group: true,
            dir: Some("LR".to_owned()),
            ..node("G", 0.0)
        });
        data.nodes[3].parent_id = Some("G".to_owned());
        let back = add(&mut data, "N3", "N0");
        cut(&mut data, &[back], "svg");
        let exit = data.nodes.iter().find(|n| n.shape == EXIT_SHAPE).unwrap();
        assert_eq!(exit.dir.as_deref(), Some("LR"));
        assert_eq!(exit.parent_id.as_deref(), Some("G"));
    }

    #[test]
    fn a_diagram_without_routes_gets_no_connector() {
        let mut data = chain(24);
        add(&mut data, "N20", "N1");
        for edge in &mut data.edges {
            edge.points.clear();
        }
        assert!(select(&data).is_empty());
    }

    #[test]
    fn an_edge_to_a_node_without_a_place_is_kept() {
        let mut data = chain(24);
        add(&mut data, "N20", "N1");
        data.nodes[1].x = None;
        assert!(select(&data).is_empty());
    }

    #[test]
    fn a_target_whose_long_edge_must_stay_gets_no_connector() {
        let mut data = chain(24);
        // An island of `X`, `Y` and `Z` that hangs on one long edge; inside it, `Y` reaches `X`
        // by an edge long enough to share a letter and by a way round through `Z`.
        data.nodes.push(node("X", 2300.0));
        data.nodes.push(node("Y", 2000.0));
        data.nodes.push(node("Z", 2150.0));
        add(&mut data, "N0", "X");
        add(&mut data, "Y", "X");
        add(&mut data, "Y", "Z");
        add(&mut data, "Z", "X");
        assert!(select(&data).is_empty());
    }

    #[test]
    fn a_parent_outside_the_drawing_holds_nothing_together() {
        let mut data = chain(24);
        data.nodes[5].parent_id = Some("gone".to_owned());
        let back = add(&mut data, "N20", "N1");
        assert_eq!(select(&data), vec![back]);
    }

    #[test]
    fn parallel_cut_edges_share_their_exit_marker() {
        let mut data = chain(4);
        let a = add(&mut data, "N3", "N0");
        let mut twin = edge(&data, "N3", "N0");
        twin.id = "twin".to_owned();
        data.edges.push(twin);
        cut(&mut data, &[a, "twin".to_owned()], "svg");
        let exits = data.nodes.iter().filter(|n| n.shape == EXIT_SHAPE).count();
        assert_eq!(exits, 1);
        let into_exit = data
            .edges
            .iter()
            .filter(|e| e.end == "connector-exit-A")
            .count();
        assert_eq!(into_exit, 2);
    }

    #[test]
    fn a_marker_in_a_cycle_of_parents_takes_the_diagram_direction() {
        let mut data = chain(4);
        data.nodes[3].parent_id = Some("N2".to_owned());
        data.nodes[2].parent_id = Some("N3".to_owned());
        let back = add(&mut data, "N3", "N0");
        cut(&mut data, &[back], "svg");
        let exit = data.nodes.iter().find(|n| n.shape == EXIT_SHAPE).unwrap();
        assert_eq!(exit.dir.as_deref(), Some("TB"));
    }
}
