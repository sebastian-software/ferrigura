//! Embedded diagrams: the diagrams that the blocks of a flowchart or a state diagram draw in their
//! nodes (`docs/decisions/0029-embedded-diagrams.md`).
//!
//! The facade draws each block's text as an SVG document of its own and hands it to the host in its
//! [`Section`](super::Section). Here the block's node takes the title and the size of the drawing
//! (`attach`), and the painter sets the drawing on an opaque panel inside the node's frame
//! (`paint`). A document scopes its rules with its id, and the host's id is above everything in
//! the host's document. So the drawings stand beside the host's own content, which moves into a
//! group of its own (`HOST_OPEN`) that the host's rules name (`scope`): no rule of the host
//! reaches an embedded diagram.

use std::collections::HashMap;
use std::sync::Arc;

use ferrigura_model::embed::EmbeddedDiagram;
use ferrigura_model::theme::ThemeTokens;

use super::data::{FlowchartStyle, LayoutData, Node};
use super::geom::BBox;
use super::label::LabelLayout;
use super::pipeline::PaintedParts;
use super::shapes::ShapeOutput;
use crate::context::ThemeView;
use crate::svg::{css_declaration_value, escape_into, push_number};

/// The shape name of a block's node. A text cannot name it: a shape name of a text has no capital.
pub(crate) const SHAPE: &str = "embeddedDiagram";

/// The room between the frame of a block and its panel.
pub(crate) const INSET: f64 = 8.0;

/// The room above and below the title of a block.
pub(crate) const TITLE_PADDING: f64 = 6.0;

/// The size of the panel of a block without a drawing.
const EMPTY: (f64, f64) = (120.0, 60.0);

/// Opens the group of the host's own content in a document that holds blocks.
pub(crate) const HOST_OPEN: &str = "<g class=\"host\">";

/// What a block of the host shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// The id of the block, which is the id of its node.
    pub id: String,
    /// What the node holds.
    pub content: Content,
}

/// The content of a block.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// The embedded diagram, drawn.
    Drawn(Arc<Drawing>),
    /// A folded block, which names the type of its diagram.
    Folded(String),
}

/// An SVG document to set into a host, at its natural size.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// The attributes of the root that stay, each with its leading space.
    attributes: String,
    /// What follows the root's start tag, its end tag included.
    content: String,
    /// The width of the view box.
    width: f64,
    /// The height of the view box.
    height: f64,
}

impl Drawing {
    /// Reads a document that a renderer of this crate wrote. `None` for a text that does not start
    /// with an `<svg>` tag with a view box.
    #[must_use]
    pub fn new(svg: &str) -> Option<Self> {
        let (tag, content) = svg.strip_prefix("<svg")?.split_once('>')?;
        let mut attributes = String::with_capacity(tag.len());
        let mut size = None;
        let mut rest = tag;
        // The renderers write `name="value"`, with the quotes of a value escaped.
        while let Some((name, after)) = rest.split_once("=\"") {
            let (value, after) = after.split_once('"')?;
            rest = after;
            match name.trim() {
                // The host's node gives the drawing its place and its size.
                "width" | "height" | "style" => continue,
                "viewBox" => {
                    let mut sides = value.split(' ').skip(2).map(str::parse::<f64>);
                    size = Some((sides.next()?.ok()?, sides.next()?.ok()?));
                }
                _ => {}
            }
            attributes.push_str(name);
            attributes.push_str("=\"");
            attributes.push_str(value);
            attributes.push('"');
        }
        let (width, height) = size?;
        Some(Self {
            attributes,
            content: content.to_owned(),
            width,
            height,
        })
    }

    /// Whether the drawing holds a link: a link around it would hold another link.
    fn has_links(&self) -> bool {
        self.content.contains("<a ")
    }

    /// Appends the drawing with its top left corner at `(x, y)`. `title` names it unless it has a
    /// title of its own.
    fn write(&self, out: &mut String, x: f64, y: f64, title: &str) {
        out.push_str("<svg");
        out.push_str(&self.attributes);
        for (name, value) in [
            ("x", x),
            ("y", y),
            ("width", self.width),
            ("height", self.height),
        ] {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            push_number(out, value);
            out.push('"');
        }
        if !title.is_empty() && !self.attributes.contains(" aria-labelledby=\"") {
            out.push_str(" aria-label=\"");
            escape_into(out, title);
            out.push('"');
        }
        out.push('>');
        out.push_str(&self.content);
    }
}

/// Gives the nodes of the blocks `embedded` their title, their shape and what they show.
pub(crate) fn attach(data: &mut LayoutData, embedded: &[EmbeddedDiagram], blocks: &[Block]) {
    let mut diagrams: HashMap<&str, &EmbeddedDiagram> = embedded
        .iter()
        .map(|diagram| (diagram.id.as_str(), diagram))
        .collect();
    let mut contents: HashMap<&str, &Content> = blocks
        .iter()
        .map(|block| (block.id.as_str(), &block.content))
        .collect();
    // A block without a node is hidden in a collapsed subgraph.
    for node in &mut data.nodes {
        let Some(diagram) = diagrams.remove(node.id.as_str()) else {
            continue;
        };
        node.shape = SHAPE.to_owned();
        node.label_type = diagram.label_type;
        node.label = if diagram.folded && diagram.title.is_empty() {
            // As a collapsed subgraph without a title, a folded block shows its id.
            diagram.id.clone()
        } else {
            diagram.title.clone()
        };
        node.description = None;
        node.min_width = None;
        node.flowchart_style = FlowchartStyle::Standard;
        node.block = contents.remove(diagram.id.as_str()).cloned();
    }
}

/// The height of the title's band at the top of a block's frame, for a title `height` high.
pub(crate) fn band(height: f64) -> f64 {
    if height > 0.0 {
        height + 2.0 * TITLE_PADDING
    } else {
        INSET
    }
}

/// The size of the drawing that a block's node holds.
pub(crate) fn content_size(node: &Node) -> (f64, f64) {
    match &node.block {
        Some(Content::Drawn(drawing)) => (drawing.width, drawing.height),
        _ => EMPTY,
    }
}

/// The panel inside the frame of a block, in the coordinates of the drawing.
fn panel(node: &Node, shape: &ShapeOutput) -> BBox {
    let frame = shape
        .element
        .translate(node.x.unwrap_or(0.0), node.y.unwrap_or(0.0));
    let title = shape.label.as_ref().map_or(0.0, |label| label.bbox.height);
    let band = band(title);
    BBox::new(
        frame.x + INSET,
        frame.y + band,
        frame.width - 2.0 * INSET,
        frame.height - band - INSET,
    )
}

/// The panel and the drawing of a block's node, which stand beside the host's own content; `None`
/// for a folded block. `link` is the start tag of the link around the node, which holds the drawing
/// as well unless that has links of its own.
pub(crate) fn paint(node: &Node, shape: &ShapeOutput, link: Option<&str>) -> Option<String> {
    let drawing = match &node.block {
        Some(Content::Folded(_)) => return None,
        Some(Content::Drawn(drawing)) => Some(drawing),
        None => None,
    };
    let link = link.filter(|_| !drawing.is_some_and(|drawing| drawing.has_links()));
    let panel = panel(node, shape);
    let mut out =
        String::with_capacity(256 + drawing.map_or(0, |drawing| drawing.content.len() + 256));
    out.push_str(link.unwrap_or_default());
    out.push_str("<g class=\"diagram-block\"><rect class=\"diagram-panel\"");
    for (name, value) in [
        ("x", panel.x),
        ("y", panel.y),
        ("width", panel.width),
        ("height", panel.height),
    ] {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        push_number(&mut out, value);
        out.push('"');
    }
    out.push_str("/>");
    if let Some(drawing) = drawing {
        drawing.write(
            &mut out,
            panel.x + (panel.width - drawing.width) / 2.0,
            panel.y + (panel.height - drawing.height) / 2.0,
            &shape.label.as_ref().map_or_else(String::new, plain_text),
        );
    }
    out.push_str("</g>");
    if link.is_some() {
        out.push_str("</a>");
    }
    Some(out)
}

/// The text of a label without its markup, its lines joined by spaces.
fn plain_text(label: &LabelLayout) -> String {
    let lines: Vec<String> = label
        .lines
        .iter()
        .map(|line| line.runs.iter().map(|run| run.text.as_str()).collect())
        .collect();
    lines.join(" ")
}

/// The style sheet of a document: `css`, or [`scope`] of it where the document holds blocks.
pub(crate) fn scoped(
    css: String,
    painted: &PaintedParts<'_>,
    svg_id: &str,
    theme: ThemeView<'_>,
) -> String {
    if painted.blocks.is_empty() {
        css
    } else {
        scope(&css, svg_id, theme)
    }
}

/// The style sheet of a host with blocks: the host's own rules reach only the host's group, and the
/// panels take the background of the theme. `css` is the complete sheet, escaped for XML.
fn scope(css: &str, svg_id: &str, theme: ThemeView<'_>) -> String {
    let id = format!("#{svg_id}");
    let mut out = String::with_capacity(css.len() + css.len() / 8 + 256);
    // The group rules that hold rules, such as `@media`, are the only place where a selector stands
    // inside braces. Every other brace opens declarations, whose values stay as they are.
    let mut groups = Vec::new();
    let mut from = 0;
    for (at, brace) in css.match_indices(['{', '}']) {
        let selecting = !groups.contains(&false);
        let text = &css[from..=at];
        if selecting && brace == "{" {
            write_selectors(&mut out, text, &id);
        } else {
            out.push_str(text);
        }
        if brace == "{" {
            groups.push(selecting && text.trim_start().starts_with("@media"));
        } else {
            groups.pop();
        }
        from = at + 1;
    }
    out.push_str(&css[from..]);

    let property = |tokens: &ThemeTokens, fallback: &str| {
        let background = tokens.embed_bkg.text().or_else(|| tokens.background.text());
        let background = background.as_deref().unwrap_or(fallback);
        format!(
            "{id}{{--diagramPanel:{};}}",
            css_declaration_value(background, fallback)
        )
    };
    let light = property(theme.light, "#ffffff");
    let panel = match theme.dark {
        Some(dark) => crate::scheme::both(&light, &property(dark, "#333333")),
        None => light,
    };
    crate::svg::css_text_into(&mut out, &panel);
    out.push_str(&id);
    out.push_str(" .diagram-panel{fill:var(--diagramPanel);stroke:none;}");
    out
}

/// Appends a list of selectors with the ones below the diagram's `id` moved below the host's group.
fn write_selectors(out: &mut String, selectors: &str, id: &str) {
    let mut rest = selectors;
    while let Some(at) = rest.find(id) {
        let end = at + id.len();
        out.push_str(&rest[..end]);
        rest = &rest[end..];
        if rest.starts_with(' ') {
            out.push_str("&gt;.host");
        }
    }
    out.push_str(rest);
}
