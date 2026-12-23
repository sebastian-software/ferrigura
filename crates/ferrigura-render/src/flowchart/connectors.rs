//! Connectors: flowchart edges cut in two, as the on-page connectors of a classic flowchart. A cut
//! edge is not drawn across the drawing. In its place, its source leads to a small exit marker
//! right beside it, and the edge arrives at its target from an entry marker, or from no marker at
//! all where the target is marked as an airport. See `docs/diagrams/flowchart.md#connectors`.
//!
//! What is cut is the author's choice, with one opt-in helper:
//!
//! - **An airport** (`Log@{ connector: true }`): every edge into the node is cut, all or none. It
//!   reads one of two ways ([`Reading`]): each source shows a lettered exit marker and the airport
//!   one entry marker with the same letter, or each source shows a tag with the airport's name and
//!   the airport carries a badge.
//! - **A single edge** (`e1@{ connector: true }`): that edge alone is cut, with a lettered pair.
//! - **The automatic choice**, with `elk.connectors`, only picks airports ([`candidates`]): nodes
//!   that many sources from across the drawing visit on the side. Each is tried with a layout of its
//!   own and kept only where the drawing gets no larger, no more tangled and clearly shorter
//!   ([`pays`]).
//!
//! The markers take no part in the layout ([`Markers`]): the room of a marker and its stub is kept
//! beside its node as the room of a self-loop is (`Node::beside`), and the marker is set into it
//! after the layout.

use std::collections::{HashMap, HashSet};

use ferrigura_elk::json::{JsonEdge, JsonEdgeSection, JsonLabel, JsonNode, JsonPoint};
use ferrigura_model::flowchart::NodeConnector;
use ferrigura_model::value::Value;

use crate::unified::Config;
use crate::unified::data::{Edge, LayoutData, Node};
use crate::unified::elk_build::ElkState;
use crate::unified::geom::{BBox, Point};
use crate::unified::loops::Reserved;
use crate::unified::room::{absolute_boxes, clear_beside, crosses, find_mut, grown, overlaps};

/// The least number of nodes of a diagram that the automatic choice looks at.
pub(crate) const MIN_NODES: usize = 16;
/// The least number of edges of a diagram that the automatic choice looks at.
pub(crate) const MIN_EDGES: usize = 20;
/// The most airports of one diagram that the automatic choice fills up to.
pub(crate) const MAX_AIRPORTS: usize = 3;
/// The most candidates the automatic choice tries, each with a layout of its own.
pub(crate) const MAX_TRIALS: usize = 3;
/// How many edges a node takes in at least to be an automatic airport.
pub(crate) const AIRPORT_MIN_IN: usize = 4;
/// How many edges a node takes in at most to be an automatic airport: a larger hub stays drawn.
pub(crate) const AIRPORT_MAX_IN: usize = 16;
/// How many of an automatic airport's incoming routes are far at least.
pub(crate) const AIRPORT_FAR: usize = 3;
/// How many layers an automatic airport's sources span at least.
pub(crate) const AIRPORT_LAYERS: usize = 3;
/// The share of an automatic airport's incoming edges that are side trips at least: their source
/// also goes on elsewhere.
pub(crate) const SIDE_TRIPS: f64 = 0.5;
/// How many times the median route a route is at least to be far.
pub(crate) const FAR: f64 = 1.5;
/// The share of the total edge length an automatic airport saves at least to stay.
pub(crate) const GAIN: f64 = 0.1;
/// The room between a node and its marker: the length of a stub without a label.
pub(crate) const STUB: f64 = 16.0;
/// The room between a stub's label and its stub, and beyond the label along the stub.
pub(crate) const LABEL_GAP: f64 = 4.0;
/// The room between two markers on one side of a node.
pub(crate) const SLOT_GAP: f64 = 6.0;
/// The most characters of an airport's name on a tag; a longer name ends in `…` there.
pub(crate) const NAME_CHARS: usize = 16;
/// How far an airport's badge reaches into the airport: the point of its tag.
const BADGE_INSET: f64 = 7.0;
/// The least room between a marker or its stub and anything it does not belong to.
const CLEARANCE: f64 = 2.0;

/// The shape of an exit marker, where a cut edge leaves its source.
pub(crate) const EXIT_SHAPE: &str = "connectorExit";
/// The shape of an entry marker, where a cut edge reaches its target.
pub(crate) const ENTRY_SHAPE: &str = "connectorEntry";
/// The shape of an airport's badge in the name reading.
pub(crate) const BADGE_SHAPE: &str = "connectorBadge";
/// The text of an airport's badge.
const BADGE_TEXT: &str = "→";
/// The metadata key that names the node a badge stands on.
const BADGE_HOST: &str = "connectorHost";

/// How the cut edges into an airport read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reading {
    /// Each source shows an exit marker with a letter, and the airport one entry marker with the
    /// same letter. The text is the letter, empty for the next free one.
    Letter(String),
    /// Each source shows a tag with the airport's name, and the airport carries a badge.
    Name,
}

/// The reading of `connector: true`, and of an automatic airport.
pub(crate) const DEFAULT_READING: Reading = Reading::Name;

impl Reading {
    /// The reading of an airport's mark, `None` for a mark that makes no airport.
    fn of(mark: &NodeConnector) -> Option<Self> {
        match mark {
            NodeConnector::Flag(false) => None,
            NodeConnector::Flag(true) => Some(DEFAULT_READING),
            NodeConnector::Text(text) if text == "name" => Some(Self::Name),
            NodeConnector::Text(text) if text == "letter" => Some(Self::Letter(String::new())),
            NodeConnector::Text(text) => Some(Self::Letter(text.clone())),
        }
    }
}

/// What to cut: single edges by id, and airports by node id with their reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Plan {
    /// The marked edges, in the order of the edges, that no airport covers.
    pub(crate) edges: Vec<String>,
    /// The airports, in the order of the nodes.
    pub(crate) airports: Vec<(String, Reading)>,
}

impl Plan {
    /// Whether the plan cuts nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.edges.is_empty() && self.airports.is_empty()
    }

    /// The plan with one more airport.
    pub(crate) fn with_airport(&self, id: &str, reading: Reading) -> Self {
        let mut plan = self.clone();
        plan.airports.push((id.to_owned(), reading));
        plan
    }
}

/// Whether a flowchart may have connectors at all in this view: in the default look. The caller
/// asks only on the ELK path.
pub(crate) fn drawn(config: &Config<'_>) -> bool {
    config.globals.look == "neo"
}

/// Whether the automatic choice picks airports too: `elk.connectors` is `true`.
pub(crate) fn automatic(config: &Config<'_>) -> bool {
    drawn(config) && config.section.elk.connectors == Some(true)
}

/// What the author marked: the airports, the nodes no subgraph whose mark makes them one, and the
/// marked edges that can be cut and do not lead into an airport, which cuts them anyway.
pub(crate) fn marked(data: &LayoutData) -> Plan {
    let leaves = leaves(data);
    let airports: Vec<(String, Reading)> = data
        .nodes
        .iter()
        .filter(|node| !node.is_group)
        .filter_map(|node| {
            let reading = node.connector.as_ref().and_then(Reading::of)?;
            Some((node.id.clone(), reading))
        })
        .collect();
    let edges = data
        .edges
        .iter()
        .filter(|edge| {
            edge.connector.is_some()
                && cuttable(edge, &leaves)
                && !airports.iter().any(|(id, _)| *id == edge.end)
        })
        .map(|edge| edge.id.clone())
        .collect();
    Plan { edges, airports }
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

/// The nodes that may become automatic airports, read from the structure alone, before any layout:
/// the nodes no subgraph, not marked either way, that take in [`AIRPORT_MIN_IN`] to
/// [`AIRPORT_MAX_IN`] edges that can be cut, at least [`SIDE_TRIPS`] of them side trips, whose
/// source also leads elsewhere. A diagram with fewer than [`MIN_NODES`] nodes or [`MIN_EDGES`]
/// edges has none. Without one, the automatic choice runs no extra layout.
pub(crate) fn open_hubs(data: &LayoutData, plan: &Plan) -> Vec<String> {
    let leaves = leaves(data);
    if leaves.len() < MIN_NODES || data.edges.len() < MIN_EDGES {
        return Vec::new();
    }
    let mut out_to: HashMap<&str, HashSet<&str>> = HashMap::new();
    let mut into: HashMap<&str, Vec<&Edge>> = HashMap::new();
    for edge in &data.edges {
        if edge.thickness != "invisible" && edge.start != edge.end {
            out_to
                .entry(edge.start.as_str())
                .or_default()
                .insert(edge.end.as_str());
        }
        if cuttable(edge, &leaves) {
            into.entry(edge.end.as_str()).or_default().push(edge);
        }
    }
    data.nodes
        .iter()
        .filter(|node| {
            !node.is_group
                && node.connector.is_none()
                && !plan.airports.iter().any(|(id, _)| *id == node.id)
        })
        .filter(|node| {
            let incoming = into.get(node.id.as_str()).map_or(&[][..], Vec::as_slice);
            let side_trips = incoming
                .iter()
                .filter(|edge| {
                    out_to
                        .get(edge.start.as_str())
                        .is_some_and(|ends| ends.iter().any(|end| *end != node.id))
                })
                .count();
            (AIRPORT_MIN_IN..=AIRPORT_MAX_IN).contains(&incoming.len())
                && side_trips as f64 >= SIDE_TRIPS * incoming.len() as f64
        })
        .map(|node| node.id.clone())
        .collect()
}

/// The automatic airports to try, chosen on the laid-out diagram `data` from the [`open_hubs`], the
/// most promising first: those whose incoming edges all run forward, at least [`AIRPORT_FAR`] of
/// them far, with routes longer than [`FAR`] times the median route, from sources that span at
/// least [`AIRPORT_LAYERS`] layers, the median distance along the flow between the nodes of a
/// forward edge. A plain join of the layer before is no airport, and neither is a step that a loop
/// of the flow returns to. Candidates are ordered by the length of the routes they take away. An
/// airport may stand apart from the rest of the drawing, with the nodes only it leads to, but its
/// cut must not leave any other node apart.
pub(crate) fn candidates(data: &LayoutData, plan: &Plan) -> Vec<String> {
    let hubs = open_hubs(data, plan);
    if hubs.is_empty() {
        return Vec::new();
    }
    let leaves = leaves(data);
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
    let parts = Parts::new(data);
    let index: HashMap<&str, usize> = data
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.as_str(), index))
        .collect();
    let mut found: Vec<(f64, usize, String)> = Vec::new();
    for hub in &hubs {
        let incoming: Vec<usize> = (0..data.edges.len())
            .filter(|&i| data.edges[i].end == *hub && cuttable(&data.edges[i], &leaves))
            .collect();
        let far = incoming
            .iter()
            .filter(|&&i| lengths[i] > FAR * median_route)
            .count();
        // Everyone flies forward to an airport: an edge that runs back into it is a loop of the
        // flow, and the node a step of it.
        if incoming
            .iter()
            .any(|&i| step(&data.edges[i]).is_some_and(|step| step <= 0.0))
        {
            continue;
        }
        // The layers of the sources: their places along the flow, a layer apart at least.
        let mut at: Vec<f64> = incoming
            .iter()
            .filter_map(|&i| places.get(data.edges[i].start.as_str()).copied())
            .collect();
        at.sort_by(f64::total_cmp);
        let spread = at
            .windows(2)
            .filter(|pair| pair[1] - pair[0] >= layer / 2.0)
            .count()
            + usize::from(!at.is_empty());
        if far < AIRPORT_FAR || spread < AIRPORT_LAYERS {
            continue;
        }
        // The cut may leave the airport apart, and nothing else: at most one part more, and then
        // the airport's, away from all its sources.
        let cuts: HashSet<usize> = incoming.iter().copied().collect();
        let roots = parts.roots(&cuts);
        let more = distinct(&roots) - distinct(&parts.roots(&HashSet::new()));
        let hub_root = index.get(hub.as_str()).map(|&i| roots[i]);
        let airport_apart = incoming.iter().all(|&i| {
            index
                .get(data.edges[i].start.as_str())
                .is_some_and(|&source| Some(roots[source]) != hub_root)
        });
        if more > 1 || (more == 1 && !airport_apart) {
            continue;
        }
        let weight: f64 = incoming.iter().map(|&i| lengths[i]).sum();
        found.push((weight, incoming[0], hub.clone()));
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, hub)| hub).collect()
}

/// The number of distinct values.
fn distinct(values: &[usize]) -> usize {
    values.iter().collect::<HashSet<_>>().len()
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

    /// The part of each node when the edges of `cuts` are left out, as one node of the part.
    fn roots(&self, cuts: &HashSet<usize>) -> Vec<usize> {
        let mut parent: Vec<usize> = (0..self.count).collect();
        fn root(parent: &mut [usize], mut node: usize) -> usize {
            while parent[node] != node {
                parent[node] = parent[parent[node]];
                node = parent[node];
            }
            node
        }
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
            }
        }
        (0..self.count)
            .map(|node| root(&mut parent, node))
            .collect()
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

/// How an edge is drawn where it reaches its target: the cut edges into one target that are drawn
/// alike share an entry marker, and the stub from an airport's entry marker takes their look.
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

/// What a cut edge arrives at: an airport by its index in the plan, or the entry marker of the
/// marked edges with one look and text.
#[derive(Debug, Clone, PartialEq)]
enum Arrival {
    Airport(usize),
    Marked(usize),
}

/// Replaces the edges the `plan` cuts by markers and the short edges to them, before the measure.
///
/// Every edge into an airport that can be cut is cut, and so is every marked edge. The cut edges
/// into an airport share one arrival; the marked edges into one target that are drawn alike share
/// one, with their text. An arrival read by letters gets an entry marker, with the text of its mark
/// or the next free letter; letters pass over the texts. An airport read by name gets no entry
/// marker: its exit markers show its name, and the airport a badge ([`BADGE_SHAPE`]). The cut edges
/// of one source to one arrival share an exit marker. A cut edge keeps its id, its label, its look
/// and its start on the edge to its exit marker, which ends without an arrowhead. The edge from an
/// entry marker takes the look and the arrowhead of the first cut edge into it, or a plain solid
/// arrow where the cut edges into an airport are drawn in more than one way.
pub(crate) fn cut(data: &mut LayoutData, plan: &Plan, svg_id: &str) {
    let leaves: HashSet<String> = leaves(data).into_iter().map(str::to_owned).collect();
    let leaf_refs: HashSet<&str> = leaves.iter().map(String::as_str).collect();
    // Each cut edge with its arrival, in the order of the edges.
    let mut cuts: Vec<(usize, Arrival)> = Vec::new();
    let mut marked_keys: Vec<(usize, String)> = Vec::new();
    for (index, edge) in data.edges.iter().enumerate() {
        if !cuttable(edge, &leaf_refs) {
            continue;
        }
        if let Some(airport) = plan.airports.iter().position(|(id, _)| *id == edge.end) {
            cuts.push((index, Arrival::Airport(airport)));
        } else if plan.edges.contains(&edge.id) {
            let text = edge.connector.clone().unwrap_or_default();
            let found = marked_keys.iter().position(|(first, other)| {
                *other == text && entry_key(&data.edges[*first]) == entry_key(edge)
            });
            let group = found.unwrap_or_else(|| {
                marked_keys.push((index, text));
                marked_keys.len() - 1
            });
            cuts.push((index, Arrival::Marked(group)));
        }
    }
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
    let node_of = |id: &str| data.nodes.iter().find(|node| node.id == id);
    let label_of = |id: &str| plain(node_of(id).map_or("", |node| node.label.as_str()), id);
    // The texts of the marks, which the letters pass over.
    let mut texts: HashSet<String> = marked_keys
        .iter()
        .map(|(_, text)| text.clone())
        .filter(|text| !text.is_empty())
        .collect();
    texts.extend(
        plan.airports
            .iter()
            .filter_map(|(_, reading)| match reading {
                Reading::Letter(text) if !text.is_empty() => Some(text.clone()),
                _ => None,
            }),
    );
    let mut next_letter = 0;
    let mut letter = || loop {
        let candidate = letters(next_letter);
        next_letter += 1;
        if !texts.contains(&candidate) {
            return candidate;
        }
    };

    // The arrivals, in the order of their first cut edge.
    let mut entries: Vec<Entry> = Vec::new();
    let mut exits: Vec<Exit> = Vec::new();
    let mut exit_of_cut: HashMap<usize, usize> = HashMap::with_capacity(cuts.len());
    for (index, arrival) in &cuts {
        let edge = &data.edges[*index];
        let entry = match entries.iter().position(|entry| entry.arrival == *arrival) {
            Some(entry) => entry,
            None => {
                let (text, name) = match arrival {
                    Arrival::Airport(airport) => match &plan.airports[*airport].1 {
                        Reading::Name => (short_name(&label_of(&edge.end)), true),
                        Reading::Letter(text) if !text.is_empty() => (text.clone(), false),
                        Reading::Letter(_) => (letter(), false),
                    },
                    Arrival::Marked(group) if !marked_keys[*group].1.is_empty() => {
                        (marked_keys[*group].1.clone(), false)
                    }
                    Arrival::Marked(_) => (letter(), false),
                };
                let id = if name {
                    fresh(format!("connector-badge-{}", id_part(&edge.end)))
                } else {
                    fresh(format!("connector-entry-{}", id_part(&text)))
                };
                entries.push(Entry {
                    id,
                    text,
                    name,
                    arrival: arrival.clone(),
                    first: *index,
                    alike: true,
                    target: edge.end.clone(),
                    sources: Vec::new(),
                });
                entries.len() - 1
            }
        };
        if entry_key(&data.edges[entries[entry].first]) != entry_key(edge) {
            entries[entry].alike = false;
        }
        if !entries[entry].sources.contains(&edge.start) {
            entries[entry].sources.push(edge.start.clone());
        }
        let exit = match exits
            .iter()
            .position(|exit| exit.entry == entry && exit.source == edge.start)
        {
            Some(exit) => exit,
            None => {
                let part = if entries[entry].name {
                    id_part(&edge.end)
                } else {
                    id_part(&entries[entry].text)
                };
                exits.push(Exit {
                    id: fresh(format!("connector-exit-{part}")),
                    source: edge.start.clone(),
                    entry,
                });
                exits.len() - 1
            }
        };
        exit_of_cut.insert(*index, exit);
    }

    let marker =
        |id: &str, text: &str, shape: &str, near: &str, link: Option<String>, title| Node {
            id: id.to_owned(),
            dom_id: id.to_owned(),
            label: text.to_owned(),
            parent_id: node_of(near).and_then(|node| node.parent_id.clone()),
            // A marker points along its stub, across the flow at its node.
            dir: Some(across(&dir_near(data, near)).to_owned()),
            css_classes: format!("connector {}", class_of(shape)),
            look: "neo".to_owned(),
            link,
            tooltip: Some(title),
            shape: shape.to_owned(),
            ..Node::default()
        };
    // An entry marker, or an airport's badge, before its target.
    let entry_nodes: Vec<Node> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let sources: Vec<String> = entry.sources.iter().map(|id| label_of(id)).collect();
            if entry.name {
                let mut badge = marker(
                    &entry.id,
                    BADGE_TEXT,
                    BADGE_SHAPE,
                    &entry.target,
                    None,
                    format!("{}: from {}", label_of(&entry.target), sources.join(", ")),
                );
                badge
                    .metadata
                    .insert(BADGE_HOST.to_owned(), Value::from(entry.target.as_str()));
                return badge;
            }
            // An entry marker links to the exit marker of its first cut edge.
            let partner = exits
                .iter()
                .find(|exit| exit.entry == index)
                .map_or("", |exit| exit.id.as_str());
            marker(
                &entry.id,
                &entry.text,
                ENTRY_SHAPE,
                &entry.target,
                Some(format!("#{svg_id}-{partner}")),
                format!("{}: from {}", entry.text, sources.join(", ")),
            )
        })
        .collect();
    let exit_nodes: Vec<Node> = exits
        .iter()
        .map(|exit| {
            let entry = &entries[exit.entry];
            let target = label_of(&entry.target);
            if entry.name {
                // A tag with the airport's name links to the airport.
                let dom_id = node_of(&entry.target).map_or("", |node| node.dom_id.as_str());
                let mut tag = marker(
                    &exit.id,
                    &entry.text,
                    EXIT_SHAPE,
                    &exit.source,
                    Some(format!("#{svg_id}-{dom_id}")),
                    format!("to {target}"),
                );
                tag.css_classes.push_str(" connector-name");
                return tag;
            }
            marker(
                &exit.id,
                &entry.text,
                EXIT_SHAPE,
                &exit.source,
                Some(format!("#{svg_id}-{}", entry.id)),
                format!("{}: to {target}", entry.text),
            )
        })
        .collect();

    // Each cut edge ends at its exit marker; the first edge into an entry marker is followed by the
    // edge from the entry marker.
    let mut entry_edges: Vec<Option<Edge>> = entries
        .iter()
        .map(|entry| {
            if entry.name {
                return None;
            }
            let first = &data.edges[entry.first];
            let edge = Edge {
                id: fresh(format!("{}-entry", first.id)),
                is_user_defined_id: false,
                start: entry.id.clone(),
                label: String::new(),
                arrow_type_start: "none".to_owned(),
                ..first.clone()
            };
            Some(if entry.alike { edge } else { plain_edge(edge) })
        })
        .collect();
    let cut_set: HashSet<usize> = cuts.iter().map(|(index, _)| *index).collect();
    let mut edges = Vec::with_capacity(data.edges.len() + entries.len());
    for (index, mut edge) in std::mem::take(&mut data.edges).into_iter().enumerate() {
        if !cut_set.contains(&index) {
            edges.push(edge);
            continue;
        }
        let exit = &exits[exit_of_cut[&index]];
        edge.end.clone_from(&exit.id);
        edge.arrow_type_end = "none".to_owned();
        edges.push(edge);
        if let Some(entry_edge) = entry_edges[exit.entry].take() {
            edges.push(entry_edge);
        }
    }
    data.edges = edges;

    // An exit marker follows its source in the order of the nodes, an entry marker comes before its
    // target and a badge after its airport.
    let airports: HashSet<&str> = entries
        .iter()
        .filter(|entry| entry.name)
        .map(|entry| entry.target.as_str())
        .collect();
    let mut nodes = Vec::with_capacity(data.nodes.len() + exit_nodes.len() + entry_nodes.len());
    for mut node in std::mem::take(&mut data.nodes) {
        let id = node.id.clone();
        let (badges, markers): (Vec<_>, Vec<_>) = entries
            .iter()
            .zip(&entry_nodes)
            .filter(|(entry, _)| entry.target == id)
            .partition(|(entry, _)| entry.name);
        nodes.extend(markers.into_iter().map(|(_, marker)| marker.clone()));
        if airports.contains(id.as_str()) {
            node.css_classes.push_str(" connector-airport");
        }
        nodes.push(node);
        // A badge is drawn over its airport.
        nodes.extend(badges.into_iter().map(|(_, marker)| marker.clone()));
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

/// An edge drawn as a plain solid arrow, its styles and classes left out.
fn plain_edge(edge: Edge) -> Edge {
    Edge {
        edge_type: "arrow_point".to_owned(),
        thickness: "normal".to_owned(),
        pattern: "normal".to_owned(),
        arrow_type_end: "arrow_point".to_owned(),
        css_compiled_styles: Vec::new(),
        label_style: Vec::new(),
        style: Vec::new(),
        animate: None,
        animation: None,
        ..edge
    }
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

/// An arrival while the cut is planned: an entry marker, or an airport read by name.
struct Entry {
    /// The id of its entry marker, or of the airport's badge.
    id: String,
    /// The text its markers show: a letter, or the airport's name.
    text: String,
    /// Whether it is an airport read by name.
    name: bool,
    arrival: Arrival,
    /// The index of the first cut edge into it.
    first: usize,
    /// Whether every cut edge into it is drawn like the first one.
    alike: bool,
    /// The node it leads into.
    target: String,
    /// The sources of its cut edges, in order.
    sources: Vec<String>,
}

/// An exit marker while the cut is planned.
struct Exit {
    id: String,
    source: String,
    /// The index of its arrival.
    entry: usize,
}

/// The class of a marker's shape.
fn class_of(shape: &str) -> &'static str {
    match shape {
        EXIT_SHAPE => "connector-exit",
        BADGE_SHAPE => "connector-badge",
        _ => "connector-entry",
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

/// An airport's name as its tags show it: `→` and the name, cut to [`NAME_CHARS`] characters with
/// `…` at the end.
fn short_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= NAME_CHARS {
        return format!("→ {name}");
    }
    let kept: String = chars[..NAME_CHARS - 1].iter().collect();
    format!("→ {}…", kept.trim_end())
}

/// The room between the drawing and an airport that stands apart from it.
pub(crate) const APART_GAP: f64 = 40.0;

/// Moves the airports that the cut leaves apart from the rest of the drawing, each with the part
/// of the drawing only it leads to, to a place of their own in ELK's result `graph`, before the
/// markers go back: at the start of the flow, on the side that the exit markers point to. That is
/// the top right corner of the drawing in a flow from top to bottom and the bottom left corner in a
/// flow from left to right, inside the drawing where the corner is free, else beyond its side;
/// several stand one after the other along the flow. A part is the airport with what only it leads
/// to, its subgraphs included; an airport in a subgraph moves with the subgraph's part.
pub(crate) fn place_apart(graph: &mut JsonNode, data: &LayoutData, airports: &[String]) {
    let parts = Parts::new(data);
    let roots = parts.roots(&HashSet::new());
    let index: HashMap<&str, usize> = data
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.as_str(), index))
        .collect();
    // The biggest part is the drawing; each other part with an airport stands apart.
    let mut sizes: HashMap<usize, usize> = HashMap::new();
    for root in &roots {
        *sizes.entry(*root).or_default() += 1;
    }
    let Some(main) = sizes
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(root, _)| *root)
    else {
        return;
    };
    let mut apart: Vec<usize> = Vec::new();
    for airport in airports {
        let Some(&at) = index.get(airport.as_str()) else {
            continue;
        };
        if roots[at] != main && !apart.contains(&roots[at]) {
            apart.push(roots[at]);
        }
    }
    if apart.is_empty() {
        return;
    }
    let part_of: HashMap<&str, usize> = data
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(node, data_node)| {
            let part = apart.iter().position(|root| *root == roots[node])?;
            Some((data_node.id.as_str(), part))
        })
        .collect();
    let parent: HashMap<&str, &str> = data
        .nodes
        .iter()
        .filter_map(|node| Some((node.id.as_str(), node.parent_id.as_deref()?)))
        .collect();
    let ancestors = |id: &str| {
        let mut chain = Vec::new();
        let mut at = parent.get(id).copied();
        while let Some(up) = at {
            if chain.contains(&up) || chain.len() > parent.len() {
                break;
            }
            chain.push(up);
            at = parent.get(up).copied();
        }
        chain
    };
    // An edge's points count from its ends' nearest common subgraph, or from the drawing's corner.
    let common = |edge: &JsonEdge| -> Option<String> {
        let source = edge.sources.first()?;
        let target = edge.targets.first()?;
        let up = ancestors(source);
        ancestors(target)
            .into_iter()
            .find(|group| up.contains(group))
            .map(str::to_owned)
    };
    let mut absolute: HashMap<String, (BBox, String)> = HashMap::new();
    absolute_boxes(graph, Point::default(), &mut absolute);
    let origin_of = |group: Option<&String>| {
        group
            .and_then(|group| absolute.get(group))
            .map_or_else(Point::default, |(bbox, _)| Point::new(bbox.x, bbox.y))
    };
    // What stays, as boxes and routes, and the box of each part.
    let mut obstacles: Vec<BBox> = Vec::new();
    let mut boxes: Vec<Option<BBox>> = vec![None; apart.len()];
    let mut add = |bbox: BBox, owner: Option<usize>| match owner {
        Some(part) => {
            let slot = &mut boxes[part];
            *slot = Some(slot.map_or(bbox, |other| other.union(bbox)));
        }
        None => obstacles.push(bbox),
    };
    let mut nodes: Vec<(&JsonNode, Point)> = Vec::new();
    let mut stack: Vec<(&JsonNode, Point)> = vec![(&*graph, Point::default())];
    while let Some((node, origin)) = stack.pop() {
        for child in &node.children {
            let at = Point::new(
                origin.x + child.x.unwrap_or(0.0),
                origin.y + child.y.unwrap_or(0.0),
            );
            nodes.push((child, at));
            stack.push((child, at));
        }
    }
    for (child, at) in &nodes {
        let owner = part_of.get(child.id.as_str()).copied();
        add(
            BBox::new(
                at.x,
                at.y,
                child.width.unwrap_or(0.0),
                child.height.unwrap_or(0.0),
            ),
            owner,
        );
        for label in &child.labels {
            add(
                BBox::new(
                    at.x + label.x.unwrap_or(0.0),
                    at.y + label.y.unwrap_or(0.0),
                    label.width.unwrap_or(0.0),
                    label.height.unwrap_or(0.0),
                ),
                owner,
            );
        }
    }
    let edges: Vec<&JsonEdge> = std::iter::once(&*graph)
        .chain(nodes.iter().map(|(node, _)| *node))
        .flat_map(|node| &node.edges)
        .collect();
    for edge in &edges {
        let owner = edge
            .sources
            .first()
            .and_then(|end| part_of.get(end.as_str()).copied());
        let origin = origin_of(common(edge).as_ref());
        for section in &edge.sections {
            let points: Vec<&JsonPoint> = section
                .start_point
                .iter()
                .chain(&section.bend_points)
                .chain(section.end_point.iter())
                .collect();
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                add(
                    BBox::new(
                        origin.x + a.x.min(b.x),
                        origin.y + a.y.min(b.y),
                        (a.x - b.x).abs(),
                        (a.y - b.y).abs(),
                    ),
                    owner,
                );
            }
        }
    }
    let Some(rest) = obstacles.iter().copied().reduce(BBox::union) else {
        return;
    };
    // Each part's shift: inside the drawing's corner where it is free, else beyond the drawing.
    let vertical = vertical(&data.direction);
    let mut along = if vertical { rest.y } else { rest.x };
    let mut inside = true;
    let mut shifts: Vec<Point> = vec![Point::default(); apart.len()];
    for (part, bbox) in boxes.iter().enumerate() {
        let Some(bbox) = bbox else {
            continue;
        };
        let corner = |inside: bool, along: f64| {
            if vertical {
                let x = if inside {
                    rest.right() - bbox.width
                } else {
                    rest.right() + APART_GAP
                };
                Point::new(x, along)
            } else {
                let y = if inside {
                    rest.bottom() - bbox.height
                } else {
                    rest.bottom() + APART_GAP
                };
                Point::new(along, y)
            }
        };
        let free = |at: Point| {
            let room = grown(
                BBox::new(at.x, at.y, bbox.width, bbox.height),
                APART_GAP / 2.0,
            );
            !obstacles.iter().any(|other| overlaps(room, *other))
        };
        if inside && !free(corner(true, along)) {
            inside = false;
            along = if vertical { rest.y } else { rest.x };
        }
        let at = corner(inside, along);
        obstacles.push(BBox::new(at.x, at.y, bbox.width, bbox.height));
        shifts[part] = Point::new(at.x - bbox.x, at.y - bbox.y);
        along += if vertical { bbox.height } else { bbox.width } + APART_GAP;
    }
    let shifted: Vec<(String, Point)> = edges
        .iter()
        .filter(|edge| common(edge).is_none())
        .filter_map(|edge| {
            let part = edge
                .sources
                .first()
                .and_then(|end| part_of.get(end.as_str()))?;
            Some((edge.id.clone(), shifts[*part]))
        })
        .collect();
    // The top-level nodes of a part move, and with them what they hold; so do the edges whose
    // points count from the drawing's corner.
    for child in &mut graph.children {
        if let Some(&part) = part_of.get(child.id.as_str()) {
            child.x = Some(child.x.unwrap_or(0.0) + shifts[part].x);
            child.y = Some(child.y.unwrap_or(0.0) + shifts[part].y);
        }
    }
    for edge in graph.edges.iter_mut() {
        let Some((_, shift)) = shifted.iter().find(|(id, _)| *id == edge.id) else {
            continue;
        };
        let (dx, dy) = (shift.x, shift.y);
        let move_point = |point: &mut JsonPoint| {
            point.x += dx;
            point.y += dy;
        };
        for section in &mut edge.sections {
            section.start_point.iter_mut().for_each(move_point);
            section.end_point.iter_mut().for_each(move_point);
            section.bend_points.iter_mut().for_each(move_point);
        }
        edge.junction_points
            .iter_mut()
            .flatten()
            .for_each(move_point);
        for label in &mut edge.labels {
            label.x = label.x.map(|x| x + dx);
            label.y = label.y.map(|y| y + dy);
        }
    }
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
        let is_marker = |node: &Node| {
            node.shape == EXIT_SHAPE || node.shape == ENTRY_SHAPE || node.shape == BADGE_SHAPE
        };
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
                let badge = node.shape == BADGE_SHAPE;
                let host = if badge {
                    node.metadata
                        .get(BADGE_HOST)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                } else {
                    data.edges.iter().find_map(|edge| {
                        if after && edge.end == node.id {
                            Some(edge.start.clone())
                        } else if !after && edge.start == node.id {
                            Some(edge.end.clone())
                        } else {
                            None
                        }
                    })
                };
                host.map(|host| Placed {
                    index,
                    node: node.clone(),
                    vertical: vertical(&dir_near(data, &host)),
                    host,
                    after,
                    line: 0.0,
                    stub: if badge { -BADGE_INSET } else { STUB },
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
                let stub = if marker.node.shape == BADGE_SHAPE {
                    -BADGE_INSET
                } else {
                    STUB.max(label_out + 2.0 * LABEL_GAP)
                };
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

    /// A plan that cuts the edges with the `ids`.
    fn edge_plan(ids: &[String]) -> Plan {
        Plan {
            edges: ids.to_vec(),
            airports: Vec::new(),
        }
    }

    /// A plan with one airport.
    fn airport_plan(id: &str, reading: Reading) -> Plan {
        Plan::default().with_airport(id, reading)
    }

    /// A chain of 24 with a sink `S` beside its end that the steps `sources` also lead to.
    fn with_sink(sources: &[&str]) -> LayoutData {
        let mut data = chain(24);
        data.nodes.push(Node {
            x: Some(300.0),
            ..node("S", 2300.0)
        });
        for source in sources {
            add(&mut data, source, "S");
        }
        data
    }

    #[test]
    fn a_small_diagram_has_no_open_hub() {
        let mut data = chain(10);
        data.nodes.push(node("S", 1000.0));
        for source in ["N1", "N3", "N5", "N7"] {
            add(&mut data, source, "S");
        }
        assert!(open_hubs(&data, &Plan::default()).is_empty());
        assert!(candidates(&data, &Plan::default()).is_empty());
    }

    #[test]
    fn a_shared_side_trip_target_is_an_airport_and_a_join_is_not() {
        // Steps from all over the chain also visit the sink.
        let data = with_sink(&["N1", "N4", "N8", "N12"]);
        assert_eq!(open_hubs(&data, &Plan::default()), vec!["S".to_owned()]);
        assert_eq!(candidates(&data, &Plan::default()), vec!["S".to_owned()]);
        // A join where the flow ends: the sources go nowhere else.
        let mut data = chain(24);
        data.nodes.push(Node {
            x: Some(300.0),
            ..node("S", 2300.0)
        });
        for source in ["A", "B", "C", "D"] {
            data.nodes.push(Node {
                x: Some(300.0),
                ..node(source, 400.0)
            });
            add(&mut data, source, "S");
        }
        assert!(open_hubs(&data, &Plan::default()).is_empty());
        // More edges in than an automatic airport takes.
        let sources: Vec<String> = (1..=17).map(|i| format!("N{i}")).collect();
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        assert!(open_hubs(&with_sink(&sources), &Plan::default()).is_empty());
    }

    #[test]
    fn an_airport_needs_far_routes_from_layers_apart_and_no_loop_back() {
        // Sources right above the sink: no far route.
        let data = with_sink(&["N20", "N21", "N22", "N23"]);
        assert_eq!(open_hubs(&data, &Plan::default()), vec!["S".to_owned()]);
        assert!(candidates(&data, &Plan::default()).is_empty());
        // An edge that runs back into it.
        let mut data = with_sink(&["N1", "N4", "N8", "N12"]);
        data.nodes.push(node("Z", 2500.0));
        add(&mut data, "N23", "Z");
        add(&mut data, "Z", "S");
        assert!(candidates(&data, &Plan::default()).is_empty());
    }

    #[test]
    fn marked_nodes_are_left_to_the_author() {
        let mut data = with_sink(&["N1", "N4", "N8", "N12"]);
        data.nodes.last_mut().unwrap().connector = Some(NodeConnector::Flag(false));
        assert!(open_hubs(&data, &Plan::default()).is_empty());
        let data = with_sink(&["N1", "N4", "N8", "N12"]);
        assert!(candidates(&data, &airport_plan("S", Reading::Name)).is_empty());
    }

    #[test]
    fn an_airport_may_stand_apart_but_must_not_leave_a_source_apart() {
        // A source that only flies to the sink would stand alone.
        let mut data = with_sink(&["N1", "N4", "N8", "N12"]);
        data.nodes.push(Node {
            x: Some(600.0),
            ..node("Lone", 100.0)
        });
        data.nodes.push(Node {
            x: Some(600.0),
            ..node("Mate", 200.0)
        });
        add(&mut data, "Lone", "S");
        add(&mut data, "Lone", "Mate");
        assert!(candidates(&data, &Plan::default()).is_empty());
    }

    #[test]
    fn a_diagram_without_routes_or_places_has_no_candidates() {
        let mut data = with_sink(&["N1", "N4", "N8", "N12"]);
        for edge in &mut data.edges {
            edge.points.clear();
        }
        assert!(candidates(&data, &Plan::default()).is_empty());
        let mut data = with_sink(&["N1", "N4", "N8", "N12"]);
        for node in &mut data.nodes {
            node.x = None;
        }
        assert!(candidates(&data, &Plan::default()).is_empty());
    }

    #[test]
    fn marks_read_as_airports_and_edges() {
        let mut data = chain(4);
        add(&mut data, "N3", "N0");
        add(&mut data, "N2", "N2");
        add(&mut data, "N1", "N3");
        for edge in &mut data.edges[3..] {
            edge.connector = Some(String::new());
        }
        data.nodes[3].connector = Some(NodeConnector::Text("letter".to_owned()));
        data.nodes[2].connector = Some(NodeConnector::Flag(false));
        data.nodes[1].connector = Some(NodeConnector::Text("Q".to_owned()));
        data.nodes.push(Node {
            is_group: true,
            connector: Some(NodeConnector::Flag(true)),
            ..node("G", 0.0)
        });
        // The marked edge into the airport `N3` is the airport's.
        assert_eq!(
            marked(&data),
            Plan {
                edges: vec!["L_N3_N0_0".to_owned()],
                airports: vec![
                    ("N1".to_owned(), Reading::Letter("Q".to_owned())),
                    ("N3".to_owned(), Reading::Letter(String::new())),
                ],
            }
        );
        assert_eq!(
            Reading::of(&NodeConnector::Flag(true)),
            Some(DEFAULT_READING)
        );
        assert_eq!(
            Reading::of(&NodeConnector::Text("name".to_owned())),
            Some(Reading::Name)
        );
    }

    #[test]
    fn every_edge_into_an_airport_is_cut_and_shares_one_entry() {
        let mut data = chain(6);
        let a = add(&mut data, "N5", "N0");
        let b = add(&mut data, "N4", "N0");
        data.edges.last_mut().unwrap().thickness = "dotted".to_owned();
        let mut hidden = edge(&data, "N3", "N0");
        hidden.id = "hidden".to_owned();
        hidden.thickness = "invisible".to_owned();
        data.edges.push(hidden);
        add(&mut data, "N0", "N0");
        cut(
            &mut data,
            &airport_plan("N0", Reading::Letter(String::new())),
            "svg",
        );
        let entries: Vec<&Node> = data
            .nodes
            .iter()
            .filter(|n| n.shape == ENTRY_SHAPE)
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].tooltip.as_deref(),
            Some("A: from Step N5, Step N4")
        );
        // The edge out of the airport, its self-loop and the hidden edge stay.
        for kept in ["L_N0_N1_0", "L_N0_N0_0", "hidden"] {
            let edge = data.edges.iter().find(|e| e.id == kept).unwrap();
            assert!(!edge.end.starts_with("connector"), "{kept}");
        }
        for cut in [&a, &b] {
            let edge = data.edges.iter().find(|e| e.id == *cut).unwrap();
            assert!(edge.end.starts_with("connector-exit-A"), "{cut}");
        }
        // The stub from the entry marker is a plain arrow, as the cut edges differ in look.
        let from = data
            .edges
            .iter()
            .find(|e| e.start == entries[0].id)
            .unwrap();
        assert_eq!(
            (from.thickness.as_str(), from.end.as_str()),
            ("normal", "N0")
        );
    }

    #[test]
    fn an_airport_read_by_name_gets_a_badge_and_tags_with_its_name() {
        let mut data = chain(6);
        data.nodes[0].label = "A very long airport name".to_owned();
        add(&mut data, "N5", "N0");
        add(&mut data, "N4", "N0");
        cut(&mut data, &airport_plan("N0", Reading::Name), "svg");
        assert!(data.nodes.iter().all(|n| n.shape != ENTRY_SHAPE));
        let tags: Vec<&Node> = data
            .nodes
            .iter()
            .filter(|n| n.shape == EXIT_SHAPE)
            .collect();
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].label, "→ A very long air…");
        assert_eq!(tags[0].link.as_deref(), Some("#svg-flowchart-N0-0"));
        assert_eq!(
            tags[0].tooltip.as_deref(),
            Some("to A very long airport name")
        );
        assert!(tags[0].css_classes.contains("connector-name"));
        let at = |id: &str| data.nodes.iter().position(|n| n.id == id).unwrap();
        let badge = data.nodes.iter().find(|n| n.shape == BADGE_SHAPE).unwrap();
        assert_eq!(badge.label, BADGE_TEXT);
        assert_eq!(at(&badge.id), at("N0") + 1);
        assert!(
            data.nodes[at("N0")]
                .css_classes
                .contains("connector-airport")
        );
        // The badge stands on the airport's side before it, and leaves the other sides free.
        let markers = Markers::take_out(&mut data);
        let reserved = markers.reserved();
        assert!(
            reserved
                .iter()
                .any(|r| r.id == "N0" && r.before && !r.after)
        );
        assert_eq!(short_name("Short"), "→ Short");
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
        cut(&mut data, &edge_plan(std::slice::from_ref(&back)), "svg");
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
        cut(&mut data, &edge_plan(&[a, b, c, "twin".to_owned()]), "svg");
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
        let first = add(&mut data, "N5", "N0");
        let marked = add(&mut data, "N4", "N1");
        let texted = add(&mut data, "N3", "N2");
        data.edges[6].connector = Some(String::new());
        data.edges[7].connector = Some("A".to_owned());
        cut(&mut data, &edge_plan(&[first, marked, texted]), "svg");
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
        // The text takes `A`; the others take the free letters in the order of the edges.
        assert_eq!(letter_of("N2"), "A");
        assert_eq!(letter_of("N0"), "B");
        assert_eq!(letter_of("N1"), "C");
    }

    #[test]
    fn cutting_nothing_changes_nothing() {
        let mut data = chain(4);
        cut(&mut data, &edge_plan(&["no-such-edge".to_owned()]), "svg");
        assert_eq!(data.nodes.len(), 4);
        assert_eq!(data.edges.len(), 3);
        assert!(Markers::take_out(&mut data).reserved().is_empty());
    }

    #[test]
    fn markers_leave_the_layout_and_keep_their_room_beside_their_nodes() {
        let mut data = chain(4);
        let back = add(&mut data, "N3", "N0");
        cut(&mut data, &edge_plan(std::slice::from_ref(&back)), "svg");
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
        cut(&mut data, &edge_plan(&[back]), "svg");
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
        cut(&mut data, &edge_plan(&[back]), "svg");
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
    fn a_node_with_an_exit_and_an_entry_reserves_both_sides() {
        let mut data = chain(4);
        let back = add(&mut data, "N3", "N0");
        let ahead = add(&mut data, "N0", "N3");
        cut(&mut data, &edge_plan(&[back, ahead]), "svg");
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
        cut(&mut data, &edge_plan(&[back, "twin".to_owned()]), "svg");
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
