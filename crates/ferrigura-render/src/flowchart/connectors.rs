//! Connectors: flowchart edges cut in two, as the on-page connectors of a classic flowchart. A cut
//! edge is not drawn across the drawing. In its place, its source leads to a small exit marker
//! right beside it, and an entry marker right beside its target leads into the target, both with
//! the same letter. Each marker links to its partner. See `docs/diagrams/flowchart.md#connectors`.
//!
//! An edge is cut when its shape data marks it (`e1@{ connector: true }`), or, with
//! `elk.connectors`, when the automatic choice finds that cutting it clearly pays:
//!
//! 1. **Candidates** ([`candidates`]) are read off the drawing ELK lays out whole: back edges that
//!    jump far against the flow, and the far edges into a hub, all of a hub's far edges together.
//! 2. **Proof** ([`pays`]): each candidate, the best first, is cut on trial and the diagram laid out
//!    again; the cut stays only when the drawing gets no larger, its crossings do not rise and its
//!    edges get clearly shorter ([`Metrics`]).
//!
//! The markers take no part in the layout ([`Markers`]): the room of a marker and its stub is kept
//! beside its node as the room of a self-loop is (`Node::beside`), and the marker is set into it
//! after the layout.

use std::collections::{HashMap, HashSet};

use ferrigura_elk::json::{JsonEdge, JsonEdgeSection, JsonLabel, JsonNode, JsonPoint};

use crate::unified::Config;
use crate::unified::data::{Edge, LayoutData, Node};
use crate::unified::elk_build::ElkState;
use crate::unified::geom::{BBox, Point};
use crate::unified::loops::Reserved;
use crate::unified::room::{absolute_boxes, clear_beside, crosses, find_mut, grown, overlaps};

/// The least number of nodes of a diagram that gets automatic connectors.
pub(crate) const MIN_NODES: usize = 16;
/// The least number of edges of a diagram that gets automatic connectors.
pub(crate) const MIN_EDGES: usize = 20;
/// The most letters of one diagram: the marked edges' first, the automatic ones fill up to it.
pub(crate) const MAX_LETTERS: usize = 3;
/// The most candidates tried on one diagram, each with a layout of its own.
pub(crate) const MAX_TRIALS: usize = 3;
/// How many layers a back edge jumps at least to be a candidate.
pub(crate) const BACK_JUMP: f64 = 4.0;
/// How many edges a node takes in at least to be a hub.
pub(crate) const HUB_IN: usize = 4;
/// How many far edges a hub takes in at least to be a candidate.
pub(crate) const HUB_FAR: usize = 3;
/// How many times the median route an edge into a hub is at most to stay: a short one is kept.
pub(crate) const SHORT: f64 = 1.5;
/// The share of the total edge length a cut saves at least to stay.
pub(crate) const GAIN: f64 = 0.1;
/// The room between a node and its marker: the length of a stub without a label.
pub(crate) const STUB: f64 = 16.0;
/// The room between a stub's label and its stub, and beyond the label along the stub.
pub(crate) const LABEL_GAP: f64 = 4.0;
/// The room between two markers on one side of a node.
pub(crate) const SLOT_GAP: f64 = 6.0;
/// The least room between a marker or its stub and anything it does not belong to.
const CLEARANCE: f64 = 2.0;

/// The shape of an exit marker, where a cut edge leaves its source.
pub(crate) const EXIT_SHAPE: &str = "connectorExit";
/// The shape of an entry marker, where a cut edge reaches its target.
pub(crate) const ENTRY_SHAPE: &str = "connectorEntry";

/// Whether a flowchart may have connectors at all in this view: in the default look. The caller
/// asks only on the ELK path.
pub(crate) fn drawn(config: &Config<'_>) -> bool {
    config.globals.look == "neo"
}

/// Whether the edges to cut are also chosen automatically: `elk.connectors` is `true`.
pub(crate) fn automatic(config: &Config<'_>) -> bool {
    drawn(config) && config.section.elk.connectors == Some(true)
}

/// The ids of the edges whose shape data marks them as connectors (`connector: true` or a text),
/// in the order of the edges, where they can be cut.
pub(crate) fn marked(data: &LayoutData) -> Vec<String> {
    let leaves = leaves(data);
    data.edges
        .iter()
        .filter(|edge| edge.connector.is_some() && cuttable(edge, &leaves))
        .map(|edge| edge.id.clone())
        .collect()
}

/// The ids of the nodes that are no subgraph.
fn leaves(data: &LayoutData) -> HashSet<&str> {
    data.nodes
        .iter()
        .filter(|node| !node.is_group)
        .map(|node| node.id.as_str())
        .collect()
}

/// Whether an edge may be cut at all: a drawn edge between two nodes that are no subgraphs, not a
/// self-loop.
fn cuttable(edge: &Edge, leaves: &HashSet<&str>) -> bool {
    edge.start != edge.end
        && edge.thickness != "invisible"
        && leaves.contains(edge.start.as_str())
        && leaves.contains(edge.end.as_str())
}

/// The candidates to cut automatically, chosen on the laid-out diagram `data`, the most promising
/// first; each is the ids of the edges that share one letter. The edges of `taken` are cut already.
///
/// A diagram with fewer than [`MIN_NODES`] nodes or [`MIN_EDGES`] edges has none. Two kinds of edge
/// are candidates, both measured in layers, the median distance along the flow between the two
/// nodes of a forward edge:
///
/// - a back edge, whose target stands before its source in the flow, that jumps at least
///   [`BACK_JUMP`] layers;
/// - the edges into a hub, a node that takes in at least [`HUB_IN`] edges of which at least
///   [`HUB_FAR`] are far: their routes are longer than [`SHORT`] times the median route. A hub's far
///   edges are cut all together, and its short ones are kept.
///
/// The edges into one target that are drawn alike share a letter, so a candidate is one target and
/// look. Candidates are ordered by the length of the routes they take away. An edge whose removal
/// would split the drawing is kept, except where only the hub itself would stand alone.
pub(crate) fn candidates(data: &LayoutData, taken: &[String]) -> Vec<Vec<String>> {
    let leaves = leaves(data);
    if leaves.len() < MIN_NODES || data.edges.len() < MIN_EDGES {
        return Vec::new();
    }
    let lengths: Vec<f64> = data.edges.iter().map(|edge| length(&edge.points)).collect();
    let Some(median_route) = median(lengths.iter().copied().filter(|l| *l > 0.0).collect()) else {
        return Vec::new();
    };
    let along = Along::of(&data.direction);
    let places: HashMap<&str, f64> = data
        .nodes
        .iter()
        .filter_map(|node| {
            let place = node.x.zip(node.y);
            place.map(|(x, y)| (node.id.as_str(), along.at(Point::new(x, y))))
        })
        .collect();
    let step = |edge: &Edge| -> Option<f64> {
        let ends = places
            .get(edge.end.as_str())
            .zip(places.get(edge.start.as_str()));
        ends.map(|(end, start)| end - start)
    };
    // A layer: the median step of the forward edges.
    let Some(layer) = median(
        data.edges
            .iter()
            .filter_map(step)
            .filter(|step| *step > 1.0)
            .collect(),
    ) else {
        return Vec::new();
    };
    let open: Vec<usize> = (0..data.edges.len())
        .filter(|&index| {
            let edge = &data.edges[index];
            cuttable(edge, &leaves) && !taken.contains(&edge.id) && step(edge).is_some()
        })
        .collect();

    let back = |index: usize| step(&data.edges[index]).is_some_and(|s| -s >= BACK_JUMP * layer);
    let mut into: HashMap<&str, Vec<usize>> = HashMap::new();
    for &index in &open {
        into.entry(data.edges[index].end.as_str())
            .or_default()
            .push(index);
    }
    let far = |index: usize| lengths[index] > SHORT * median_route;
    let hubs: HashSet<&str> = into
        .iter()
        .filter(|(_, members)| {
            members.len() >= HUB_IN
                && members.iter().filter(|&&index| far(index)).count() >= HUB_FAR
        })
        .map(|(target, _)| *target)
        .collect();

    // The candidates by target and stroke, in the order of their first edge. The rest of the look
    // is left out: the layout's merged edges change their arrowheads and styles, and the cut
    // gives alike edges one letter.
    let mut groups: Vec<((&str, &str), Vec<usize>)> = Vec::new();
    for &index in &open {
        let edge = &data.edges[index];
        let wanted = back(index) || (hubs.contains(edge.end.as_str()) && far(index));
        if !wanted {
            continue;
        }
        let key = (edge.end.as_str(), edge.thickness.as_str());
        match groups.iter_mut().find(|(other, _)| *other == key) {
            Some((_, members)) => members.push(index),
            None => groups.push((key, vec![index])),
        }
    }
    let weight = |members: &[usize]| -> f64 { members.iter().map(|&index| lengths[index]).sum() };
    groups.sort_by(|a, b| {
        weight(&b.1)
            .total_cmp(&weight(&a.1))
            .then(a.1[0].cmp(&b.1[0]))
    });

    let parts = Parts::new(data);
    let mut cuts: HashSet<usize> = data
        .edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| taken.contains(&edge.id))
        .map(|(index, _)| index)
        .collect();
    let whole = parts.count(&cuts);
    let mut out = Vec::new();
    for (key, members) in groups {
        let mut trial = cuts.clone();
        trial.extend(members.iter().copied());
        let target = key.0;
        let hub = hubs.contains(target);
        let parts_after = parts.count(&trial);
        // A hub may stand alone with its entry marker; anything else keeps the drawing whole.
        let alone = hub
            && parts_after == whole + 1
            && data.edges.iter().enumerate().all(|(index, edge)| {
                trial.contains(&index) || (edge.start != target && edge.end != target)
            });
        if parts_after != whole && !alone {
            continue;
        }
        cuts = trial;
        out.push(
            members
                .iter()
                .map(|&index| data.edges[index].id.clone())
                .collect(),
        );
    }
    out
}

/// The median of some values.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// The coordinate along the flow of a direction.
#[derive(Clone, Copy)]
struct Along(fn(Point) -> f64);

impl Along {
    fn of(direction: &str) -> Self {
        match direction {
            "BT" => Self(|p| -p.y),
            "LR" => Self(|p| p.x),
            "RL" => Self(|p| -p.x),
            _ => Self(|p| p.y),
        }
    }

    fn at(self, point: Point) -> f64 {
        (self.0)(point)
    }
}

/// The box of a laid-out node, `None` for a node without a place or a size.
fn node_box(node: &Node) -> Option<BBox> {
    centered(node.x, node.y, node.width, node.height)
}

/// The box of an edge's label, `None` for an edge without one.
fn label_box(edge: &Edge) -> Option<BBox> {
    centered(edge.x, edge.y, edge.width, edge.height).filter(|bbox| bbox.width > 0.0)
}

/// A box from its center and size, `None` where one of them is missing.
fn centered(
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
) -> Option<BBox> {
    match (x, y, width, height) {
        (Some(x), Some(y), Some(width), Some(height)) => {
            Some(BBox::new(x - width / 2.0, y - height / 2.0, width, height))
        }
        _ => None,
    }
}

/// The length of a route.
fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|pair| ferrigura_jsmath::hypot(pair[1].x - pair[0].x, pair[1].y - pair[0].y))
        .sum()
}

/// What decides whether a cut pays, measured on a laid-out drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Metrics {
    /// The area of the box around every node, route and edge label.
    pub(crate) area: f64,
    /// The number of places where two routes cross.
    pub(crate) crossings: usize,
    /// The total length of the routes.
    pub(crate) length: f64,
}

impl Metrics {
    /// The metrics of the laid-out diagram `data`.
    pub(crate) fn of(data: &LayoutData) -> Self {
        let boxes = data
            .nodes
            .iter()
            .filter_map(node_box)
            .chain(data.edges.iter().filter_map(label_box))
            .chain(
                data.edges
                    .iter()
                    .flat_map(|edge| edge.points.iter())
                    .map(|point| BBox::new(point.x, point.y, 0.0, 0.0)),
            );
        let area = boxes
            .reduce(BBox::union)
            .map_or(0.0, |bbox| bbox.width * bbox.height);
        Self {
            area,
            crossings: crossings(data),
            length: data.edges.iter().map(|edge| length(&edge.points)).sum(),
        }
    }
}

/// Whether the drawing `after` pays against `before`: no larger, with no more crossings, and its
/// routes at least [`GAIN`] of the total shorter.
pub(crate) fn pays(before: &Metrics, after: &Metrics) -> bool {
    after.area <= before.area * (1.0 + 1e-9)
        && after.crossings <= before.crossings
        && after.length <= before.length * (1.0 - GAIN)
}

/// The number of places where the routes of two edges cross: two segments that meet inside both,
/// not at an end, where routes join or share a port.
fn crossings(data: &LayoutData) -> usize {
    struct Segment {
        edge: usize,
        a: Point,
        b: Point,
    }
    let segments: Vec<Segment> = data
        .edges
        .iter()
        .enumerate()
        .flat_map(|(edge, e)| {
            e.points.windows(2).map(move |pair| Segment {
                edge,
                a: pair[0],
                b: pair[1],
            })
        })
        .collect();
    // A grid keeps the test of the pairs near linear.
    const CELL: f64 = 200.0;
    let cell = |value: f64| (value / CELL).floor() as i64;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        let (x0, x1) = (
            cell(segment.a.x.min(segment.b.x)),
            cell(segment.a.x.max(segment.b.x)),
        );
        let (y0, y1) = (
            cell(segment.a.y.min(segment.b.y)),
            cell(segment.a.y.max(segment.b.y)),
        );
        // A segment over too many cells (a broken route) is left out rather than slowing the test.
        if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 4096 {
            continue;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                grid.entry((x, y)).or_default().push(index);
            }
        }
    }
    let cross = |s: &Segment, t: &Segment| {
        const EPS: f64 = 0.5;
        let d = (t.b.y - t.a.y) * (s.b.x - s.a.x) - (t.b.x - t.a.x) * (s.b.y - s.a.y);
        if d.abs() < 1e-9 {
            return false;
        }
        let ua = ((t.b.x - t.a.x) * (s.a.y - t.a.y) - (t.b.y - t.a.y) * (s.a.x - t.a.x)) / d;
        let ub = ((s.b.x - s.a.x) * (s.a.y - t.a.y) - (s.b.y - s.a.y) * (s.a.x - t.a.x)) / d;
        let ls = ferrigura_jsmath::hypot(s.b.x - s.a.x, s.b.y - s.a.y);
        let lt = ferrigura_jsmath::hypot(t.b.x - t.a.x, t.b.y - t.a.y);
        ua * ls > EPS && (1.0 - ua) * ls > EPS && ub * lt > EPS && (1.0 - ub) * lt > EPS
    };
    let mut seen = HashSet::new();
    let mut count = 0;
    for list in grid.values() {
        for (i, &p) in list.iter().enumerate() {
            for &q in &list[i + 1..] {
                if segments[p].edge == segments[q].edge || !seen.insert((p.min(q), p.max(q))) {
                    continue;
                }
                if cross(&segments[p], &segments[q]) {
                    count += 1;
                }
            }
        }
    }
    count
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
                let parent = node.parent_id.as_deref().and_then(|id| index.get(id));
                parent.map(|&parent| (member, parent))
            })
            .collect();
        let links = data
            .edges
            .iter()
            .map(|edge| {
                let ends = index
                    .get(edge.start.as_str())
                    .zip(index.get(edge.end.as_str()));
                ends.map(|(&start, &end)| (start, end))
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

/// The number of letters the edges with the `ids` take when cut: one for each target and look,
/// and for each text of their marks.
pub(crate) fn letter_count(data: &LayoutData, ids: &[String]) -> usize {
    let mut keys: Vec<(EntryKey<'_>, &str)> = Vec::new();
    for edge in data.edges.iter().filter(|edge| ids.contains(&edge.id)) {
        let key = (entry_key(edge), edge.connector.as_deref().unwrap_or(""));
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.len()
}

/// Replaces the edges with the `ids` by markers and the short edges to them, before the measure.
/// The cut edges into one target that are drawn alike share one entry marker and one letter; the
/// cut edges of one source to that marker share one exit marker. An edge marked with a text shows
/// the text in place of a letter, and the letters of the others pass over the texts. A cut edge
/// keeps its id, its label and its start on the edge to its exit marker, which ends without an
/// arrowhead; the edge from the entry marker takes the first cut edge's look and its arrowhead.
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
    // The texts of the marks, which the letters pass over.
    let texts: HashSet<&str> = cuts
        .iter()
        .filter_map(|&index| data.edges[index].connector.as_deref())
        .filter(|text| !text.is_empty())
        .collect();
    let mut next_letter = 0;
    let mut letter = || loop {
        let candidate = letters(next_letter);
        next_letter += 1;
        if !texts.contains(candidate.as_str()) {
            return candidate;
        }
    };

    // The entry markers, one per target, look and text, in the order of their first cut edge, the
    // marked edges first.
    let mut entries: Vec<Entry> = Vec::new();
    let mut exits: Vec<Exit> = Vec::new();
    let mut exit_of_cut: HashMap<usize, usize> = HashMap::with_capacity(cuts.len());
    // The marked edges take the first letters.
    let mut order = cuts.clone();
    order.sort_by_key(|&index| (data.edges[index].connector.is_none(), index));
    for &index in &order {
        let edge = &data.edges[index];
        let text = edge.connector.as_deref().unwrap_or("");
        let key = (entry_key(edge), text);
        let entry = match entries.iter().position(|entry| {
            let first = &data.edges[entry.first];
            (entry_key(first), first.connector.as_deref().unwrap_or("")) == key
        }) {
            Some(entry) => entry,
            None => {
                let letter = if text.is_empty() {
                    letter()
                } else {
                    text.to_owned()
                };
                entries.push(Entry {
                    id: fresh(format!("connector-entry-{}", id_part(&letter))),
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
                let letter = id_part(&entries[entry].letter);
                exits.push(Exit {
                    id: fresh(format!("connector-exit-{letter}")),
                    source: edge.start.clone(),
                    entry,
                });
                exits.len() - 1
            }
        };
        exit_of_cut.insert(index, exit);
    }

    let marker =
        |id: &str, letter: &str, shape: &str, near: &str, partner: &str, title: String| Node {
            id: id.to_owned(),
            dom_id: id.to_owned(),
            label: letter.to_owned(),
            parent_id: parent_of(near),
            // A marker points along its stub, across the flow at its node.
            dir: Some(across(&dir_near(data, near)).to_owned()),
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
            marker(
                &entry.id,
                &entry.letter,
                ENTRY_SHAPE,
                &targets[index],
                partner,
                format!("{}: from {}", entry.letter, sources.join(", ")),
            )
        })
        .collect();
    let exit_nodes: Vec<Node> = exits
        .iter()
        .map(|exit| {
            let entry = &entries[exit.entry];
            marker(
                &exit.id,
                &entry.letter,
                EXIT_SHAPE,
                &exit.source,
                &entry.id,
                format!("{}: to {}", entry.letter, label_of(&targets[exit.entry])),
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
        let exit = &exits[exit_of_cut[&index]];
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
    // before its target.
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

/// The direction a marker near the node `id` takes its flow from: the nearest subgraph's, else
/// the diagram's.
fn dir_near(data: &LayoutData, id: &str) -> String {
    let find = |id: &str| data.nodes.iter().find(|node| node.id == id);
    // A walk no longer than the nodes, so that a cycle of parents ends.
    std::iter::successors(find(id), |node| node.parent_id.as_deref().and_then(find))
        .take(data.nodes.len())
        .find_map(|node| node.dir.clone().filter(|_| node.is_group))
        .unwrap_or_else(|| data.direction.clone())
}

/// Whether a flow runs from top to bottom or back.
fn vertical(dir: &str) -> bool {
    !matches!(dir, "LR" | "RL")
}

/// The direction across a flow, in which a marker's stub runs and its tag points: to the right
/// beside a flow from top to bottom, down beside a flow from left to right.
fn across(dir: &str) -> &'static str {
    if vertical(dir) { "LR" } else { "TB" }
}

/// A text as a part of an id: its letters and digits, the rest as `-`.
fn id_part(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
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

/// The markers of a measured diagram, taken out of the layout and set beside their nodes after it.
///
/// An exit marker stands on the side of its source after it across the flow (the right in a flow
/// from top to bottom, the bottom in a flow from left to right), and an entry marker on the side
/// of its target before it (the left, or the top); the markers of one side stand one after the
/// other along it, centered on the node. A stub runs straight out of the middle of its marker's
/// row, [`STUB`] long, or as long as its label with [`LABEL_GAP`] at both ends; the label stands
/// beside the stub, before it along the flow. The node keeps the room of its markers, stubs and
/// labels beside it in the layout (`Node::beside`), so that the layout keeps everything else out
/// of it, and its self-loops take the sides that are left ([`Reserved`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Markers {
    /// The markers in the order of the nodes, each with its place.
    placed: Vec<Placed>,
    /// The stub edges, each with its index in the edges and its marker's index in `placed`.
    stubs: Vec<(usize, Edge, usize)>,
}

/// A marker and its place beside its node.
#[derive(Debug, Clone)]
struct Placed {
    /// The marker's index in the nodes.
    index: usize,
    node: Node,
    /// The node it stands beside.
    host: String,
    /// Whether it stands on the side after the node (an exit marker) or before it.
    after: bool,
    /// Whether the host's flow runs from top to bottom or back.
    vertical: bool,
    /// The middle of its row along the host's side, from the host's top left corner.
    line: f64,
    /// The length of its stub.
    stub: f64,
}

impl Markers {
    /// Takes the markers and their stubs out of the measured `data`, and keeps their room beside
    /// their nodes.
    pub(crate) fn take_out(data: &mut LayoutData) -> Self {
        let is_marker = |node: &Node| node.shape == EXIT_SHAPE || node.shape == ENTRY_SHAPE;
        if !data.nodes.iter().any(is_marker) {
            return Self::default();
        }
        let mut placed: Vec<Placed> = data
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| is_marker(node))
            .filter_map(|(index, node)| {
                let after = node.shape == EXIT_SHAPE;
                let host = data.edges.iter().find_map(|edge| {
                    if after && edge.end == node.id {
                        Some(edge.start.clone())
                    } else if !after && edge.start == node.id {
                        Some(edge.end.clone())
                    } else {
                        None
                    }
                });
                host.map(|host| Placed {
                    index,
                    node: node.clone(),
                    vertical: vertical(&dir_near(data, &host)),
                    host,
                    after,
                    line: 0.0,
                    stub: STUB,
                })
            })
            .collect();
        // The size of a box along the stub (`out`) and along the side (`run`).
        let sizes = |vertical: bool, width: f64, height: f64| {
            if vertical {
                (width, height)
            } else {
                (height, width)
            }
        };
        // Each side of a host: its markers one after the other, centered on the node.
        let mut sides: Vec<(String, bool)> = Vec::new();
        for marker in &placed {
            let side = (marker.host.clone(), marker.after);
            if !sides.contains(&side) {
                sides.push(side);
            }
        }
        for (host, after) in sides {
            let (width, height) = data
                .nodes
                .iter()
                .find(|node| node.id == host)
                .map_or((0.0, 0.0), |node| {
                    (node.width.unwrap_or(0.0), node.height.unwrap_or(0.0))
                });
            let members: Vec<usize> = (0..placed.len())
                .filter(|&i| placed[i].host == host && placed[i].after == after)
                .collect();
            let vertical = placed[members[0]].vertical;
            let (_, run_size) = sizes(vertical, width, height);
            // Each row: its extent before the line and after it, along the side.
            let mut rows = Vec::new();
            let mut reach: f64 = 0.0;
            for &i in &members {
                let marker = &placed[i];
                let (m_out, m_run) = sizes(
                    vertical,
                    marker.node.width.unwrap_or(0.0),
                    marker.node.height.unwrap_or(0.0),
                );
                let labels: Vec<(f64, f64)> = data
                    .edges
                    .iter()
                    .filter(|edge| edge.end == marker.node.id && !edge.label.is_empty())
                    .map(|edge| {
                        sizes(
                            vertical,
                            edge.width.unwrap_or(0.0),
                            edge.height.unwrap_or(0.0),
                        )
                    })
                    .collect();
                let label_out = labels.iter().map(|l| l.0).fold(0.0, f64::max);
                let label_run: f64 = labels.iter().map(|l| l.1 + LABEL_GAP).sum();
                let stub = STUB.max(label_out + 2.0 * LABEL_GAP);
                rows.push(((m_run / 2.0).max(label_run), m_run / 2.0, stub));
                reach = reach.max(stub + m_out);
            }
            let total: f64 = rows
                .iter()
                .map(|(before, after, _)| before + after)
                .sum::<f64>()
                + SLOT_GAP * (rows.len() - 1) as f64;
            let start = run_size / 2.0 - total / 2.0;
            let mut at = start;
            for (&i, &(before, after_line, stub)) in members.iter().zip(&rows) {
                placed[i].line = at + before;
                placed[i].stub = stub;
                at += before + after_line + SLOT_GAP;
            }
            let room = match (vertical, after) {
                (true, true) => (width, start, reach, total),
                (true, false) => (-reach, start, reach, total),
                (false, true) => (start, height, total, reach),
                (false, false) => (start, -reach, total, reach),
            };
            data.nodes
                .iter_mut()
                .filter(|node| node.id == host)
                .for_each(|node| node.beside.push(room));
        }
        let ids: HashSet<String> = placed.iter().map(|marker| marker.node.id.clone()).collect();
        let mut stubs = Vec::new();
        for (index, edge) in data.edges.iter().enumerate() {
            let marker = placed
                .iter()
                .position(|marker| marker.node.id == edge.end || marker.node.id == edge.start);
            if let Some(marker) = marker {
                stubs.push((index, edge.clone(), marker));
            }
        }
        data.edges
            .retain(|edge| !ids.contains(&edge.start) && !ids.contains(&edge.end));
        data.nodes.retain(|node| !ids.contains(&node.id));
        Self { placed, stubs }
    }

    /// The sides of the nodes the markers take, for their self-loops to leave free.
    pub(crate) fn reserved(&self) -> Vec<Reserved> {
        let mut out: Vec<Reserved> = Vec::new();
        for marker in &self.placed {
            let entry = match out.iter_mut().position(|r| r.id == marker.host) {
                Some(index) => &mut out[index],
                None => {
                    out.push(Reserved {
                        id: marker.host.clone(),
                        before: false,
                        after: false,
                    });
                    out.last_mut().expect("just pushed")
                }
            };
            if marker.after {
                entry.after = true;
            } else {
                entry.before = true;
            }
        }
        out
    }

    /// Sets the markers and their stubs beside their nodes in ELK's result `graph`, and back into
    /// `data`, before the result is applied. A host the layout does not know leaves its markers
    /// out.
    pub(crate) fn put_back(
        &self,
        graph: &mut JsonNode,
        data: &mut LayoutData,
        state: &mut ElkState,
    ) {
        let mut boxes: HashMap<String, (BBox, String)> = HashMap::new();
        absolute_boxes(graph, Point::default(), &mut boxes);
        for host in self.placed.iter().map(|marker| marker.host.as_str()) {
            data.nodes
                .iter_mut()
                .filter(|node| node.id == host)
                .for_each(|node| node.beside.clear());
            find_mut(graph, host).into_iter().for_each(clear_beside);
        }
        // Each marker's host box, its parent, and the corner the parent's coordinates count from.
        let homes: Vec<Option<(BBox, Option<String>, Point)>> = self
            .placed
            .iter()
            .map(|marker| {
                let (host, _) = boxes.get(&marker.host)?;
                let parent = state.parent_by_id.get(&marker.host).cloned();
                let origin = parent
                    .as_ref()
                    .and_then(|parent| boxes.get(parent))
                    .map_or_else(Point::default, |(bbox, _)| Point::new(bbox.x, bbox.y));
                Some((*host, parent, origin))
            })
            .collect();
        // Markers go back in the order of the nodes, stubs in the order of the edges.
        for (marker, (host, parent, origin)) in self
            .placed
            .iter()
            .zip(&homes)
            .filter_map(|(marker, home)| home.as_ref().map(|home| (marker, home)))
        {
            let (width, height) = (
                marker.node.width.unwrap_or(0.0),
                marker.node.height.unwrap_or(0.0),
            );
            let center = marker.center(*host);
            let json = JsonNode {
                id: marker.node.id.clone(),
                x: Some(center.x - width / 2.0 - origin.x),
                y: Some(center.y - height / 2.0 - origin.y),
                width: Some(width),
                height: Some(height),
                ..JsonNode::default()
            };
            match parent.as_deref().and_then(|parent| find_mut(graph, parent)) {
                Some(group) => group.children.push(json),
                None => graph.children.push(json),
            }
            if let Some(parent) = parent {
                state
                    .parent_by_id
                    .insert(marker.node.id.clone(), parent.clone());
                state
                    .children_by_id
                    .entry(parent.clone())
                    .or_default()
                    .push(marker.node.id.clone());
            }
            data.nodes
                .insert(marker.index.min(data.nodes.len()), marker.node.clone());
        }
        for (index, edge, marker_index, host, origin) in
            self.stubs.iter().filter_map(|(index, edge, marker_index)| {
                let (host, _, origin) = homes[*marker_index].as_ref()?;
                Some((index, edge, marker_index, *host, *origin))
            })
        {
            let marker = &self.placed[*marker_index];
            let relative = |point: Point| JsonPoint {
                x: point.x - origin.x,
                y: point.y - origin.y,
            };
            let (near, far) = marker.stub_ends(host);
            let (start, end) = if marker.after {
                (near, far)
            } else {
                (far, near)
            };
            // The exit stubs of one marker stack their labels before the line, along the side.
            let earlier: f64 = self
                .stubs
                .iter()
                .take_while(|(other, _, _)| other != index)
                .filter(|(_, other, m)| m == marker_index && !other.label.is_empty())
                .map(|(_, other, _)| marker.run_size(other) + LABEL_GAP)
                .sum();
            let (label_width, label_height) = if edge.label.is_empty() {
                (0.0, 0.0)
            } else {
                (edge.width.unwrap_or(0.0), edge.height.unwrap_or(0.0))
            };
            let label_center = marker.label_center(host, edge, earlier);
            let label_corner = relative(Point::new(
                label_center.x - label_width / 2.0,
                label_center.y - label_height / 2.0,
            ));
            graph.edges.push(JsonEdge {
                id: edge.id.clone(),
                sources: vec![edge.start.clone()],
                targets: vec![edge.end.clone()],
                labels: vec![JsonLabel {
                    text: Some(edge.label.clone()),
                    x: Some(label_corner.x),
                    y: Some(label_corner.y),
                    width: Some(label_width),
                    height: Some(label_height),
                    ..JsonLabel::default()
                }],
                sections: vec![JsonEdgeSection {
                    id: format!("{}_s0", edge.id),
                    start_point: Some(relative(start)),
                    end_point: Some(relative(end)),
                    ..JsonEdgeSection::default()
                }],
                ..JsonEdge::default()
            });
            data.edges
                .insert((*index).min(data.edges.len()), edge.clone());
        }
    }

    /// Whether every marker, stub and stub label stands clear of everything it does not belong to
    /// in the applied layout `data`.
    pub(crate) fn clear(&self, data: &LayoutData) -> bool {
        let ids: HashSet<&str> = self.placed.iter().map(|m| m.node.id.as_str()).collect();
        let stubs: HashSet<&str> = self.stubs.iter().map(|(_, e, _)| e.id.as_str()).collect();
        let groups: HashSet<&str> = data
            .nodes
            .iter()
            .filter(|node| node.is_group)
            .map(|node| node.id.as_str())
            .collect();
        for marker in data
            .nodes
            .iter()
            .filter(|node| ids.contains(node.id.as_str()))
        {
            let Some(own) = node_box(marker).map(|own| grown(own, CLEARANCE)) else {
                continue;
            };
            let host = self
                .placed
                .iter()
                .find(|m| m.node.id == marker.id)
                .map_or("", |m| m.host.as_str());
            let touches_node = data.nodes.iter().any(|node| {
                node.id != marker.id
                    && node.id != host
                    && !groups.contains(node.id.as_str())
                    && node_box(node).is_some_and(|other| overlaps(own, other))
            });
            let touches_edge = data.edges.iter().any(|edge| {
                edge.start != marker.id
                    && edge.end != marker.id
                    && edge
                        .points
                        .windows(2)
                        .any(|pair| crosses(pair[0], pair[1], own))
            });
            if touches_node || touches_edge {
                return false;
            }
        }
        for stub in data
            .edges
            .iter()
            .filter(|edge| stubs.contains(edge.id.as_str()))
        {
            let ends = [stub.start.as_str(), stub.end.as_str()];
            let crossed = data.nodes.iter().any(|node| {
                !ends.contains(&node.id.as_str())
                    && !groups.contains(node.id.as_str())
                    && node_box(node).is_some_and(|other| {
                        stub.points
                            .windows(2)
                            .any(|pair| crosses(pair[0], pair[1], other))
                    })
            });
            if crossed {
                return false;
            }
        }
        true
    }
}

impl Placed {
    /// A point given by its distance out of the host's side (`out`) and along the side (`run`,
    /// from the host's top left corner), for the host's box `host`.
    fn point(&self, host: BBox, out: f64, run: f64) -> Point {
        match (self.vertical, self.after) {
            (true, true) => Point::new(host.right() + out, host.y + run),
            (true, false) => Point::new(host.x - out, host.y + run),
            (false, true) => Point::new(host.x + run, host.bottom() + out),
            (false, false) => Point::new(host.x + run, host.y - out),
        }
    }

    /// The size of the marker along its stub.
    fn out_size(&self) -> f64 {
        if self.vertical {
            self.node.width.unwrap_or(0.0)
        } else {
            self.node.height.unwrap_or(0.0)
        }
    }

    /// The size of an edge's label along the host's side.
    fn run_size(&self, edge: &Edge) -> f64 {
        if self.vertical {
            edge.height.unwrap_or(0.0)
        } else {
            edge.width.unwrap_or(0.0)
        }
    }

    /// The center of the marker beside the host's box `host`.
    fn center(&self, host: BBox) -> Point {
        self.point(host, self.stub + self.out_size() / 2.0, self.line)
    }

    /// The ends of the stub: on the host's side and on the marker's.
    fn stub_ends(&self, host: BBox) -> (Point, Point) {
        (
            self.point(host, 0.0, self.line),
            self.point(host, self.stub, self.line),
        )
    }

    /// The center of a stub's label beside the stub, before it along the side, after the labels
    /// of the marker's earlier stubs (`earlier`).
    fn label_center(&self, host: BBox, edge: &Edge, earlier: f64) -> Point {
        if edge.label.is_empty() {
            return self.point(host, self.stub / 2.0, self.line);
        }
        let run = self.line - LABEL_GAP - earlier - self.run_size(edge) / 2.0;
        self.point(host, self.stub / 2.0, run)
    }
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
            width: Some(60.0),
            height: Some(40.0),
            ..Node::default()
        }
    }

    /// An edge with a route from `start` to `end` in the layout of [`chain`], going around to the
    /// side when it is not between neighbors.
    fn edge(data: &LayoutData, start: &str, end: &str) -> Edge {
        let at = |id: &str| data.nodes.iter().find(|node| node.id == id).unwrap();
        let (a, b) = (at(start), at(end));
        let (ya, yb) = (a.y.unwrap(), b.y.unwrap());
        let (xa, xb) = (a.x.unwrap(), b.x.unwrap());
        let side = if (ya - yb).abs() > 100.0 { 50.0 } else { 0.0 };
        Edge {
            id: format!("L_{start}_{end}_0"),
            start: start.to_owned(),
            end: end.to_owned(),
            edge_type: "arrow_point".to_owned(),
            thickness: "normal".to_owned(),
            arrow_type_start: "none".to_owned(),
            arrow_type_end: "arrow_point".to_owned(),
            points: vec![
                Point::new(xa, ya),
                Point::new(xa + side, ya),
                Point::new(xb + side, yb),
                Point::new(xb, yb),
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
    fn a_small_diagram_has_no_candidates() {
        let mut data = chain(10);
        add(&mut data, "N9", "N0");
        assert!(candidates(&data, &[]).is_empty());
    }

    #[test]
    fn a_far_back_edge_is_a_candidate_and_a_near_one_is_not() {
        let mut data = chain(24);
        let far = add(&mut data, "N20", "N1");
        add(&mut data, "N5", "N3");
        // A forward edge that skips far is no candidate either.
        add(&mut data, "N2", "N22");
        assert_eq!(candidates(&data, &[]), vec![vec![far]]);
    }

    #[test]
    fn the_far_edges_into_a_hub_go_together_and_the_short_ones_stay() {
        // A hub below the end of the chain, reached from far up and from right above it.
        let hub = |data: &mut LayoutData| {
            data.nodes.push(Node {
                x: Some(60.0),
                ..node("H", 2400.0)
            });
            data.nodes.push(Node {
                x: Some(120.0),
                ..node("M", 2300.0)
            });
        };
        let mut data = chain(24);
        hub(&mut data);
        let far: Vec<String> = ["N2", "N5", "N9"]
            .iter()
            .map(|source| add(&mut data, source, "H"))
            .collect();
        add(&mut data, "N23", "H");
        add(&mut data, "M", "H");
        assert_eq!(candidates(&data, &[]), vec![far]);
        // With fewer far edges, the node is no hub.
        let mut data = chain(24);
        hub(&mut data);
        add(&mut data, "N2", "H");
        add(&mut data, "N5", "H");
        add(&mut data, "N23", "H");
        add(&mut data, "M", "H");
        assert!(candidates(&data, &[]).is_empty());
    }

    #[test]
    fn a_hub_may_stand_alone_but_nothing_else_may() {
        let mut data = chain(24);
        // An island hangs on one far back edge: cutting it would split the drawing.
        data.nodes.push(Node {
            x: Some(300.0),
            ..node("X", 100.0)
        });
        add(&mut data, "N22", "X");
        assert!(candidates(&data, &[]).is_empty());
        // A sink fed by far edges only stands alone with its entry marker.
        let mut data = chain(24);
        data.nodes.push(Node {
            x: Some(300.0),
            ..node("S", 2300.0)
        });
        for source in ["N1", "N4", "N8", "N12"] {
            add(&mut data, source, "S");
        }
        assert_eq!(candidates(&data, &[]).len(), 1);
    }

    #[test]
    fn edges_cut_already_and_uncuttable_edges_are_no_candidates() {
        let mut data = chain(24);
        let far = add(&mut data, "N20", "N1");
        assert!(candidates(&data, std::slice::from_ref(&far)).is_empty());
        let mut data = chain(24);
        let mut hidden = edge(&data, "N20", "N1");
        hidden.thickness = "invisible".to_owned();
        data.edges.push(hidden);
        data.nodes.push(Node {
            is_group: true,
            ..node("G", 0.0)
        });
        data.edges.push(edge(&data, "N22", "G"));
        assert!(candidates(&data, &[]).is_empty());
    }

    #[test]
    fn a_diagram_without_routes_or_places_has_no_candidates() {
        let mut data = chain(24);
        add(&mut data, "N20", "N1");
        for edge in &mut data.edges {
            edge.points.clear();
        }
        assert!(candidates(&data, &[]).is_empty());
        let mut data = chain(24);
        add(&mut data, "N20", "N1");
        for node in &mut data.nodes {
            node.x = None;
        }
        assert!(candidates(&data, &[]).is_empty());
    }

    #[test]
    fn only_marked_edges_that_can_be_cut_count() {
        let mut data = chain(4);
        add(&mut data, "N3", "N0");
        add(&mut data, "N2", "N2");
        for edge in &mut data.edges[3..] {
            edge.connector = Some(String::new());
        }
        assert_eq!(marked(&data), vec!["L_N3_N0_0".to_owned()]);
    }

    #[test]
    fn a_cut_pays_when_it_is_smaller_untangled_and_clearly_shorter() {
        let before = Metrics {
            area: 100.0,
            crossings: 3,
            length: 1000.0,
        };
        let after = |area, crossings, length| Metrics {
            area,
            crossings,
            length,
        };
        assert!(pays(&before, &after(100.0, 3, 900.0)));
        assert!(!pays(&before, &after(100.0, 3, 901.0)));
        assert!(!pays(&before, &after(101.0, 0, 500.0)));
        assert!(!pays(&before, &after(50.0, 4, 500.0)));
    }

    #[test]
    fn the_metrics_count_crossings_and_length() {
        let mut data = LayoutData::default();
        let line = |id: &str, a: (f64, f64), b: (f64, f64)| Edge {
            id: id.to_owned(),
            points: vec![Point::new(a.0, a.1), Point::new(b.0, b.1)],
            ..Edge::default()
        };
        data.edges.push(line("a", (0.0, 0.0), (100.0, 100.0)));
        data.edges.push(line("b", (0.0, 100.0), (100.0, 0.0)));
        // A touch at an end is no crossing.
        data.edges.push(line("c", (100.0, 100.0), (200.0, 100.0)));
        let metrics = Metrics::of(&data);
        assert_eq!(metrics.crossings, 1);
        assert_eq!(metrics.area, 200.0 * 100.0);
        assert!((metrics.length - (2.0 * 100.0 * 2f64.sqrt() + 100.0)).abs() < 1e-9);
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
        // The tag points across the flow, along its stub.
        assert_eq!(exit.dir.as_deref(), Some("LR"));
        let stub = data.edges.iter().find(|e| e.id == back).unwrap();
        assert_eq!(stub.end, "connector-exit-A");
        assert_eq!(stub.label, "retry");
        assert_eq!(stub.arrow_type_end, "none");
        let from = data.edges.iter().find(|e| e.start == entry.id).unwrap();
        assert_eq!((from.end.as_str(), from.label.as_str()), ("N0", ""));
        assert_eq!(from.id, format!("{back}-entry"));
        assert_eq!(from.arrow_type_end, "arrow_point");
        assert_eq!(letter_count(&chain_with_cut(), &[back]), 1);
    }

    fn chain_with_cut() -> LayoutData {
        let mut data = chain(4);
        add(&mut data, "N3", "N0");
        data
    }

    #[test]
    fn markers_share_by_target_and_take_fresh_ids() {
        let mut data = chain(6);
        // A node that already holds the id a marker would take.
        data.nodes.push(node("connector-exit-A", 900.0));
        let a = add(&mut data, "N5", "N0");
        let b = add(&mut data, "N4", "N0");
        let c = add(&mut data, "N5", "N1");
        let twin = edge(&data, "N5", "N0");
        data.edges.push(Edge {
            id: "twin".to_owned(),
            ..twin
        });
        cut(&mut data, &[a, b, c, "twin".to_owned()], "svg");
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
        // Parallel cut edges share their exit marker.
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
    fn a_marked_edge_takes_its_text_or_the_first_letter() {
        let mut data = chain(6);
        let auto = add(&mut data, "N5", "N0");
        let marked = add(&mut data, "N4", "N1");
        let texted = add(&mut data, "N3", "N2");
        data.edges[6].connector = Some(String::new());
        data.edges[7].connector = Some("A".to_owned());
        cut(&mut data, &[auto, marked, texted], "svg");
        let letter_of = |target: &str| {
            let entry = data
                .edges
                .iter()
                .find(|e| e.end == target && e.id.ends_with("-entry"))
                .unwrap();
            data.nodes
                .iter()
                .find(|n| n.id == entry.start)
                .unwrap()
                .label
                .clone()
        };
        // The text takes `A`; the marked edge the first free letter; the automatic one the next.
        assert_eq!(letter_of("N2"), "A");
        assert_eq!(letter_of("N1"), "B");
        assert_eq!(letter_of("N0"), "C");
    }

    #[test]
    fn cutting_nothing_changes_nothing() {
        let mut data = chain(4);
        cut(&mut data, &["no-such-edge".to_owned()], "svg");
        assert_eq!(data.nodes.len(), 4);
        assert_eq!(data.edges.len(), 3);
        assert!(Markers::take_out(&mut data).reserved().is_empty());
    }

    #[test]
    fn markers_leave_the_layout_and_keep_their_room_beside_their_nodes() {
        let mut data = chain(4);
        let back = add(&mut data, "N3", "N0");
        cut(&mut data, std::slice::from_ref(&back), "svg");
        for node in &mut data.nodes {
            node.width.get_or_insert(24.0);
            node.height.get_or_insert(20.0);
        }
        let markers = Markers::take_out(&mut data);
        assert_eq!(data.nodes.len(), 4);
        assert_eq!(data.edges.len(), 3);
        // The exit marker's room is to the right of its source, the entry marker's to the left
        // of its target: the stub and the marker, centered on the node.
        let room = |id: &str| {
            data.nodes
                .iter()
                .find(|n| n.id == id)
                .unwrap()
                .beside
                .clone()
        };
        assert_eq!(room("N3"), vec![(60.0, 10.0, STUB + 24.0, 20.0)]);
        assert_eq!(room("N0"), vec![(-(STUB + 24.0), 10.0, STUB + 24.0, 20.0)]);
        assert_eq!(
            markers.reserved(),
            vec![
                Reserved {
                    id: "N0".to_owned(),
                    before: true,
                    after: false
                },
                Reserved {
                    id: "N3".to_owned(),
                    before: false,
                    after: true
                }
            ]
        );
    }

    #[test]
    fn a_marker_sets_its_place_and_its_stub_from_its_node() {
        let marker = Placed {
            index: 0,
            node: Node {
                width: Some(24.0),
                height: Some(20.0),
                ..Node::default()
            },
            host: "N".to_owned(),
            after: true,
            vertical: false,
            line: 30.0,
            stub: STUB,
        };
        let host = BBox::new(100.0, 100.0, 60.0, 40.0);
        // Beside a flow from left to right, an exit marker stands below its node.
        assert_eq!(marker.center(host), Point::new(130.0, 140.0 + STUB + 10.0));
        assert_eq!(
            marker.stub_ends(host),
            (Point::new(130.0, 140.0), Point::new(130.0, 140.0 + STUB))
        );
        let labelled = Edge {
            label: "fails".to_owned(),
            width: Some(30.0),
            height: Some(14.0),
            ..Edge::default()
        };
        // A label stands beside the stub, before it along the side.
        assert_eq!(
            marker.label_center(host, &labelled, 0.0),
            Point::new(100.0 + 30.0 - LABEL_GAP - 15.0, 140.0 + STUB / 2.0)
        );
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
        assert_eq!(id_part("R 1!"), "R-1-");
    }

    #[test]
    fn a_marker_points_across_the_flow_of_its_subgraph() {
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
        assert_eq!(exit.dir.as_deref(), Some("TB"));
        assert_eq!(exit.parent_id.as_deref(), Some("G"));
    }

    #[test]
    fn a_marker_in_a_cycle_of_parents_takes_the_diagram_direction() {
        let mut data = chain(4);
        data.nodes[3].parent_id = Some("N2".to_owned());
        data.nodes[2].parent_id = Some("N3".to_owned());
        let back = add(&mut data, "N3", "N0");
        cut(&mut data, &[back], "svg");
        let exit = data.nodes.iter().find(|n| n.shape == EXIT_SHAPE).unwrap();
        assert_eq!(exit.dir.as_deref(), Some("LR"));
    }

    #[test]
    fn the_flow_runs_along_each_direction() {
        let point = Point::new(3.0, 5.0);
        let along = |direction: &str| Along::of(direction).at(point);
        assert_eq!(
            [along("TB"), along("BT"), along("LR"), along("RL")],
            [5.0, -5.0, 3.0, -3.0]
        );
    }

    #[test]
    fn the_longer_candidate_goes_first() {
        let mut data = chain(24);
        let shorter = add(&mut data, "N20", "N1");
        let longer = add(&mut data, "N23", "N2");
        assert_eq!(candidates(&data, &[]), vec![vec![longer], vec![shorter]]);
    }

    #[test]
    fn members_of_a_subgraph_hang_on_its_frame() {
        let mut data = chain(24);
        data.nodes.push(Node {
            is_group: true,
            ..node("G", 0.0)
        });
        data.nodes[1].parent_id = Some("G".to_owned());
        // A parent the diagram does not hold, and an edge to a node it does not hold, are left
        // out.
        data.nodes[2].parent_id = Some("gone".to_owned());
        data.edges.push(Edge {
            end: "nowhere".to_owned(),
            ..edge(&data, "N3", "N4")
        });
        let far = add(&mut data, "N20", "N1");
        assert_eq!(candidates(&data, &[]), vec![vec![far]]);
    }

    #[test]
    fn the_metrics_leave_out_what_has_no_place_and_routes_too_long_to_test() {
        let mut data = LayoutData::default();
        data.nodes.push(Node {
            x: None,
            ..node("lost", 0.0)
        });
        data.edges.push(Edge {
            id: "long".to_owned(),
            points: vec![Point::new(0.0, 0.0), Point::new(100_000.0, 100_000.0)],
            label: "far".to_owned(),
            x: Some(50.0),
            y: Some(50.0),
            width: Some(20.0),
            height: Some(10.0),
            ..Edge::default()
        });
        data.edges.push(Edge {
            id: "across".to_owned(),
            points: vec![Point::new(0.0, 100_000.0), Point::new(100_000.0, 0.0)],
            ..Edge::default()
        });
        let metrics = Metrics::of(&data);
        assert_eq!(metrics.crossings, 0);
        assert_eq!(metrics.area, 100_000.0 * 100_000.0);
    }

    #[test]
    fn edges_into_one_target_with_one_look_take_one_letter() {
        let mut data = chain(6);
        let a = add(&mut data, "N5", "N0");
        let b = add(&mut data, "N4", "N0");
        assert_eq!(letter_count(&data, &[a.clone(), b.clone()]), 1);
        data.edges.last_mut().unwrap().connector = Some("R".to_owned());
        assert_eq!(letter_count(&data, &[a, b]), 2);
    }

    #[test]
    fn a_node_with_an_exit_and_an_entry_reserves_both_sides() {
        let mut data = chain(4);
        let back = add(&mut data, "N3", "N0");
        let ahead = add(&mut data, "N0", "N3");
        cut(&mut data, &[back, ahead], "svg");
        let markers = Markers::take_out(&mut data);
        let both = |id: &str| Reserved {
            id: id.to_owned(),
            before: true,
            after: true,
        };
        let mut reserved = markers.reserved();
        reserved.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(reserved, vec![both("N0"), both("N3")]);
    }

    /// A chain with two labeled back edges from `N3`, inside the subgraph `G`, to `N0`, cut and
    /// taken out of the layout.
    fn taken_out() -> (LayoutData, Markers) {
        let mut data = chain(4);
        data.nodes.push(Node {
            is_group: true,
            ..node("G", 300.0)
        });
        data.nodes[3].parent_id = Some("G".to_owned());
        let back = add(&mut data, "N3", "N0");
        let twin = Edge {
            id: "twin".to_owned(),
            ..edge(&data, "N3", "N0")
        };
        data.edges.push(twin);
        for (edge, label) in data.edges[3..].iter_mut().zip(["retry", "again"]) {
            edge.label = label.to_owned();
            edge.width = Some(30.0);
            edge.height = Some(14.0);
        }
        cut(&mut data, &[back, "twin".to_owned()], "svg");
        for node in &mut data.nodes {
            node.width.get_or_insert(24.0);
            node.height.get_or_insert(20.0);
        }
        let markers = Markers::take_out(&mut data);
        (data, markers)
    }

    #[test]
    fn markers_go_back_beside_their_nodes_in_the_frame_of_their_subgraph() {
        let (mut data, markers) = taken_out();
        let at = |id: &str, x: f64, y: f64| JsonNode {
            id: id.to_owned(),
            x: Some(x),
            y: Some(y),
            width: Some(60.0),
            height: Some(40.0),
            ..JsonNode::default()
        };
        // `N0` is missing from the result: its entry marker stays out.
        let mut graph = JsonNode {
            children: vec![
                at("N1", 0.0, 100.0),
                at("N2", 0.0, 200.0),
                JsonNode {
                    children: vec![at("N3", 10.0, 20.0)],
                    width: Some(200.0),
                    height: Some(100.0),
                    ..at("G", 0.0, 300.0)
                },
            ],
            ..JsonNode::default()
        };
        let mut state = ElkState::default();
        state.parent_by_id.insert("N3".to_owned(), "G".to_owned());
        state
            .children_by_id
            .insert("G".to_owned(), vec!["N3".to_owned()]);
        markers.put_back(&mut graph, &mut data, &mut state);
        // The labels make the stub longer than the shortest.
        let stub = markers
            .placed
            .iter()
            .find(|marker| marker.after)
            .unwrap()
            .stub;
        assert_eq!(stub, 30.0 + 2.0 * LABEL_GAP);
        let group = &graph.children[2];
        let exit = group
            .children
            .iter()
            .find(|child| child.id == "connector-exit-A")
            .unwrap();
        // In the frame of `G`, right of `N3` past its stub.
        assert_eq!(exit.x, Some(10.0 + 60.0 + stub));
        assert_eq!(state.parent_by_id["connector-exit-A"], "G");
        assert!(state.children_by_id["G"].contains(&"connector-exit-A".to_owned()));
        assert!(data.nodes.iter().any(|node| node.id == "connector-exit-A"));
        assert!(!data.nodes.iter().any(|node| node.id == "connector-entry-A"));
        // Both stubs run from `N3` to the marker; their labels stack along the side.
        let stubs: Vec<&JsonEdge> = graph.edges.iter().collect();
        assert_eq!(stubs.len(), 2);
        let section = &stubs[0].sections[0];
        assert_eq!(section.start_point.unwrap().x, 70.0);
        assert_eq!(section.end_point.unwrap().x, 70.0 + stub);
        let label_y = |edge: &JsonEdge| edge.labels[0].y.unwrap();
        assert_eq!(label_y(stubs[1]) - label_y(stubs[0]), -(14.0 + LABEL_GAP));
        assert_eq!(
            data.edges.iter().filter(|edge| edge.end == exit.id).count(),
            2
        );
    }

    #[test]
    fn a_marker_must_stand_clear_of_what_it_does_not_belong_to() {
        let (_, markers) = taken_out();
        let place = |id: &str, x: f64, y: f64, width: f64| Node {
            id: id.to_owned(),
            x: Some(x),
            y: Some(y),
            width: Some(width),
            height: Some(20.0),
            ..Node::default()
        };
        let stub = |id: &str, end: &str, points: Vec<Point>| Edge {
            id: id.to_owned(),
            start: "N3".to_owned(),
            end: end.to_owned(),
            points,
            ..Edge::default()
        };
        let mut data = LayoutData::default();
        data.nodes.push(place("N3", 0.0, 0.0, 60.0));
        data.nodes.push(place("connector-exit-A", 60.0, 0.0, 24.0));
        // A marker without a place, and a frame around everything, are no obstacles.
        data.nodes.push(Node {
            x: None,
            ..place("connector-entry-A", 0.0, 0.0, 24.0)
        });
        data.nodes.push(Node {
            is_group: true,
            ..place("G", 0.0, 0.0, 400.0)
        });
        data.nodes.push(place("far", 300.0, 300.0, 60.0));
        data.edges.push(stub(
            "L_N3_N0_0",
            "connector-exit-A",
            vec![Point::new(30.0, 0.0), Point::new(48.0, 0.0)],
        ));
        assert!(markers.clear(&data));
        // Another node on the marker.
        let mut near = data.clone();
        near.nodes.push(place("near", 70.0, 0.0, 10.0));
        assert!(!markers.clear(&near));
        // Another edge through the marker.
        let mut through = data.clone();
        through.edges.push(Edge {
            id: "other".to_owned(),
            start: "far".to_owned(),
            end: "N3".to_owned(),
            points: vec![Point::new(60.0, -100.0), Point::new(60.0, 100.0)],
            ..Edge::default()
        });
        assert!(!markers.clear(&through));
        // A stub through another node.
        let mut crossed = data;
        crossed.edges[0].points = vec![Point::new(30.0, 0.0), Point::new(300.0, 300.0)];
        assert!(!markers.clear(&crossed));
    }
}
