//! The width classes of the default rendering, and the boxes that stand in one line
//! (`docs/decisions/0023-the-default-rendering.md`, `docs/diagrams/flowchart.md#default-look`).
//!
//! A box is as wide as its label and its padding need, so three labels of nearly the same length
//! give three boxes a few units apart, which reads as untidy. The default rounds the width of a
//! flowchart's box and terminal and of a plain state up to a step of [`STEP`] above the type's
//! least width, and gives the boxes that stand in one line the same size:
//!
//! - **A chain stands in one line along the flow**: in a layout from top to bottom its boxes
//!   stand under one another and take one width, from left to right they stand side by side and
//!   take one height. Two nodes are a link of a chain when the edge between them is the only one
//!   out of the first and the only one into the second.
//! - **Siblings stand in one rank across the flow**: the targets of one node's edges, and the
//!   sources of the edges into one node. From top to bottom they take one height, so that their
//!   tops and bottoms line up; from left to right they take one width.
//!
//! An edge that skips ahead, whose target another edge of its source reaches by a longer way
//! (a shortcut such as `A --> C` beside `A --> B --> C`), takes the long way around the chain
//! and does not count. An edge against the flow, which closes a cycle, does not count either.
//!
//! Only boxes of one kind share a size: process boxes, terminals and states each among
//! themselves. A box more than [`OUTLIER`] times as large as the median of its line keeps its
//! own size and does not widen the others.
//!
//! The rule is decided from the graph before the layout, so the layout engines lay out the final
//! sizes once; they stay unchanged (`docs/decisions/0012-layout-engines-ported-exactly.md`).

use std::collections::HashMap;

use super::data::{Edge, FlowchartStyle, LayoutData, Node};
use super::pipeline::node_dir;
use crate::state::notes::is_connector;
use crate::style::Roles;

/// The step of the width classes.
pub const STEP: f64 = 24.0;

/// The least width of a flowchart's process box (64 for the label and 20 at each side), where
/// the classes of the flowchart's boxes and terminals start.
pub const FLOWCHART_BASE: f64 = 104.0;

/// The least width of a plain state, where the classes of the states start.
pub const STATE_BASE: f64 = 136.0;

/// A box larger than this many times the median of its line keeps its own size.
pub const OUTLIER: f64 = 1.5;

/// The largest graph, in nodes and edges, whose lines are found; a larger one keeps the classes
/// alone.
const LINE_LIMIT: usize = 2_048;

/// The kinds of box that take a class and share a size with the others of their kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    /// A flowchart's process box.
    Process,
    /// A flowchart's stadium, a start or a terminal.
    Terminal,
    /// A state diagram's plain state.
    State,
}

impl Kind {
    /// The kind of a node, if it takes a class.
    fn of(node: &Node, roles: Roles) -> Option<Self> {
        if node.is_group {
            return None;
        }
        match node.flowchart_style {
            FlowchartStyle::Process => return Some(Self::Process),
            FlowchartStyle::Start | FlowchartStyle::Terminal => return Some(Self::Terminal),
            FlowchartStyle::Decision | FlowchartStyle::Other | FlowchartStyle::Standard => {}
        }
        (roles == Roles::State
            && node.shape == "rect"
            && node.node_type.is_none()
            && super::shapes::is_process_rect(node))
        .then_some(Self::State)
    }

    /// Where the classes of the kind start.
    fn base(self) -> f64 {
        match self {
            Self::Process | Self::Terminal => FLOWCHART_BASE,
            Self::State => STATE_BASE,
        }
    }
}

/// The width of a box of `width` rounded up to its class: `base`, or above it the next step of
/// [`STEP`] from `base`. A box narrower than `base` keeps its width.
#[must_use]
pub fn class_width(width: f64, base: f64) -> f64 {
    if width <= base {
        return width;
    }
    // A width a rounding error above a step stays on it.
    let steps = ((width - base) / STEP - 1e-6).ceil();
    base + steps * STEP
}

/// The size each node takes at least by its class and its lines, where that is more than its own
/// measured size: `None` for a node that keeps its size. The nodes' `width` and `height` are their
/// measured sizes.
///
/// The widths are decided first. A node that grows wider can then have its label wrapped again
/// to its new width: `rewrap` gets the node and its width and gives its new height and number of
/// lines, where the label takes fewer lines there. The heights are shared after that, so a box
/// whose label no longer wraps stands as high as the others of its line. Each step runs once.
///
/// `lines` gives the number of lines of each node's label as measured. A box whose label takes
/// more lines than the label of every other box of its kind in one of its lines takes the next
/// wider class where its label then takes as many lines as the most of theirs, up to [`OUTLIER`]
/// times the median width of that line (`unwrap_in_line`).
///
/// The label of twins that would stand past the sides of their nodes is wrapped narrower where
/// that keeps it within them (`fit_twin_labels`): `wrap_label` gets the edge and the width to
/// wrap its text at and gives the label's size as the layout is given it and its number of lines.
#[must_use]
pub fn floors(
    data: &LayoutData,
    roles: Roles,
    lines: &[usize],
    rewrap: &mut dyn FnMut(usize, f64) -> Option<(f64, usize)>,
    wrap_label: &mut dyn FnMut(usize, f64) -> Option<(f64, f64, usize)>,
) -> Sizes {
    let kinds: Vec<Option<Kind>> = data
        .nodes
        .iter()
        .map(|node| Kind::of(node, roles))
        .collect();
    if kinds.iter().all(Option::is_none) {
        let mut floors = vec![None; data.nodes.len()];
        if data.diagram_type == super::markers::ER
            && data.nodes.len() + data.edges.len() <= LINE_LIMIT
        {
            // Give neighboring tables a common top and bottom before routing. Leave
            // bare names and cards more than one row shorter at their own height.
            for (members, width) in Lines::of(data).groups() {
                if width {
                    continue;
                }
                let height = members
                    .iter()
                    .filter_map(|&i| data.nodes[i].height)
                    .fold(0.0_f64, f64::max);
                for i in members {
                    let node = &data.nodes[i];
                    let gap = height - node.height.unwrap_or_default();
                    if gap > 0.0
                        && gap <= 32.0
                        && node
                            .entity
                            .as_ref()
                            .is_some_and(|e| !e.attributes.is_empty())
                    {
                        floors[i] = Some((node.width.unwrap_or_default(), height));
                    }
                }
            }
        }
        return Sizes {
            floors,
            ..Sizes::default()
        };
    }
    let mut measured: Vec<(f64, f64)> = data
        .nodes
        .iter()
        .map(|node| (node.width.unwrap_or(0.0), node.height.unwrap_or(0.0)))
        .collect();
    let mut graph = (data.nodes.len() + data.edges.len() <= LINE_LIMIT).then(|| Lines::of(data));
    let mut sizes = measured.clone();
    // Two nodes joined by twins take the room their edges need to run straight beside each other:
    // across the flow, a width or, from left to right, a height.
    let mut tall = vec![0.0_f64; sizes.len()];
    let mut label_wraps = Vec::new();
    if let Some(lines) = &graph {
        for twin in &lines.twins {
            let (a, b) = twin.ends;
            let (Some(kind), Some(_)) = (kinds[a], kinds[b]) else {
                continue;
            };
            let lengths: Vec<f64> = twin
                .labels
                .iter()
                .map(|&edge| label_length(&data.edges[edge], twin.across))
                .collect();
            let (mut need, _) = twin_room(&lengths);
            if !twin.across {
                let own = class_width(measured[a].0.max(measured[b].0), kind.base());
                if let Some((width, wraps)) =
                    fit_twin_labels(twin, &lengths, own, kind.base(), wrap_label)
                {
                    need = width;
                    label_wraps.extend(wraps);
                }
            }
            for node in [a, b] {
                if twin.across {
                    tall[node] = tall[node].max(need);
                } else {
                    sizes[node].0 = sizes[node].0.max(need);
                }
            }
        }
    }
    for (size, kind) in sizes.iter_mut().zip(&kinds) {
        if let Some(kind) = kind {
            size.0 = class_width(size.0, kind.base());
        }
    }
    let side_order = graph
        .as_mut()
        .map(|lines| std::mem::take(&mut lines.moves))
        .unwrap_or_default();
    let groups = graph.map(Lines::groups).unwrap_or_default();
    for (members, _) in &groups {
        unwrap_in_line(members, &kinds, lines, &mut sizes, rewrap);
    }
    for (members, _) in groups.iter().filter(|(_, width)| *width) {
        share(members, true, &kinds, &mut sizes);
    }
    for (index, kind) in kinds.iter().enumerate() {
        if kind.is_some()
            && sizes[index].0 > measured[index].0
            && let Some((height, _)) = rewrap(index, sizes[index].0)
        {
            measured[index].1 = height;
        }
        sizes[index].1 = measured[index].1.max(tall[index]);
    }
    for (members, _) in groups.iter().filter(|(_, width)| !*width) {
        share(members, false, &kinds, &mut sizes);
    }
    let floors = sizes
        .iter()
        .zip(&measured)
        .zip(&kinds)
        .map(|((&size, &own), kind)| {
            (kind.is_some() && (size.0 > own.0 || size.1 > own.1))
                .then(|| (size.0.max(own.0), size.1.max(own.1)))
        })
        .collect();
    Sizes {
        floors,
        side_order,
        label_wraps,
    }
}

/// What [`floors`] decides before the layout.
#[derive(Debug, Default)]
pub struct Sizes {
    /// The size each node takes at least, where that is more than its own.
    pub floors: Vec<Option<(f64, f64)>>,
    /// The edges given to ELK before another one, so that the edges off a chain's axis share both
    /// sides of it: the edge's id, and the id of the edge it goes before.
    pub side_order: Vec<(String, String)>,
    /// The labels of twins wrapped narrower: the edge's index and the width its text wraps at.
    pub label_wraps: Vec<(usize, f64)>,
}

/// Widens a box of one line whose label takes more lines than the label of every other box of its
/// kind there, such as a label that wraps at the default wrapping width beside labels that do not:
/// it takes the next wider class where its label then takes as many lines as the most of theirs,
/// trying class after class up to [`OUTLIER`] times the median width of its kind in the line, so
/// that it does not become an outlier of the line. `rewrap` gives the number of lines at a width.
fn unwrap_in_line(
    members: &[usize],
    kinds: &[Option<Kind>],
    lines: &[usize],
    sizes: &mut [(f64, f64)],
    rewrap: &mut dyn FnMut(usize, f64) -> Option<(f64, usize)>,
) {
    let mut by_kind: HashMap<Kind, Vec<usize>> = HashMap::new();
    for &member in members {
        if let Some(kind) = kinds[member] {
            by_kind.entry(kind).or_default().push(member);
        }
    }
    let count = |node: usize| lines.get(node).copied().unwrap_or_default();
    for (kind, members) in by_kind {
        if members.len() < 2 {
            continue;
        }
        // The box whose label takes the most lines, and the most lines of the others.
        let most = members.iter().copied().fold(members[0], |most, member| {
            if count(member) > count(most) {
                member
            } else {
                most
            }
        });
        let others = members
            .iter()
            .filter(|&&member| member != most)
            .map(|&member| count(member))
            .max()
            .unwrap_or_default();
        if count(most) <= others {
            continue;
        }
        let limit = OUTLIER * median(members.iter().map(|&member| sizes[member].0));
        let mut width = if sizes[most].0 < kind.base() {
            kind.base()
        } else {
            sizes[most].0 + STEP
        };
        while width <= limit {
            if rewrap(most, width).is_some_and(|(_, taken)| taken <= others) {
                sizes[most].0 = width;
                break;
            }
            width += STEP;
        }
    }
}

/// The median of two values or more.
fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

/// Gives the members of one line of each kind the size of the largest of them along `width`
/// (or the height), leaving out a member more than [`OUTLIER`] times the median.
fn share(members: &[usize], width: bool, kinds: &[Option<Kind>], sizes: &mut [(f64, f64)]) {
    let mut by_kind: HashMap<Kind, Vec<usize>> = HashMap::new();
    for &member in members {
        if let Some(kind) = kinds[member] {
            by_kind.entry(kind).or_default().push(member);
        }
    }
    let dimension = |size: &(f64, f64)| if width { size.0 } else { size.1 };
    for (_, members) in by_kind {
        if members.len() < 2 {
            continue;
        }
        let values = || members.iter().map(|&m| dimension(&sizes[m]));
        let limit = OUTLIER * median(values());
        let largest = values()
            .filter(|value| *value <= limit)
            .fold(0.0_f64, f64::max);
        for &member in &members {
            let size = &mut sizes[member];
            let value = if width { &mut size.0 } else { &mut size.1 };
            if *value <= limit {
                *value = value.max(largest);
            }
        }
    }
}

/// The chains and the ranks of siblings of a graph.
struct Lines {
    /// The chains: each node's set, by union and find.
    chains: Sets,
    /// The ranks of siblings.
    ranks: Sets,
    /// Whether the flow of each node runs from left to right or back.
    across: Vec<bool>,
    /// The pairs of nodes joined by twins.
    twins: Vec<Twin>,
    /// The edges that leave the axis on the other side from the edges that run back
    /// ([`side_moves`]).
    moves: Vec<(String, String)>,
}

impl Lines {
    /// Finds the lines of a graph.
    fn of(data: &LayoutData) -> Self {
        let count = data.nodes.len();
        let by_id: HashMap<&str, &Node> = data
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();
        let index: HashMap<&str, usize> = data
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.is_group)
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        // `node_dir` gives a node without a parent no direction; the diagram's is meant here.
        let across: Vec<bool> = (0..count)
            .map(|node| {
                let direction = node_dir(data, node, &by_id).unwrap_or(data.direction.as_str());
                matches!(direction, "LR" | "RL")
            })
            .collect();
        // The edges between two different nodes; a state's note is no step of the flow.
        let mut successors: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut steps_of_flow: Vec<(usize, usize, &Edge)> = Vec::new();
        for edge in &data.edges {
            let (Some(&from), Some(&to)) =
                (index.get(edge.start.as_str()), index.get(edge.end.as_str()))
            else {
                continue;
            };
            if from == to || is_connector(edge) {
                continue;
            }
            steps_of_flow.push((from, to, edge));
            if !successors[from].contains(&to) {
                successors[from].push(to);
            }
        }
        let (forward, order) = forward_edges(&successors);
        let reach = Reach::of(&forward, &order);
        // The edges that do not skip ahead: no other edge of the source reaches the target.
        let steps: Vec<Vec<usize>> = forward
            .iter()
            .map(|targets| {
                targets
                    .iter()
                    .copied()
                    .filter(|&target| {
                        !targets
                            .iter()
                            .any(|&other| other != target && reach.reaches(other, target))
                    })
                    .collect()
            })
            .collect();
        let mut sources: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (from, targets) in steps.iter().enumerate() {
            for &to in targets {
                sources[to].push(from);
            }
        }
        let moves = side_moves(&steps_of_flow, &successors, &forward, &steps);
        let twins = twins(&data.edges, &steps_of_flow, &forward, &across, &moves);
        let mut chains = Sets::new(count);
        let mut ranks = Sets::new(count);
        for (from, targets) in steps.iter().enumerate() {
            if let [to] = targets[..]
                && sources[to].len() == 1
                && across[from] == across[to]
            {
                chains.join(from, to);
            }
            join_all(&mut ranks, targets, &across);
        }
        for from in &sources {
            join_all(&mut ranks, from, &across);
        }
        Self {
            chains,
            ranks,
            across,
            twins,
            moves,
        }
    }

    /// The groups of nodes in one line with more than one member, and whether each shares its
    /// width (or its height).
    fn groups(mut self) -> Vec<(Vec<usize>, bool)> {
        let mut groups = Vec::new();
        for (sets, chain) in [(&mut self.chains, true), (&mut self.ranks, false)] {
            for members in sets.groups() {
                // A chain stands along the flow: from top to bottom it shares its width; a rank
                // stands across it and shares its height.
                let width = chain != self.across[members[0]];
                groups.push((members, width));
            }
        }
        groups
    }
}

/// The edges that skip ahead from a node of a chain, sent to the other side of the axis from the
/// edges that run back into it, as pairs of the edge's id and the id of the chain's edge it goes
/// before.
///
/// ELK lays the edges that leave one side of a node out in an order that, where crossings do not
/// decide, follows the order of the edges in the graph it is given (`considerModelOrder`): an
/// edge given before the edge on the axis leaves on one side of it, an edge given after on the
/// other. An edge that runs back into a node is laid out reversed, out of the same side as the
/// chain's edge, and given after it, so it stands on the far side; so would every edge that skips
/// ahead. Where the next node of the chain leads back into the node, the edges that skip ahead
/// from it go, in their order, before the chain's edge while fewer stand on that side than on the
/// other, so that the edges off the axis share both sides of it. Elsewhere ELK's order stays: on a
/// large graph, moving every edge that skips ahead added crossings. Only edges that skip ahead and stand on no cycle move: the order of the
/// edges takes part in breaking the cycles, and an edge on one could change the layers.
fn side_moves(
    edges: &[(usize, usize, &Edge)],
    successors: &[Vec<usize>],
    forward: &[Vec<usize>],
    steps: &[Vec<usize>],
) -> Vec<(String, String)> {
    // Whether `from` reaches `to` along any edges.
    let reaches = |from: usize, to: usize| {
        let mut seen = vec![false; successors.len()];
        let mut stack = vec![from];
        while let Some(node) = stack.pop() {
            if node == to {
                return true;
            }
            if !std::mem::replace(&mut seen[node], true) {
                stack.extend(&successors[node]);
            }
        }
        false
    };
    let mut moves = Vec::new();
    for (node, targets) in steps.iter().enumerate() {
        let [next] = targets[..] else {
            continue;
        };
        // The chain's edge: the first edge to the next node, which its step comes from.
        let chains = edges
            .iter()
            .filter(|&&(from, to, _)| from == node && to == next)
            .take(1);
        for &(_, _, chain) in chains {
            let back = edges
                .iter()
                .filter(|&&(from, to, _)| to == node && !forward[from].contains(&to))
                .count();
            // Only a node that the next one of its chain leads back into: its twins stand beside the
            // axis, and the edges that skip ahead from it go across.
            if !edges
                .iter()
                .any(|&(from, to, _)| from == next && to == node)
            {
                continue;
            }
            let (mut near, mut far) = (0, back);
            for &(_, to, edge) in edges
                .iter()
                .filter(|&&(from, to, _)| from == node && to != next && forward[from].contains(&to))
            {
                if reaches(to, node) {
                    continue;
                }
                if near < far {
                    near += 1;
                    moves.push((edge.id.clone(), chain.id.clone()));
                } else {
                    far += 1;
                }
            }
        }
    }
    moves
}

/// The room ELK keeps between the label of an edge and an edge beside it in one layer, rounded
/// up.
pub const TWIN_SPACING: f64 = 24.0;

/// The room a port keeps from the end of its side (`flowchart::placement`).
const END_ROOM: f64 = 12.0;

/// Two nodes joined by twins.
struct Twin {
    /// The nodes, the one the edges leave first.
    ends: (usize, usize),
    /// The indexes of the edges with a label, one or two.
    labels: Vec<usize>,
    /// Whether the flow runs from left to right or back, so that the room is a height.
    across: bool,
}

/// The length of an edge's label across the flow, as the layout is given it.
fn label_length(edge: &Edge, across: bool) -> f64 {
    if across {
        edge.height.unwrap_or(0.0) + 2.0 * crate::style::CHIP_MARGIN
    } else {
        edge.width.unwrap_or(0.0)
    }
}

/// The length the sides of two nodes joined by twins need across the flow for labels of
/// `lengths`, and how far the farther end of a label stands from the line through the nodes'
/// middles. Where both carry a label, the labels stand side by side on both sides of the line;
/// where one does, its label stands beside the other edge, which runs on the line. The placement
/// sets them so (`flowchart::placement`), each label [`TWIN_SPACING`] from the edge beside it.
fn twin_room(lengths: &[f64]) -> (f64, f64) {
    let longest = lengths.iter().copied().fold(0.0_f64, f64::max);
    let half = if let [a, b] = *lengths {
        (f64::midpoint(a, b) + TWIN_SPACING).ceil() / 2.0
    } else {
        (longest / 2.0 + TWIN_SPACING).ceil()
    };
    let reach = half + longest / 2.0 - crate::style::CHIP_MARGIN;
    (2.0 * (half + END_ROOM), reach)
}

/// The most lines a twin's label is wrapped onto to keep it within the sides of its nodes.
const TWIN_LABEL_LINES: usize = 2;

/// The width two nodes joined by twins from top to bottom take so that the labels stand within
/// their sides, and the labels wrapped narrower for it, where the labels as they are would stand
/// past the sides of the width the edges need. Where one class more holds the labels as they are,
/// the nodes take it. Else each class from `own`, the wider of the two nodes' own classes, up to
/// that width is tried: the labels wider than the room beside the line wrap at it, onto at most
/// [`TWIN_LABEL_LINES`] lines, and the first class that then holds them is taken. `None` where
/// the labels fit as they are, or no class up to that width holds them; the label then stands
/// past the sides as before, and the nodes take the width the edges need.
fn fit_twin_labels(
    twin: &Twin,
    lengths: &[f64],
    own: f64,
    base: f64,
    wrap_label: &mut dyn FnMut(usize, f64) -> Option<(f64, f64, usize)>,
) -> Option<(f64, Vec<(usize, f64)>)> {
    use crate::style::{CHIP_MARGIN, CHIP_PADDING};
    let (need, reach) = twin_room(lengths);
    let widest = class_width(need.max(own), base);
    if 2.0 * reach <= widest + 0.5 {
        return None;
    }
    if 2.0 * reach <= widest + STEP + 0.5 {
        return Some((widest + STEP, Vec::new()));
    }
    // The room a label's text has beside the line at half a width of `half`, by [`twin_room`]:
    // a label of length `l` reaches at most `l + TWIN_SPACING + 1 - CHIP_MARGIN` alone, and
    // `l + (TWIN_SPACING + 1) / 2 - CHIP_MARGIN` beside another.
    let beside = if lengths.len() == 2 {
        (TWIN_SPACING + 1.0) / 2.0
    } else {
        TWIN_SPACING + 1.0
    };
    let chrome = 2.0 * (CHIP_PADDING + CHIP_MARGIN);
    let mut width = own;
    while width <= widest {
        let text = width / 2.0 - beside + CHIP_MARGIN - chrome;
        let mut wraps = Vec::new();
        let mut wrapped = lengths.to_vec();
        let fits = twin.labels.iter().zip(&mut wrapped).all(|(&edge, length)| {
            if *length - chrome <= text {
                return true;
            }
            match wrap_label(edge, text) {
                Some((size, _, lines)) if lines <= TWIN_LABEL_LINES => {
                    *length = size;
                    wraps.push((edge, text));
                    true
                }
                _ => false,
            }
        });
        let (need, reach) = twin_room(&wrapped);
        if fits && need <= width && 2.0 * reach <= width + 0.5 {
            return Some((width, wraps));
        }
        width += STEP;
    }
    None
}

/// The pairs of nodes joined by twins: two edges between the same two nodes, one or both of them
/// with a label, that are the only edges of the side of each node that faces the other. The
/// placement sets twins apart on both sides of the line through the nodes' middles and spreads
/// their ports as far, where the sides have room for it (`flowchart::placement`).
fn twins(
    all: &[Edge],
    edges: &[(usize, usize, &Edge)],
    forward: &[Vec<usize>],
    across: &[bool],
    moved: &[(String, String)],
) -> Vec<Twin> {
    let count = forward.len();
    // ELK lays an edge against the flow out reversed: it meets the other sides of its nodes.
    let oriented = |from: usize, to: usize| {
        if forward[from].contains(&to) {
            (from, to)
        } else {
            (to, from)
        }
    };
    let (mut after, mut before) = (vec![0_usize; count], vec![0_usize; count]);
    // The edges that [`side_moves`] sends to the other side of the axis from the edges that run
    // back, counted apart.
    let (mut after_moved, mut before_moved) = (vec![0_usize; count], vec![0_usize; count]);
    let mut pairs: std::collections::BTreeMap<(usize, usize), Vec<&Edge>> =
        std::collections::BTreeMap::new();
    for &(from, to, edge) in edges {
        let (upper, lower) = oriented(from, to);
        after[upper] += 1;
        before[lower] += 1;
        if moved.iter().any(|(id, _)| *id == edge.id) {
            after_moved[upper] += 1;
            before_moved[lower] += 1;
        }
        pairs.entry((upper, lower)).or_default().push(edge);
    }
    pairs
        .into_iter()
        .filter_map(|((upper, lower), edges)| {
            let [first, second] = edges[..] else {
                return None;
            };
            if across[upper] != across[lower] {
                return None;
            }
            // Twins with one label may have edges on the far side of the axis beside them.
            let single = first.label.is_empty() != second.label.is_empty();
            let alone = |count: usize, moved: usize| count == 2 || (single && count - moved == 2);
            if !alone(after[upper], after_moved[upper])
                || !alone(before[lower], before_moved[lower])
            {
                return None;
            }
            let labels: Vec<usize> = [first, second]
                .into_iter()
                .filter(|edge| edge.width.is_some() && !edge.label.is_empty())
                .filter_map(|edge| all.iter().position(|other| std::ptr::eq(other, edge)))
                .collect();
            (!labels.is_empty()).then(|| Twin {
                ends: (upper, lower),
                labels,
                across: across[upper],
            })
        })
        .collect()
}

/// Joins the nodes of `nodes` that flow the same way as the first of them.
fn join_all(sets: &mut Sets, nodes: &[usize], across: &[bool]) {
    if let [first, rest @ ..] = nodes {
        for &node in rest {
            if across[node] == across[*first] {
                sets.join(*first, node);
            }
        }
    }
}

/// The edges of `successors` that run with the flow, and the nodes in an order in which each
/// comes before the targets of its edges. A depth-first search from each node in turn takes the
/// edges in their order; an edge back to a node on the search's path closes a cycle and runs
/// against the flow.
fn forward_edges(successors: &[Vec<usize>]) -> (Vec<Vec<usize>>, Vec<usize>) {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let count = successors.len();
    let mut state = vec![State::New; count];
    let mut forward: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut finished = Vec::with_capacity(count);
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for start in 0..count {
        if state[start] != State::New {
            continue;
        }
        state[start] = State::Open;
        stack.push((start, 0));
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            if let Some(&target) = successors[node].get(*next) {
                *next += 1;
                match state[target] {
                    State::Open => {}
                    State::Done => forward[node].push(target),
                    State::New => {
                        forward[node].push(target);
                        state[target] = State::Open;
                        stack.push((target, 0));
                    }
                }
            } else {
                state[node] = State::Done;
                finished.push(node);
                stack.pop();
            }
        }
    }
    finished.reverse();
    (forward, finished)
}

/// Which nodes each node reaches along the edges that run with the flow, as one bit set a node.
struct Reach {
    /// The words of a node's set.
    words: usize,
    /// The sets, one after the other.
    bits: Vec<u64>,
}

impl Reach {
    /// The sets of a graph without cycles, given its nodes in an order in which each comes before
    /// the targets of its edges. Only the nodes with two edges or more need them, and the nodes
    /// they reach.
    fn of(forward: &[Vec<usize>], order: &[usize]) -> Self {
        let count = forward.len();
        if forward.iter().all(|targets| targets.len() < 2) {
            return Self {
                words: 0,
                bits: Vec::new(),
            };
        }
        let words = count.div_ceil(64);
        let mut bits = vec![0_u64; words * count];
        for &node in order.iter().rev() {
            for &target in &forward[node] {
                bits[node * words + target / 64] |= 1 << (target % 64);
                for word in 0..words {
                    let reached = bits[target * words + word];
                    bits[node * words + word] |= reached;
                }
            }
        }
        Self { words, bits }
    }

    /// Whether `from` reaches `to`.
    fn reaches(&self, from: usize, to: usize) -> bool {
        self.words > 0 && self.bits[from * self.words + to / 64] & (1 << (to % 64)) != 0
    }
}

/// Disjoint sets of nodes, by union and find.
struct Sets {
    /// Each node's parent; a root is its own.
    parent: Vec<usize>,
}

impl Sets {
    /// Every node in a set of its own.
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
        }
    }

    /// The root of the set of `node`.
    fn find(&mut self, mut node: usize) -> usize {
        while self.parent[node] != node {
            self.parent[node] = self.parent[self.parent[node]];
            node = self.parent[node];
        }
        node
    }

    /// Puts the sets of `a` and `b` together; the smaller root stays, so the result does not
    /// depend on the order of the joins.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            let (keep, drop) = if a < b { (a, b) } else { (b, a) };
            self.parent[drop] = keep;
        }
    }

    /// The sets with more than one member, each in the order of the nodes, in the order of their
    /// first members.
    fn groups(&mut self) -> Vec<Vec<usize>> {
        let count = self.parent.len();
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); count];
        for node in 0..count {
            let root = self.find(node);
            members[root].push(node);
        }
        members.retain(|members| members.len() > 1);
        members
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_width_rounds_up_to_its_class() {
        assert_eq!(class_width(90.0, FLOWCHART_BASE), 90.0);
        assert_eq!(class_width(104.0, FLOWCHART_BASE), 104.0);
        assert_eq!(class_width(104.5, FLOWCHART_BASE), 128.0);
        assert_eq!(class_width(111.14, FLOWCHART_BASE), 128.0);
        assert_eq!(class_width(128.0, FLOWCHART_BASE), 128.0);
        assert_eq!(class_width(128.000_000_1, FLOWCHART_BASE), 128.0);
        assert_eq!(class_width(161.64, FLOWCHART_BASE), 176.0);
        assert_eq!(class_width(140.0, STATE_BASE), 160.0);
    }

    /// A flowchart's process box of the given size.
    fn process(id: &str, width: f64, height: f64) -> Node {
        Node {
            id: id.into(),
            shape: "squareRect".into(),
            flowchart_style: FlowchartStyle::Process,
            width: Some(width),
            height: Some(height),
            ..Node::default()
        }
    }

    /// An edge.
    fn edge(start: &str, end: &str) -> Edge {
        Edge {
            id: format!("{start}-{end}"),
            start: start.into(),
            end: end.into(),
            ..Edge::default()
        }
    }

    /// The floors of a graph from top to bottom, or from left to right.
    fn floors_of(nodes: Vec<Node>, edges: Vec<Edge>, direction: &str) -> Vec<Option<(f64, f64)>> {
        let data = LayoutData {
            nodes,
            edges,
            direction: direction.into(),
            ..LayoutData::default()
        };
        floors(
            &data,
            Roles::Flowchart,
            &[],
            &mut |_, _| None,
            &mut |_, _| None,
        )
        .floors
    }

    #[test]
    fn a_chain_with_a_shortcut_and_a_way_back_shares_one_width() {
        // `A --> D` skips ahead, `B --> A` runs back: neither breaks the chain.
        let nodes = vec![
            process("A", 161.6, 46.0),
            process("B", 111.1, 46.0),
            process("C", 121.2, 46.0),
            process("D", 113.8, 46.0),
        ];
        let edges = vec![
            edge("A", "B"),
            edge("B", "C"),
            edge("C", "D"),
            edge("A", "D"),
            edge("B", "A"),
        ];
        let floors = floors_of(nodes, edges, "TB");
        assert_eq!(floors, vec![Some((176.0, 46.0)); 4]);
    }

    #[test]
    fn a_chain_from_left_to_right_shares_one_height() {
        let nodes = vec![
            process("A", 104.0, 68.0),
            process("B", 104.0, 46.0),
            process("C", 104.0, 46.0),
        ];
        let edges = vec![edge("A", "B"), edge("B", "C"), edge("C", "A")];
        let floors = floors_of(nodes, edges, "LR");
        assert_eq!(floors, vec![None, Some((104.0, 68.0)), Some((104.0, 68.0))]);
    }

    /// An edge with a label whose box, as the layout is given it, is `width` long.
    fn labeled(start: &str, end: &str, width: f64) -> Edge {
        Edge {
            label: "label".into(),
            width: Some(width),
            height: Some(20.0),
            ..edge(start, end)
        }
    }

    #[test]
    fn twins_give_their_nodes_room_to_run_straight() {
        let nodes = || vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)];
        // Two labels 100 and 60 long, 24 apart: 104 and 12 at both ends, 128 in all.
        let both = floors_of(
            nodes(),
            vec![labeled("A", "B", 100.0), labeled("B", "A", 60.0)],
            "TB",
        );
        assert_eq!(both, vec![Some((128.0, 46.0)); 2]);
        // One label 100 long beside the axis: 50 and 24 from the line, 12 at the ends, 172 in all,
        // in the class of 176.
        let one = floors_of(
            nodes(),
            vec![edge("A", "B"), labeled("B", "A", 100.0)],
            "TB",
        );
        assert_eq!(one, vec![Some((176.0, 46.0)); 2]);
        // From left to right the room runs along the height: the label is 20 high and 6 more on
        // each side, so 16, 24 and 12 to each side of the line.
        let across = floors_of(
            nodes(),
            vec![edge("A", "B"), labeled("B", "A", 100.0)],
            "LR",
        );
        assert_eq!(across, vec![Some((104.0, 104.0)); 2]);
        // A third edge on the side of `A` that faces `B`: no twins.
        let mut three = nodes();
        three.push(process("C", 104.0, 46.0));
        let beside = floors_of(
            three,
            vec![edge("A", "B"), labeled("B", "A", 100.0), edge("A", "C")],
            "TB",
        );
        assert_eq!(beside, vec![None, None, None]);
    }

    #[test]
    fn a_twins_label_wraps_to_stand_within_the_sides() {
        // `changes requested`: a label 143.36 long beside the axis reaches 161.68 from it, past
        // the 112 of the 224 its edges need; on two lines, 88 long, it reaches 106.
        let run = |lines: usize| {
            let data = LayoutData {
                nodes: vec![process("A", 165.0, 46.0), process("B", 104.0, 46.0)],
                edges: vec![edge("A", "B"), labeled("B", "A", 143.36)],
                direction: "TB".into(),
                ..LayoutData::default()
            };
            let mut asked = Vec::new();
            let sizes = floors(
                &data,
                Roles::Flowchart,
                &[],
                &mut |_, _| None,
                &mut |edge, width| {
                    asked.push((edge, width));
                    (width >= 62.0).then_some((88.0, 36.4, lines))
                },
            );
            (sizes.floors, sizes.label_wraps, asked)
        };
        // The classes from the boxes' own 176 up: the text has 47, 59 and 71 beside the line.
        let (wrapped, wraps, asked) = run(2);
        assert_eq!(asked, vec![(1, 47.0), (1, 59.0), (1, 71.0)]);
        assert_eq!(wraps, vec![(1, 71.0)]);
        assert_eq!(wrapped, vec![Some((224.0, 46.0)); 2]);
        // A label that would take three lines stays as it is, and the nodes take the room of its
        // edges.
        let (kept, wraps, _) = run(3);
        assert!(wraps.is_empty());
        assert_eq!(kept, vec![Some((224.0, 46.0)); 2]);
        // Labels that stand within the sides as they are keep their lines.
        let data = LayoutData {
            nodes: vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)],
            edges: vec![labeled("A", "B", 40.0), labeled("B", "A", 40.0)],
            direction: "TB".into(),
            ..LayoutData::default()
        };
        let sizes = floors(
            &data,
            Roles::Flowchart,
            &[],
            &mut |_, _| None,
            &mut |_, _| None,
        );
        assert!(sizes.label_wraps.is_empty());
        // Two labels 70 long reach 76 from the line, past the 64 of the 128 their edges need:
        // one class more, 152, holds them as they are.
        let data = LayoutData {
            nodes: vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)],
            edges: vec![labeled("A", "B", 70.0), labeled("B", "A", 70.0)],
            direction: "TB".into(),
            ..LayoutData::default()
        };
        let sizes = floors(
            &data,
            Roles::Flowchart,
            &[],
            &mut |_, _| None,
            &mut |_, _| None,
        );
        assert!(sizes.label_wraps.is_empty());
        assert_eq!(sizes.floors, vec![Some((152.0, 46.0)); 2]);
        // A short label beside a long one: the short one fits the room as it is, the long one
        // finds none up to the 152 the edges need, so neither wraps.
        let data = LayoutData {
            nodes: vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)],
            edges: vec![labeled("A", "B", 40.0), labeled("B", "A", 143.36)],
            direction: "TB".into(),
            ..LayoutData::default()
        };
        let mut asked = Vec::new();
        let sizes = floors(
            &data,
            Roles::Flowchart,
            &[],
            &mut |_, _| None,
            &mut |edge, width| {
                asked.push((edge, width));
                (width >= 62.0).then_some((88.0, 36.4, 2))
            },
        );
        assert_eq!(asked, vec![(1, 23.5), (1, 35.5), (1, 47.5)]);
        assert!(sizes.label_wraps.is_empty());
        assert_eq!(sizes.floors, vec![Some((152.0, 46.0)); 2]);
    }

    #[test]
    fn states_take_their_classes_and_other_diagrams_none() {
        let state = |id: &str, width: f64| Node {
            id: id.into(),
            shape: "rect".into(),
            rx: Some(5.0),
            ry: Some(5.0),
            width: Some(width),
            height: Some(33.0),
            ..Node::default()
        };
        let data = LayoutData {
            nodes: vec![state("A", 136.0), state("B", 150.0), state("C", 140.0)],
            edges: vec![edge("A", "B"), edge("B", "C")],
            direction: "TB".into(),
            ..LayoutData::default()
        };
        // Three states in a chain, the odd middle of their classes 160: all take 160.
        assert_eq!(
            floors(&data, Roles::State, &[], &mut |_, _| None, &mut |_, _| None).floors,
            vec![Some((160.0, 33.0)); 3]
        );
        // A class diagram's boxes take no class.
        assert_eq!(
            floors(&data, Roles::Class, &[], &mut |_, _| None, &mut |_, _| None).floors,
            vec![None; 3]
        );
        // Two edges without a label are no twins, and a pair of three edges neither. An edge
        // with a size but an empty label has no label.
        let mut empty = edge("B", "A");
        empty.width = Some(50.0);
        let plain = floors_of(
            vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)],
            vec![edge("A", "B"), empty],
            "TB",
        );
        assert_eq!(plain, vec![None, None]);
        let three = floors_of(
            vec![process("A", 104.0, 46.0), process("B", 104.0, 46.0)],
            vec![
                labeled("A", "B", 100.0),
                labeled("B", "A", 100.0),
                labeled("A", "B", 100.0),
            ],
            "TB",
        );
        assert_eq!(three, vec![None, None]);
    }

    #[test]
    fn lines_keep_to_one_direction_and_twins_to_boxes() {
        // A twin pair between a box and a diamond: the diamond cannot grow, so neither does the
        // box.
        let mut decision = process("D", 152.0, 60.0);
        decision.flowchart_style = FlowchartStyle::Decision;
        let floors = floors_of(
            vec![process("A", 104.0, 46.0), decision],
            vec![labeled("A", "D", 100.0), labeled("D", "A", 100.0)],
            "TB",
        );
        assert_eq!(floors, vec![None, None]);
        // The targets of a fan in a group of its own direction are no siblings of one outside
        // it; a fan that joins again puts its siblings together twice.
        let group = Node {
            id: "G".into(),
            is_group: true,
            dir: Some("LR".into()),
            ..Node::default()
        };
        let mut inside = process("B", 104.0, 70.0);
        inside.parent_id = Some("G".into());
        let nodes = vec![
            process("A", 104.0, 46.0),
            inside,
            process("C", 104.0, 46.0),
            process("E", 104.0, 46.0),
            process("F", 104.0, 46.0),
            process("J", 104.0, 46.0),
            group,
        ];
        let edges = vec![
            edge("A", "B"),
            edge("A", "C"),
            edge("C", "E"),
            edge("C", "F"),
            edge("E", "J"),
            edge("F", "J"),
        ];
        let floors = floors_of(nodes.clone(), edges, "TB");
        assert_eq!(floors[2], None, "C keeps its height beside B");
        assert_eq!(&floors[3..5], &[None, None]);
        // Twins between the group of its own direction and the graph around it take no room.
        let twins = vec![labeled("A", "B", 100.0), labeled("B", "A", 100.0)];
        assert_eq!(floors_of(nodes, twins, "TB"), vec![None; 7]);
    }

    #[test]
    fn a_label_wraps_again_at_its_new_width_before_the_heights_are_shared() {
        // From left to right, `B` (two lines, 66 high) takes the width of `C`, where its label
        // fits on one line: it is 46 high, and the rank of `B` and `C` shares that height.
        let nodes = vec![
            process("A", 104.0, 46.0),
            process("B", 200.0, 66.0),
            process("C", 272.0, 46.0),
        ];
        let edges = vec![edge("A", "B"), edge("A", "C")];
        let data = LayoutData {
            nodes,
            edges,
            direction: "LR".into(),
            ..LayoutData::default()
        };
        let mut asked = Vec::new();
        let floors = floors(
            &data,
            Roles::Flowchart,
            &[],
            &mut |node, width| {
                asked.push((node, width));
                (node == 1).then_some((46.0, 1))
            },
            &mut |_, _| None,
        )
        .floors;
        assert_eq!(asked, vec![(1, 272.0)]);
        assert_eq!(floors, vec![None, Some((272.0, 46.0)), None]);
    }

    #[test]
    fn a_label_on_more_lines_than_its_line_takes_a_wider_class() {
        // `B` wraps onto two lines at 200 and fits on one at 224, beside `C` and `D` on one line.
        let nodes = || {
            vec![
                process("A", 104.0, 46.0),
                process("B", 200.0, 66.0),
                process("C", 200.0, 46.0),
                process("D", 176.0, 46.0),
            ]
        };
        let edges = || vec![edge("A", "B"), edge("A", "C"), edge("A", "D")];
        let run = |direction: &str, one_line_at: f64| {
            let data = LayoutData {
                nodes: nodes(),
                edges: edges(),
                direction: direction.into(),
                ..LayoutData::default()
            };
            let mut asked = Vec::new();
            let floors = floors(
                &data,
                Roles::Flowchart,
                &[1, 2, 1, 1],
                &mut |node, width| {
                    asked.push((node, width));
                    (node == 1 && width >= one_line_at).then_some((46.0, 1))
                },
                &mut |_, _| None,
            )
            .floors;
            (floors, asked)
        };
        // From left to right the siblings share the width: all take 224.
        let (across, asked) = run("LR", 224.0);
        assert_eq!(asked, vec![(1, 224.0), (1, 224.0), (2, 224.0), (3, 224.0)]);
        assert_eq!(
            across,
            vec![
                None,
                Some((224.0, 46.0)),
                Some((224.0, 46.0)),
                Some((224.0, 46.0))
            ]
        );
        // From top to bottom they share the height: only `B` grows, and stands as high as the
        // others.
        let (down, _) = run("TB", 224.0);
        assert_eq!(down, vec![None, Some((224.0, 46.0)), None, None]);
        // Where one line takes more than 1.5 times the median width (200), `B` keeps its lines
        // and its siblings stand as high as it.
        let (wide, asked) = run("TB", 320.0);
        assert_eq!(asked, vec![(1, 224.0), (1, 248.0), (1, 272.0), (1, 296.0)]);
        assert_eq!(
            wide,
            vec![None, None, Some((200.0, 66.0)), Some((176.0, 66.0))]
        );
        // A box narrower than the least width tries the least width first.
        let data = LayoutData {
            nodes: vec![
                process("A", 104.0, 46.0),
                process("B", 90.0, 66.0),
                process("C", 90.0, 46.0),
            ],
            edges: vec![edge("A", "B"), edge("A", "C")],
            direction: "TB".into(),
            ..LayoutData::default()
        };
        let sizes = floors(
            &data,
            Roles::Flowchart,
            &[1, 2, 1],
            &mut |node, width| (node == 1 && width >= 104.0).then_some((46.0, 1)),
            &mut |_, _| None,
        );
        assert_eq!(sizes.floors, vec![None, Some((104.0, 46.0)), None]);
    }

    #[test]
    fn edges_off_the_axis_share_both_sides_of_it() {
        let nodes = || {
            ["W", "R", "A", "P"]
                .map(|id| process(id, 104.0, 46.0))
                .to_vec()
        };
        let sides = |edges: Vec<Edge>| {
            let data = LayoutData {
                nodes: nodes(),
                edges,
                direction: "TB".into(),
                ..LayoutData::default()
            };
            floors(
                &data,
                Roles::Flowchart,
                &[],
                &mut |_, _| None,
                &mut |_, _| None,
            )
            .side_order
        };
        // A chain with an edge back into `W` and one that skips ahead from it: the one that skips
        // goes before the chain's edge, to the other side.
        let review = sides(vec![
            edge("W", "R"),
            edge("R", "A"),
            edge("A", "P"),
            edge("W", "P"),
            labeled("R", "W", 100.0),
        ]);
        assert_eq!(review, vec![("W-P".to_owned(), "W-R".to_owned())]);
        // Two edges that skip ahead and none back into `W`: ELK's order stays.
        let two = sides(vec![
            edge("W", "R"),
            edge("R", "A"),
            edge("A", "P"),
            edge("W", "A"),
            edge("W", "P"),
        ]);
        assert!(two.is_empty(), "{two:?}");
        // Two edges that skip ahead beside an edge back: one goes across, the other stays.
        let three = sides(vec![
            edge("W", "R"),
            edge("R", "A"),
            edge("A", "P"),
            edge("W", "A"),
            edge("W", "P"),
            labeled("R", "W", 100.0),
        ]);
        assert_eq!(three, vec![("W-A".to_owned(), "W-R".to_owned())]);
        // An edge that skips ahead on a cycle stays where it is.
        let cycle = sides(vec![
            edge("W", "R"),
            edge("R", "A"),
            edge("W", "A"),
            edge("A", "W"),
            labeled("R", "W", 100.0),
        ]);
        assert!(cycle.is_empty(), "{cycle:?}");
    }

    #[test]
    fn an_outlier_keeps_its_own_class() {
        let nodes = vec![
            process("A", 110.0, 46.0),
            process("B", 300.0, 46.0),
            process("C", 120.0, 46.0),
        ];
        let floors = floors_of(nodes, vec![edge("A", "B"), edge("B", "C")], "TB");
        assert_eq!(
            floors,
            vec![
                Some((128.0, 46.0)),
                Some((320.0, 46.0)),
                Some((128.0, 46.0))
            ]
        );
    }

    #[test]
    fn siblings_share_the_size_across_the_flow() {
        // From top to bottom the targets of a fan share their height, not their width.
        let nodes = vec![
            process("A", 104.0, 46.0),
            process("B", 104.0, 65.8),
            process("C", 150.0, 46.0),
        ];
        let edges = vec![edge("A", "B"), edge("A", "C")];
        let down = floors_of(nodes.clone(), edges.clone(), "TB");
        assert_eq!(down, vec![None, None, Some((152.0, 65.8))]);
        // From left to right they stand in one column and share their width.
        let across = floors_of(nodes, edges, "LR");
        assert_eq!(across, vec![None, Some((152.0, 65.8)), Some((152.0, 46.0))]);
    }

    #[test]
    fn a_fan_is_no_chain_and_kinds_share_only_among_themselves() {
        let mut start = process("S", 120.0, 58.0);
        start.flowchart_style = FlowchartStyle::Start;
        let nodes = vec![start, process("A", 104.0, 46.0), process("B", 104.0, 46.0)];
        // `S` leads to two nodes: it is no link of a chain with either.
        let floors = floors_of(nodes, vec![edge("S", "A"), edge("S", "B")], "TB");
        assert_eq!(floors, vec![Some((128.0, 58.0)), None, None]);
    }

    #[test]
    fn other_nodes_and_large_graphs_keep_their_lines_apart() {
        // A diamond is no box: it keeps its size and joins no line.
        let mut decision = process("D", 150.0, 60.0);
        decision.flowchart_style = FlowchartStyle::Decision;
        let floors = floors_of(
            vec![process("A", 104.0, 46.0), decision],
            vec![edge("A", "D")],
            "TB",
        );
        assert_eq!(floors, vec![None, None]);
        // Beyond the limit only the classes apply.
        let mut nodes: Vec<Node> = (0..LINE_LIMIT)
            .map(|index| process(&format!("n{index}"), 104.0, 46.0))
            .collect();
        nodes[1].width = Some(130.0);
        let edges = vec![edge("n0", "n1")];
        let floors = floors_of(nodes, edges, "TB");
        assert_eq!(floors[0], None);
        assert_eq!(floors[1], Some((152.0, 46.0)));
    }
}
