//! The layout data: a port of the `LayoutData`, `Node` and `Edge` types in
//! `packages/mermaid/src/rendering-util/types.ts`, which every diagram on the unified renderer
//! (flowchart, class, state, ER) fills with its own `getData`.
//!
//! The structs mirror the reference's objects field by field, so that each step of the pipeline can
//! be ported as the reference writes it. Fields that a later step sets (sizes, positions, points)
//! are `Option`s or empty until that step has run.
//!
//! The serialized form is the output of `getData` with the reference's names: an `undefined` field
//! of the reference is `null` (or `{}` and `[]` for the metadata and the lists), and the fields that
//! only a later step sets are not serialized.

use std::collections::BTreeMap;

use ferrigura_model::class::ClassMember;
use ferrigura_model::er::ErAttribute;
use ferrigura_model::flowchart::LabelType;
use ferrigura_model::value::Value;
use serde::Serialize;

use super::geom::Point;

/// Whether adding this parent would make the child its own ancestor
/// (Mermaid's common/containment.ts). The walk also stops on a preexisting cycle.
pub(crate) fn would_create_containment_cycle<'a>(
    child: &str,
    parent: &'a str,
    parent_of: impl Fn(&str) -> Option<&'a str>,
) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut current = Some(parent);
    while let Some(id) = current {
        if id == child {
            return true;
        }
        if !seen.insert(id) {
            break;
        }
        current = parent_of(id);
    }
    false
}

/// The fields that only an entity of an ER diagram carries (`EntityNode` in
/// `diagrams/er/erTypes.ts`): the alias and the attributes, which its `erBox` shape draws. They are
/// flattened into the node, as the reference's entity object has them next to the node's fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityFields {
    /// The alias, which replaces the name as the drawn label; empty if none.
    pub alias: String,
    /// The attributes, in the order the DB's entity holds them (the source order of the model).
    pub attributes: Vec<ErAttribute>,
}

/// The nodes and edges of a diagram, in the order its `getData` gives them.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutData {
    /// Subgraphs first, in reverse closing order, then the vertices in creation order.
    pub nodes: Vec<Node>,
    /// The edges in creation order.
    pub edges: Vec<Edge>,
    /// The diagram's direction as the DB gives it (`TB`, `TD`, `LR`, `RL`, `BT`).
    pub direction: String,
    /// The `linkStyle default` styles, which the reference keeps on the edge array.
    pub default_style: Option<Vec<String>>,
    /// The `linkStyle default interpolate` value, kept on the edge array as well.
    pub default_interpolate: Option<String>,
    /// The diagram type the renderer sets on the layout data (`flowchart-v2`, `classDiagram`,
    /// `stateDiagram`, `erDiagram`): it names the markers and their class. Not part of `getData`,
    /// so it is not written to the layout data's JSON.
    #[serde(skip)]
    pub diagram_type: String,
    /// The edges the default rendering gives ELK before another edge, so that the edges off a
    /// chain's axis share both sides of it (`unified::size_classes`): pairs of the edge's id and
    /// the id of the edge it goes before.
    #[serde(skip)]
    pub side_order: Vec<(String, String)>,
    /// Whether the edges that meet one side of a node alike run together
    /// (`crate::flowchart::merge`): set for a flowchart of the default rendering that ELK lays out.
    #[serde(skip)]
    pub merge_edges: bool,
}

impl LayoutData {
    /// Reads the labels as Mermaid 13 reads them (`markdownAlwaysOn`, decisions D799, D927 and D938
    /// of its log). With `always_on`, every label is Markdown, and a quoted markdown string
    /// (`` "`…`" ``) is read without its wrapper. Without it, a label is plain unless it is a
    /// markdown string. `implicit` says that the type's `getData` marks every label as Markdown, as
    /// Mermaid 12 read the labels of state, class, ER and mind map diagrams: such a label keeps its
    /// Markdown sizing and is read as plain text ([`Node::read_plain`]). Otherwise a Markdown label
    /// is a markdown string the parser found, which stays Markdown.
    pub fn read_labels(&mut self, always_on: bool, implicit: bool) {
        let labels = self
            .nodes
            .iter_mut()
            .map(|node| (&mut node.label, &mut node.label_type, &mut node.read_plain))
            .chain(
                self.edges
                    .iter_mut()
                    .map(|edge| (&mut edge.label, &mut edge.label_type, &mut edge.read_plain)),
            );
        for (label, label_type, read_plain) in labels {
            if *label_type == LabelType::Markdown && !implicit {
                continue;
            }
            if always_on {
                if let Some(inner) =
                    ferrigura_syntax::label::quoted_markdown(label.trim_matches(is_js_space))
                {
                    *label = inner.to_owned();
                }
                *label_type = LabelType::Markdown;
            } else if *label_type == LabelType::Markdown {
                *read_plain = true;
            }
        }
    }
}

impl LayoutData {
    /// Sets where the title of each group sits: the group's own position when it has one (a
    /// flowchart subgraph's `id@{ titlePosition: … }`), else `configured`, the diagram's
    /// `groupTitlePosition` (Mermaid 13, D899). A group's own value does not pass to the groups
    /// nested in it.
    pub fn place_titles(&mut self, configured: Option<super::clusters::TitlePosition>) {
        for node in self.nodes.iter_mut().filter(|node| node.is_group) {
            node.title_position = node.title_position.or(configured);
        }
    }
}

/// JavaScript's `\s`, which `trim` removes.
fn is_js_space(c: char) -> bool {
    crate::common::is_js_whitespace(c)
}

/// A node of the layout: a vertex, or a subgraph (`is_group`), or a collapsed subgraph.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    /// The vertex or subgraph id.
    pub id: String,
    /// The id of the SVG element without the diagram's prefix: `flowchart-<id>-<n>` for a vertex,
    /// the id for a subgraph.
    pub dom_id: String,
    /// The label text.
    pub label: String,
    /// How the label is written.
    pub label_type: LabelType,
    /// Whether a label that [`Node::label_type`] sizes as Markdown is read as plain text: Mermaid 13
    /// reads a class diagram's labels so, where Mermaid 12 read them as Markdown
    /// ([`LayoutData::read_labels`]). Not part of `getData`.
    #[serde(skip)]
    pub read_plain: bool,
    /// The label's own style; empty for flowcharts.
    pub label_style: String,
    /// The innermost subgraph that contains the node.
    pub parent_id: Option<String>,
    /// The padding the shapes add around the label. Zero when the node has none (the class
    /// vertices of `classDb.ts` `getData` carry no padding; the ER entities carry 0).
    pub padding: f64,
    /// The node's `style` declarations, in statement order.
    pub css_styles: Vec<String>,
    /// The declarations of its classes (`getCompiledStyles`).
    pub css_compiled_styles: Vec<String>,
    /// The class attribute: `default ` and the classes for a vertex.
    pub css_classes: String,
    /// The direction of a subgraph, as written.
    pub dir: Option<String>,
    /// The look: `neo`, `classic` or `handDrawn`.
    pub look: String,
    /// The link of a `click` statement.
    pub link: Option<String>,
    /// The link's target.
    pub link_target: Option<String>,
    /// The tooltip.
    pub tooltip: Option<String>,
    /// The icon of an icon shape.
    pub icon: Option<String>,
    /// The label position of an icon or image shape (`t` or `b`).
    pub pos: Option<String>,
    /// The image of an image shape.
    pub img: Option<String>,
    /// The asset width of an icon or image shape.
    pub asset_width: Option<f64>,
    /// The asset height of an icon or image shape.
    pub asset_height: Option<f64>,
    /// The aspect constraint of an image shape.
    pub constraint: Option<String>,
    /// Whether this is an expanded subgraph.
    pub is_group: bool,
    /// The shape name, as the registry knows it.
    pub shape: String,
    /// `flowchart.minNodeWidth`, set on vertices only (`state.minNodeWidth` on a state diagram's
    /// non-groups).
    pub min_width: Option<f64>,
    /// The color slot of a subgraph, or of a class.
    pub color_index: Option<u32>,
    /// The subgraph's metadata.
    pub metadata: BTreeMap<String, Value>,
    /// Where a group's title sits ([`LayoutData::place_titles`]); `None` keeps the default
    /// rendering's own place. Not part of `getData`.
    #[serde(skip)]
    pub title_position: Option<super::clusters::TitlePosition>,
    /// The alias and attributes of an ER entity; `None` for every other node.
    #[serde(flatten)]
    pub entity: Option<EntityFields>,
    /// The corner radius of a rounded shape. A `rect` with both radii is a rounded rectangle
    /// (`nodes.ts` 22-29). Only the state diagram sets them; a flowchart node has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rx: Option<f64>,
    /// See `rx`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ry: Option<f64>,
    /// The width at which the label wraps (`state.wrappingWidth` on a state diagram).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapping_width: Option<f64>,
    /// The reference's `type` of the node: `group` for a composite state, `node` for a note.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub node_type: Option<String>,
    /// The reference's `centerLabel`, which the state diagram sets on its states.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center_label: Option<bool>,
    /// The side of a note: `left of` or `right of`, as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// The descriptions of a state that has two or more of them, after the first one (which is
    /// the label). `rectWithTitle` draws them as its rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<Vec<String>>,
    /// The class data of a class node: what its `classBox` shape draws (see [`ClassNodeData`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<ClassNodeData>,
    /// What a block's node shows (`crate::unified::embed`). Not part of `getData`.
    #[serde(skip)]
    pub block: Option<super::embed::Content>,

    /// The flowchart's default styling for common shapes.
    #[serde(skip)]
    pub flowchart_style: FlowchartStyle,

    /// The size the layout uses: the measured box of a leaf, ELK's size afterwards.
    #[serde(skip)]
    pub width: Option<f64>,
    /// See `width`.
    #[serde(skip)]
    pub height: Option<f64>,
    /// The center after layout.
    #[serde(skip)]
    pub x: Option<f64>,
    /// See `x`.
    #[serde(skip)]
    pub y: Option<f64>,
    /// The measured size of a subgraph's title.
    #[serde(skip)]
    pub label_bbox: Option<(f64, f64)>,
    /// The room the default rendering keeps beside the node for what it sets there after the layout
    /// (a state's note, a self-loop): boxes `(x, y, width, height)` from the node's top left
    /// corner. ELK takes them as labels without a placement, which the node's margins hold.
    #[serde(skip)]
    pub beside: Vec<(f64, f64, f64, f64)>,
    /// The size the default rendering gives the node at least, by its width class and the boxes
    /// in its line (`unified::size_classes`). Unlike `width`, it leaves the label's wrapping as it
    /// is.
    #[serde(skip)]
    pub size_floor: Option<(f64, f64)>,
    /// The most width a trapezoid or a parallelogram takes in a box of its own
    /// (`crate::flowchart::pilot`): its sides lean by less than half of its height for it.
    #[serde(skip)]
    pub widest: Option<f64>,
}

/// Styling that the flowchart assigns after resolving its graph.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FlowchartStyle {
    /// The shape's existing styling.
    #[default]
    Standard,
    /// A process rectangle.
    Process,
    /// A stadium without an incoming edge.
    Start,
    /// A stadium reached from another step.
    Terminal,
    /// A decision diamond.
    Decision,
    /// Any other shape of a flowchart, which shares the label size and the wrapping width.
    Other,
}

impl Node {
    /// How the label is read: its [`Node::label_type`], or plain text when
    /// [`Node::read_plain`] is set.
    #[must_use]
    pub fn label_reading(&self) -> LabelType {
        if self.read_plain {
            LabelType::Text
        } else {
            self.label_type
        }
    }

    /// Whether the node is drawn in the `neo` look.
    #[must_use]
    pub fn is_neo(&self) -> bool {
        self.look == "neo"
    }
}

/// What a class node carries beyond the common node fields (`classDb.ts` `getData`, which spreads
/// the DB's `ClassNode` into the node). The names are the reference's.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassNodeData {
    /// The row that names the class: the name, with the generic type written as `&lt;T&gt;`.
    pub text: String,
    /// The annotations; the box draws the first one.
    pub annotations: Vec<String>,
    /// The attributes, in source order.
    pub members: Vec<ClassMember>,
    /// The methods, in source order.
    pub methods: Vec<ClassMember>,
    /// The `style` and `cssClass` declarations of the class, in order.
    pub styles: Vec<String>,
    /// The class's parent namespace as the DB holds it (before the compact-mode redirection).
    pub parent: Option<String>,
    /// Whether a `callback` was set on the class.
    pub have_callback: Option<bool>,
}

/// An edge of the layout.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    /// The edge id: `L_<start>_<end>_<n>`, or the user's id.
    pub id: String,
    /// Whether the user gave the id.
    pub is_user_defined_id: bool,
    /// The start node, after redirection to a collapsed subgraph.
    pub start: String,
    /// The end node, after redirection to a collapsed subgraph.
    pub end: String,
    /// The arrow type of the link (`arrow_point`, `double_arrow_cross`, ...), `type` in the reference.
    #[serde(rename = "type")]
    pub edge_type: String,
    /// The label text; empty when there is none.
    pub label: String,
    /// How the label is written.
    pub label_type: LabelType,
    /// As [`Node::read_plain`]. Not part of `getData`.
    #[serde(skip)]
    pub read_plain: bool,
    /// The label position; `c`.
    pub labelpos: String,
    /// The stroke: `normal`, `thick`, `dotted` or `invisible`.
    pub thickness: String,
    /// The stroke again, as the reference's `pattern`.
    pub pattern: String,
    /// The minimum length.
    pub minlen: Option<u32>,
    /// The class attribute of the path.
    pub classes: String,
    /// The marker at the start: `none`, `arrow_point`, `arrow_circle`, `arrow_cross`, ...
    pub arrow_type_start: String,
    /// The marker at the end.
    pub arrow_type_end: String,
    /// The arrowhead style.
    pub arrowhead_style: String,
    /// The arrowhead (`normal` or `none`), set in prepare.
    #[serde(skip)]
    pub arrowhead: Option<String>,
    /// The declarations of the edge's classes.
    pub css_compiled_styles: Vec<String>,
    /// The label's style declarations.
    pub label_style: Vec<String>,
    /// The path's style declarations: `linkStyle default` first, then the edge's own.
    pub style: Vec<String>,
    /// The look.
    pub look: String,
    /// Whether the edge is animated.
    pub animate: Option<bool>,
    /// The animation speed.
    pub animation: Option<String>,
    /// The curve: the edge's interpolation or the default after `getData`; `rounded` or `linear`
    /// after layout.
    pub curve: Option<String>,
    /// The route already contains explicit cubic controls from a native layout.
    #[serde(skip)]
    pub cubic_route: bool,

    /// The label's measured width.
    #[serde(skip)]
    pub width: Option<f64>,
    /// The label's measured height.
    #[serde(skip)]
    pub height: Option<f64>,
    /// The start cardinality of a class relation (`startLabelRight`): empty when there is none.
    /// Left out of the other edges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_label_right: Option<String>,
    /// The end cardinality of a class relation (`endLabelLeft`). Left out of the other edges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_label_left: Option<String>,

    /// The label's center after layout.
    #[serde(skip)]
    pub x: Option<f64>,
    /// See `x`.
    #[serde(skip)]
    pub y: Option<f64>,
    /// The points of the path after layout, in absolute coordinates.
    #[serde(skip)]
    pub points: Vec<Point>,
    /// The terminal labels (cardinalities) of the edge, in the order `edges.js` records them
    /// (`terminalLabelSizes`). Only class relations have them.
    #[serde(skip)]
    pub terminals: Vec<Terminal>,
    /// The ports of the edge after layout: the first and last point ELK routed, before the edge is
    /// clipped at the outlines (`elkPorts`). Set when a terminal label has a center.
    #[serde(skip)]
    pub ports: Option<(Point, Point)>,
    /// Whether the start and the end of the path join a line that another edge of its merged group
    /// draws (`crate::flowchart::merge`): the path stops where the corner before that end ends, and
    /// the part of the route after it is not drawn.
    #[serde(skip)]
    pub joins: (bool, bool),
    /// The line the edge runs on together with other edges of its merged groups
    /// (`crate::flowchart::merge`), by number: the lead that draws the shared line and the members
    /// that join it have the same one.
    #[serde(skip)]
    pub line: Option<usize>,
}

impl Edge {
    /// As [`Node::label_reading`].
    #[must_use]
    pub fn label_reading(&self) -> LabelType {
        if self.read_plain {
            LabelType::Text
        } else {
            self.label_type
        }
    }
}

/// Which end of an edge a terminal label belongs to, and on which side of the line it sits
/// (`TerminalLabelKey`, `rendering-util/types.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalKey {
    /// The start, on the left of the direction of travel.
    StartLeft,
    /// The start, on the right of the direction of travel.
    StartRight,
    /// The end, on the left of the direction of travel.
    EndLeft,
    /// The end, on the right of the direction of travel.
    EndRight,
}

impl TerminalKey {
    /// Whether the label is at the start of the edge.
    #[must_use]
    pub fn at_start(self) -> bool {
        matches!(self, Self::StartLeft | Self::StartRight)
    }

    /// Whether the label is on the right of the direction of travel.
    #[must_use]
    pub fn on_right(self) -> bool {
        matches!(self, Self::StartRight | Self::EndRight)
    }
}

/// A terminal label: its text, its laid-out size (the text's box, unpadded), and its center once
/// the layout has placed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Terminal {
    /// The end and side.
    pub key: TerminalKey,
    /// The text.
    pub text: String,
    /// The laid-out label (its text box).
    pub label: crate::unified::label::LabelLayout,
    /// The width of the text's box.
    pub width: f64,
    /// The height of the text's box.
    pub height: f64,
    /// The center after layout, when ELK placed the label (`terminalLabelCenters`).
    pub centre: Option<Point>,
}
