//! The elements of a JSON diagram: its lines, and then its boxes over the ends of the lines.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::style::EDGE_RADIUS;
use crate::svg::{escape_into, label_text_into, number, push_number};
use crate::unified::geom::Point;
use crate::unified::path::{generate_rounded_path, generate_rounded_path_joined};

use super::alias::{End, Entry, Reference};
use super::boxes::Kind;
use super::card::{Card, CardRow, PADDING_X, SWATCH, SWATCH_GAP};
use super::layout::{self, Link, Node, Places};
use super::stroke::Stroke;
use super::style::{DEPTHS, Look};
use super::text::Text;

/// The corner radius of a box, as that of an entity's card.
const RADIUS: f64 = 13.0;
/// How far the header's fill keeps from the edge, which leaves the outline visible.
const HEADER_INSET: f64 = 0.625;
/// The radius of the ring where the line of a row leaves.
const PORT_RADIUS: f64 = 4.0;
/// The radius of the mark of a folded value.
const FOLD_RADIUS: f64 = 6.5;
/// The room around the band of a row with a class or a style.
const BAND_INSET: (f64, f64) = (4.0, 1.0);
/// The room around the drawing.
const PADDING: f64 = 8.0;
/// The room between a box and the first line that passes it, where the boxes are above each other.
const LANE_GAP: f64 = 18.0;
/// The distance between two lines that pass the same side of a box.
const LANE_PITCH: f64 = 10.0;
/// How far from the middle of a header's side a straight line may enter it.
const SIDE_GIVE: f64 = 5.0;
/// How far from the middle of a box's upper or lower edge a straight line may enter it, at most.
const EDGE_GIVE: f64 = 24.0;
/// The least room between such a line and the side of the box.
const EDGE_MARGIN: f64 = RADIUS + 6.0;
/// How far from the line of the tree the line of an alias enters the same side of a box. When both
/// the value and the array that it is in have one there, the second one keeps the same distance on
/// the other side.
const BESIDE_ENTRY: [f64; 2] = [13.0, -13.0];
/// The places of those lines on the side where no line of the tree enters.
const OTHER_ENTRY: [f64; 2] = [0.0, 9.0];

/// Where the boxes under a box are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    /// To its right.
    Right,
    /// To its left.
    Left,
    /// Below it.
    Down,
    /// Above it.
    Up,
}

impl Direction {
    pub fn parse(text: &str) -> Self {
        match text {
            "RL" => Self::Left,
            "TB" => Self::Down,
            "BT" => Self::Up,
            _ => Self::Right,
        }
    }

    fn is_horizontal(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    /// The point `along` the direction and `across` it.
    fn point(self, along: f64, across: f64) -> Point {
        let (x, y) = match self {
            Self::Right => (along, across),
            Self::Left => (-along, across),
            Self::Down => (across, along),
            Self::Up => (across, -along),
        };
        Point { x, y }
    }
}

/// The side of a box where a row's line leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// Where the line of a row leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// To the boxes under the row.
    Child,
    /// To the boxes that an alias refers to, which are as deep as its box or deeper.
    On,
    /// To the boxes that an alias refers to, which are less deep.
    Back,
}

/// The line of a row: which row it is, on which side it leaves, and how far from the box's left edge
/// it then runs where the boxes are above each other.
#[derive(Debug, Clone, Copy)]
struct Exit {
    row: usize,
    way: Way,
    side: Side,
    lane: f64,
}

/// What a diagram draws, and its size.
pub(super) struct Drawing {
    pub body: String,
    pub width: f64,
    pub height: f64,
    /// Whether an alias has a line.
    pub has_references: bool,
}

/// Places the cards and draws them.
pub(super) fn draw(
    cards: &[Card<'_>],
    direction: Direction,
    size: f64,
    separators: bool,
) -> Drawing {
    let exits: Vec<Vec<Exit>> = cards
        .iter()
        .map(|card| exits(card, cards, direction))
        .collect();
    let mut nodes: Vec<Node> = cards
        .iter()
        .zip(&exits)
        .map(|(card, exits)| node(card, exits, direction))
        .collect();
    let references = references(cards, &exits, direction);
    for reference in references.iter().filter(|of| of.side == End::Start) {
        for entry in &reference.to {
            nodes[entry.node].give = nodes[entry.node].give.min(SIDE_GIVE);
        }
    }
    let places = layout::arrange(&nodes, &references);

    // The upper left corner of each card, before the drawing is moved to its place.
    let mut corners: Vec<Point> = cards
        .iter()
        .enumerate()
        .map(|(index, card)| {
            let along = places.along[card.of.depth];
            let mut corner = direction.point(along, places.across[index]);
            match direction {
                Direction::Left => corner.x -= card.width,
                Direction::Up => corner.y -= card.height,
                Direction::Right | Direction::Down => {}
            }
            corner
        })
        .collect();
    let (mut least, mut most) = (
        Point {
            x: f64::INFINITY,
            y: f64::INFINITY,
        },
        Point {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        },
    );
    for ((corner, card), exits) in corners.iter().zip(cards).zip(&exits) {
        let lanes = || exits.iter().map(|exit| exit.lane);
        least.x = least.x.min(corner.x + lanes().fold(0.0, f64::min));
        most.x = most.x.max(corner.x + lanes().fold(card.width, f64::max));
        least.y = least.y.min(corner.y);
        most.y = most.y.max(corner.y + card.height);
    }
    for bend in places
        .references
        .iter()
        .flatten()
        .flat_map(|part| &part.bends)
    {
        let point = direction.point(bend.along, bend.across);
        least = Point::new(least.x.min(point.x), least.y.min(point.y));
        most = Point::new(most.x.max(point.x), most.y.max(point.y));
    }
    let by = Point {
        x: PADDING - least.x,
        y: PADDING - least.y,
    };
    for corner in &mut corners {
        corner.x += by.x;
        corner.y += by.y;
    }

    let mut body = String::new();
    if cards.len() > 1 || !references.is_empty() {
        body.push_str("<g class=\"json-edges\">");
        for (index, card) in cards.iter().enumerate() {
            let children = exits[index].iter().filter(|exit| exit.way == Way::Child);
            for (link, exit) in children.enumerate() {
                let path = edge(
                    &Edges {
                        nodes: &nodes,
                        places: &places,
                        direction,
                        by,
                    },
                    (index, link),
                    &lead(card, corners[index], exit, direction),
                );
                let _ = write!(body, "<path class=\"json-edge\" d=\"{path}\"/>");
            }
        }
        for (reference, parts) in references.iter().zip(&places.references) {
            let mut stroke = Stroke::default();
            for part in parts {
                let mut points = Vec::with_capacity(part.bends.len() + 2);
                if let Some(alias) = part.from {
                    let (index, at) = reference.from[alias];
                    let exit = exits[index].iter().find(|exit| {
                        exit.way != Way::Child && leaves(&cards[index], exit, direction) == at
                    });
                    let lead =
                        exit.map(|exit| lead(&cards[index], corners[index], exit, direction));
                    points.extend(lead.into_iter().flatten().map(|point| (point, EDGE_RADIUS)));
                }
                points.extend(part.bends.iter().map(|bend| {
                    let point = direction.point(bend.along, bend.across);
                    (Point::new(point.x + by.x, point.y + by.y), bend.radius)
                }));
                stroke.add(&points);
            }
            let path = stroke.into_path();
            let _ = write!(body, "<path class=\"json-edge json-alias\" d=\"{path}\"/>");
        }
        body.push_str("</g>");
    }
    body.push_str("<g class=\"json-boxes\">");
    for ((card, corner), exits) in cards.iter().zip(&corners).zip(&exits) {
        push_card(&mut body, card, *corner, exits, direction, size, separators);
    }
    body.push_str("</g>");
    Drawing {
        body,
        width: most.x - least.x + 2.0 * PADDING,
        height: most.y - least.y + 2.0 * PADDING,
        has_references: !references.is_empty(),
    }
}

/// How the lines leave a card. Where the boxes are above each other, a line leaves at a side and
/// passes the rows between it and the next box. The lines run beside each other in the order of the
/// boxes that they lead to, so none crosses another: to the boxes below, all but the last one pass
/// on the left, and to the boxes above, all but the first one on the right. The lines of aliases
/// pass on the right.
fn exits(card: &Card<'_>, cards: &[Card<'_>], direction: Direction) -> Vec<Exit> {
    let rows: Vec<usize> = card
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.of.children.is_empty())
        .map(|(index, _)| index)
        .collect();
    let left = match direction {
        Direction::Right | Direction::Left => 0,
        Direction::Down => rows.len().saturating_sub(1),
        Direction::Up => usize::from(rows.len() > 1),
    };
    let children = rows.iter().enumerate().map(|(index, &row)| {
        let (side, lane) = match direction {
            Direction::Down | Direction::Up if index < left => (
                Side::Left,
                -LANE_GAP - (left - 1 - index) as f64 * LANE_PITCH,
            ),
            Direction::Left => (Side::Left, 0.0),
            _ => (Side::Right, card.width),
        };
        Exit {
            row,
            way: Way::Child,
            side,
            lane,
        }
    });
    let aliases = card.rows.iter().enumerate().filter_map(|(row, of)| {
        let to = *of.of.refers_to.as_ref()?.first()?;
        let (way, side) = if cards[to].of.depth < card.of.depth {
            (Way::Back, Side::Left)
        } else {
            (Way::On, Side::Right)
        };
        let (side, lane) = match (direction, side) {
            (Direction::Right, Side::Left) | (Direction::Left, Side::Right) => (Side::Left, 0.0),
            _ => (Side::Right, card.width),
        };
        Some(Exit {
            row,
            way,
            side,
            lane,
        })
    });
    let mut exits: Vec<Exit> = children.chain(aliases).collect();
    if !direction.is_horizontal() {
        // Of the lines that go down, the one of the lowest row is next to the box, and of those that
        // go up, the one of the highest row.
        let mut right: Vec<&mut Exit> = exits
            .iter_mut()
            .filter(|exit| exit.side == Side::Right)
            .collect();
        right.sort_by_key(|exit| {
            let is_back = exit.way == Way::Back;
            let is_down = (direction == Direction::Down) != is_back;
            let row = if is_down {
                usize::MAX - exit.row
            } else {
                exit.row
            };
            (is_back, row)
        });
        for (index, exit) in right.into_iter().enumerate() {
            exit.lane = card.width + LANE_GAP + index as f64 * LANE_PITCH;
        }
    }
    exits
}

/// Where the line of a row leaves its box across.
fn leaves(card: &Card<'_>, exit: &Exit, direction: Direction) -> f64 {
    if direction.is_horizontal() {
        card.rows[exit.row].middle()
    } else {
        exit.lane
    }
}

/// The lines of the aliases: one for all aliases of a value that enter it on the same side.
fn references(cards: &[Card<'_>], exits: &[Vec<Exit>], direction: Direction) -> Vec<Reference> {
    let mut references: Vec<Reference> = Vec::new();
    let mut known: HashMap<(usize, bool), usize> = HashMap::new();
    // How many lines enter a box on one side.
    let mut entered: HashMap<(usize, bool), usize> = HashMap::new();
    for (node, (card, exits)) in cards.iter().zip(exits).enumerate() {
        for exit in exits.iter().filter(|exit| exit.way != Way::Child) {
            let row = card.rows[exit.row].of;
            let (Some(target), Some(to)) = (row.target(), &row.refers_to) else {
                continue;
            };
            let is_deeper = to
                .first()
                .is_some_and(|first| cards[*first].of.depth > card.of.depth);
            let index = *known.entry((target, is_deeper)).or_insert_with(|| {
                let to = to.iter().map(|&node| {
                    let count = entered.entry((node, is_deeper)).or_default();
                    let entry = entry(&cards[node], node, is_deeper, *count, direction);
                    *count += 1;
                    entry
                });
                references.push(Reference {
                    from: Vec::new(),
                    to: to.collect(),
                    side: if is_deeper { End::Start } else { End::Finish },
                });
                references.len() - 1
            });
            references[index]
                .from
                .push((node, leaves(card, exit, direction)));
        }
    }
    references
}

/// Where the line of an alias enters a box: at the side of the box where the line of the tree
/// enters, or at the other one. `count` lines of aliases enter there already.
fn entry(
    card: &Card<'_>,
    node: usize,
    is_beside: bool,
    count: usize,
    direction: Direction,
) -> Entry {
    let (offsets, horizontal) = if is_beside {
        (BESIDE_ENTRY, card.title_middle())
    } else {
        (OTHER_ENTRY, card.reference())
    };
    let (middle, length) = if direction.is_horizontal() {
        (horizontal, card.height)
    } else {
        (card.width / 2.0, card.width)
    };
    let at = middle + offsets[count.min(1)];
    let corner = (RADIUS - at.min(length - at)).max(0.0);
    Entry {
        node,
        at,
        inset: RADIUS - (RADIUS * RADIUS - corner * corner).max(0.0).sqrt(),
    }
}

fn node(card: &Card<'_>, exits: &[Exit], direction: Direction) -> Node {
    let links = exits
        .iter()
        .filter(|exit| exit.way == Way::Child)
        .map(|exit| Link {
            at: leaves(card, exit, direction),
            children: card.rows[exit.row].of.children.clone(),
        })
        .collect();
    if direction.is_horizontal() {
        Node {
            depth: card.of.depth,
            length: card.width,
            room: (0.0, card.height),
            entry: card.title_middle(),
            give: SIDE_GIVE,
            links,
        }
    } else {
        let lanes = || exits.iter().map(|exit| exit.lane);
        Node {
            depth: card.of.depth,
            length: card.height,
            room: (
                lanes().fold(0.0, f64::min),
                lanes().fold(card.width, f64::max),
            ),
            entry: card.width / 2.0,
            give: (card.width / 2.0 - EDGE_MARGIN).min(EDGE_GIVE),
            links,
        }
    }
}

/// The first points of a row's line: where it leaves its box and, where the boxes are above each
/// other, where it turns to pass the box.
fn lead(card: &Card<'_>, corner: Point, exit: &Exit, direction: Direction) -> Vec<Point> {
    let y = corner.y + card.rows[exit.row].middle();
    let port = Point {
        x: corner.x + side_x(card, exit.side),
        y,
    };
    if direction.is_horizontal() {
        vec![port]
    } else {
        vec![
            port,
            Point {
                x: corner.x + exit.lane,
                y,
            },
        ]
    }
}

fn side_x(card: &Card<'_>, side: Side) -> f64 {
    match side {
        Side::Left => 0.0,
        Side::Right => card.width,
    }
}

/// The layout as the lines read it.
struct Edges<'a> {
    nodes: &'a [Node],
    places: &'a Places,
    direction: Direction,
    /// How far the drawing is moved.
    by: Point,
}

/// The path of the line `link` of the box `index`: one trunk, which branches to each of the boxes
/// that the row leads to.
fn edge(edges: &Edges<'_>, (index, link): (usize, usize), lead: &[Point]) -> String {
    let Edges {
        nodes,
        places,
        direction,
        by,
    } = edges;
    let at = |along: f64, across: f64| {
        let point = direction.point(along, across);
        Point {
            x: point.x + by.x,
            y: point.y + by.y,
        }
    };
    let node = &nodes[index];
    let from = places.across[index] + node.links[link].at;
    let track = places.tracks[index][link];
    let entry = places.along[node.depth + 1];
    let children = &node.links[link].children;
    let targets: Vec<f64> = children
        .iter()
        .map(|&child| nodes[child].target(places.across[child], from))
        .collect();
    let turn = at(track, from);
    let mut path = String::new();
    // The line that runs straight on comes first, and the outer branches leave it at their turn.
    if targets.contains(&from) {
        let mut points = lead.to_vec();
        points.push(at(entry, from));
        path.push_str(&generate_rounded_path(&points, EDGE_RADIUS));
    }
    let above = targets.first().filter(|target| **target < from).map(|_| 0);
    let below = targets
        .last()
        .filter(|target| **target > from)
        .map(|_| targets.len() - 1);
    for outer in [above, below].into_iter().flatten() {
        let end = [turn, at(track, targets[outer]), at(entry, targets[outer])];
        if path.is_empty() {
            let points = [lead, &end].concat();
            path.push_str(&generate_rounded_path(&points, EDGE_RADIUS));
        } else {
            let last = lead.last().copied().unwrap_or(turn);
            let points = [&[last], &end[..]].concat();
            path.push_str(&generate_rounded_path_joined(
                &points,
                EDGE_RADIUS,
                (0.0, 0.0),
                (true, false),
            ));
        }
    }
    for (child, &target) in targets.iter().enumerate() {
        if Some(child) == above || Some(child) == below || target == from {
            continue;
        }
        path.push_str(&generate_rounded_path_joined(
            &[turn, at(track, target), at(entry, target)],
            EDGE_RADIUS,
            (0.0, 0.0),
            (true, false),
        ));
    }
    path
}

fn push_card(
    out: &mut String,
    card: &Card<'_>,
    corner: Point,
    exits: &[Exit],
    direction: Direction,
    size: f64,
    separators: bool,
) {
    let _ = write!(
        out,
        "<g class=\"json-box json-depth-{}\" transform=\"translate({}, {})\"",
        card.of.depth % DEPTHS,
        number(corner.x),
        number(corner.y)
    );
    push_look(out, &card.look, true);
    let _ = write!(
        out,
        "><rect class=\"json-card{}\" width=\"{}\" height=\"{}\" rx=\"{RADIUS}\"",
        if card.rows.is_empty() {
            " json-closed"
        } else {
            ""
        },
        number(card.width),
        number(card.height),
    );
    push_style(out, &card.look.shape());
    out.push_str("/>");
    if card.title.is_some() && !card.rows.is_empty() {
        let (width, height, radius) = (
            card.width - 2.0 * HEADER_INSET,
            card.title_height - HEADER_INSET,
            RADIUS - HEADER_INSET,
        );
        let _ = write!(
            out,
            "<path class=\"json-header\" d=\"M{inset},{height}V{RADIUS}a{radius},{radius} 0 0 1 {radius},-{radius}h{run}a{radius},{radius} 0 0 1 {radius},{radius}V{height}Z\"/>\
             <path class=\"json-divider\" d=\"M0,{height}H{full}\"/>",
            inset = number(HEADER_INSET),
            height = number(height + HEADER_INSET),
            radius = number(radius),
            run = number(width - 2.0 * radius),
            full = number(card.width),
        );
    }
    if let Some(title) = &card.title {
        let folded = card.folded.as_ref().map_or(0.0, |(text, _)| text.height());
        let y = (card.title_height - title.height().max(folded)) / 2.0;
        push_text(
            out,
            "json-title",
            title,
            (PADDING_X, y),
            &text_style(title, card.look.decoration, size, false),
        );
        if let Some((folded, x)) = &card.folded {
            let y = y + title.ascent - folded.ascent;
            let style = text_style(folded, card.look.decoration, size, false);
            push_text(out, "json-summary", folded, (*x, y), &style);
        }
    }
    for (index, row) in card.rows.iter().enumerate() {
        if separators && index > 0 {
            let _ = write!(
                out,
                "<path class=\"json-separator\" d=\"M0,{}H{}\"/>",
                number(row.y),
                number(card.width)
            );
        }
        push_row(out, card, row, size);
    }
    let folded_side = if direction == Direction::Left {
        Side::Left
    } else {
        Side::Right
    };
    let mut fold = |y: f64| {
        let _ = write!(
            out,
            "<path class=\"json-fold\" transform=\"translate({}, {})\" d=\"M-{FOLD_RADIUS},0a{FOLD_RADIUS},{FOLD_RADIUS} 0 1 1 {full},0a{FOLD_RADIUS},{FOLD_RADIUS} 0 1 1 -{full},0ZM-3,0H3M0,-3V3\"/>",
            number(side_x(card, folded_side)),
            number(y),
            full = 2.0 * FOLD_RADIUS,
        );
    };
    if card.folded.is_some() {
        fold(card.height / 2.0);
    }
    for row in card.rows.iter().filter(|row| row.of.folded) {
        fold(row.middle());
    }
    for exit in exits {
        let _ = write!(
            out,
            "<circle class=\"json-port\" cx=\"{}\" cy=\"{}\" r=\"{PORT_RADIUS}\"/>",
            number(side_x(card, exit.side)),
            number(card.rows[exit.row].middle())
        );
    }
    out.push_str("</g>");
}

fn push_row(out: &mut String, card: &Card<'_>, row: &CardRow<'_>, size: f64) {
    let styled = row.look != Look::default();
    if styled {
        out.push_str("<g class=\"json-row\"");
        push_look(out, &row.look, false);
        out.push('>');
        if row.look.has_shape() {
            let _ = write!(
                out,
                "<rect class=\"json-band\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\"",
                number(BAND_INSET.0),
                number(row.y + BAND_INSET.1),
                number(card.width - 2.0 * BAND_INSET.0),
                number(row.height - 2.0 * BAND_INSET.1),
            );
            push_style(out, &row.look.shape());
            out.push_str("/>");
        }
    }
    let y = row.text_y();
    let look = |text: &Text, italic| {
        let decoration = row.look.decoration.or(card.look.decoration);
        text_style(text, decoration, size, italic)
    };
    if let Some(key) = &row.key {
        let class = if row.of.index {
            "json-index"
        } else {
            "json-key"
        };
        push_text(out, class, key, (PADDING_X, y), &look(key, false));
    }
    let mut x = card.value_x;
    if let Some(color) = row.swatch {
        let _ = write!(
            out,
            "<rect class=\"json-swatch\" x=\"{}\" y=\"{}\" width=\"{SWATCH}\" height=\"{SWATCH}\" rx=\"3\" fill=\"{color}\"/>",
            number(x),
            number(row.middle() - SWATCH / 2.0),
        );
        x += SWATCH + SWATCH_GAP;
    }
    let class = match row.of.kind {
        Kind::String => "json-string",
        Kind::Number => "json-number",
        Kind::Boolean => "json-boolean",
        Kind::Null => "json-null",
        Kind::Summary => "json-summary",
    };
    let style = look(&row.value, row.of.kind == Kind::Null);
    push_text(out, class, &row.value, (x, y), &style);
    if styled {
        out.push_str("</g>");
    }
}

/// The colors of a class or a style as the custom properties of a box or of a row. The header of a
/// box with a fill of its own is tinted with its line, as the accent would change the hue.
fn push_look(out: &mut String, look: &Look<'_>, is_box: bool) {
    let mut style = String::new();
    let (fill, stroke) = if is_box {
        ("jsonFill", "jsonStroke")
    } else {
        ("jsonRowFill", "jsonRowStroke")
    };
    for (name, value) in [
        (fill, look.fill),
        (stroke, look.stroke),
        ("jsonInk", look.color),
    ] {
        if let Some(value) = value {
            let _ = write!(style, "--{name}:{value};");
        }
    }
    if is_box && look.fill.is_some() {
        style.push_str("--jsonBlue:var(--jsonStroke,var(--nodeBorder));");
    }
    push_style(out, &style);
}

fn push_style(out: &mut String, style: &str) {
    if !style.is_empty() {
        out.push_str(" style=\"");
        escape_into(out, style);
        out.push('"');
    }
}

/// What the style sheet does not say about a text of the size `size`.
fn text_style(text: &Text, decoration: Option<&str>, size: f64, italic: bool) -> String {
    let mut style = String::new();
    let setting = text.setting;
    if let Some(family) = text.face.css_reference().filter(|_| !text.is_plain()) {
        let _ = write!(style, "font-family:{family};");
    }
    if setting.weight != 400 {
        let _ = write!(style, "font-weight:{};", setting.weight);
    }
    if setting.italic != italic {
        let slant = if setting.italic { "italic" } else { "normal" };
        let _ = write!(style, "font-style:{slant};");
    }
    if setting.size != size {
        let _ = write!(style, "font-size:{}px;", number(setting.size));
    }
    if let Some(decoration) = decoration {
        let _ = write!(style, "text-decoration:{decoration};");
    }
    style
}

/// Writes a text whose first line has its upper left corner at `x` and `y`.
fn push_text(out: &mut String, class: &str, text: &Text, (x, y): (f64, f64), style: &str) {
    let _ = write!(out, "<text class=\"{class}\"");
    let baseline = |line: usize| y + text.ascent + line as f64 * text.line_height;
    let place = |out: &mut String, line: usize| {
        out.push_str(" x=\"");
        push_number(out, x);
        out.push_str("\" y=\"");
        push_number(out, baseline(line));
        out.push('"');
    };
    if text.has_blanks_to_keep() {
        out.push_str(" xml:space=\"preserve\"");
    }
    if let [(line, _)] = text.lines.as_slice() {
        place(out, 0);
        push_style(out, style);
        out.push('>');
        label_text_into(out, line, &text.face);
    } else {
        push_style(out, style);
        out.push('>');
        for (index, (line, _)) in text.lines.iter().enumerate() {
            out.push_str("<tspan");
            place(out, index);
            out.push('>');
            label_text_into(out, line, &text.face);
            out.push_str("</tspan>");
        }
    }
    out.push_str("</text>");
}
