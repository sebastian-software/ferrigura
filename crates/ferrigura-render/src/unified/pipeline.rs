//! The steps of the unified renderer after a diagram's `getData`: the edge render data, the measure
//! step of `createGraphWithElements`, the elkjs graph and ELK Layered, the post-processing of the
//! result, and the paint of `paintLayoutData` (`rendering-util/render.ts`,
//! `layout-algorithms/common/index.ts`, `createGraph.ts` and `elk/render.ts`).
//!
//! A diagram on the unified renderer (flowchart, class, state, ER) builds its layout data, runs
//! [`measure`], [`lay_out`] and [`paint`], and writes the root `<svg>` around the painted groups,
//! with its own markers, style sheet and title.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use ferrigura_elk::json::JsonNode;
use ferrigura_model::flowchart::LabelType;

use crate::RenderError;
use crate::flowchart::merge::Group;
use crate::state::notes::is_connector;
use crate::unified::data::{Edge, LayoutData, Node};
use crate::unified::geom::BBox;
use crate::unified::label::{Anchor, LabelLayout};
use crate::unified::shapes::{self, ShapeInput, ShapeOutput};
use crate::unified::{Config, clusters, edges, elk_apply, elk_build, embed, loops, terminal};

/// The graph handed to ELK and the graph it returned, for tests and development probes
/// (`ferrigura::probes`).
#[derive(Debug, Clone)]
pub struct ElkStages {
    /// The input of the layout.
    pub input: JsonNode,
    /// The output of the layout.
    pub output: JsonNode,
}

/// The diagram after the measure step: the layout data with every size the layout needs, and
/// what was drawn to measure it.
#[derive(Debug, Clone)]
pub struct Measured {
    /// The layout data, with the sizes of the measure step and, after [`lay_out`], the positions.
    pub data: LayoutData,
    /// The shape of every leaf node, by id.
    pub shapes: HashMap<String, ShapeOutput>,
    /// The label of every edge that has one, by edge id.
    pub edge_labels: HashMap<String, LabelLayout>,
}

/// What [`paint`] drew: the groups below the root, the box they cover, and every label, so that
/// the caller can subset the fonts once for the whole diagram.
#[derive(Debug)]
pub struct Painted<'a> {
    /// `<g class="root">` with the clusters, the edge paths, the edge labels and the nodes.
    pub root: String,
    /// The markers in an edge's own color, which the reference appends after the root group.
    pub coloured_markers: String,
    /// Every box the painted elements cover: what `getBBox` of the svg gives, before the title.
    pub bounds: Option<BBox>,
    /// The cluster titles that were drawn.
    pub cluster_labels: Vec<LabelLayout>,
    /// The node and edge labels that were drawn.
    pub labels: Vec<&'a LabelLayout>,
    /// Whether a node is wrapped in a link, so that the root declares the `xlink` prefix.
    pub links: bool,
}

#[derive(Debug)]
pub(crate) struct RootParts {
    clusters: String,
    edge_paths: String,
    edge_labels: String,
    nodes: String,
    animation: String,
}

impl RootParts {
    pub(crate) fn slices(&self) -> [&str; 11] {
        [
            "<g class=\"root\"><g class=\"clusters\">",
            &self.clusters,
            "</g><g class=\"edges edgePaths\">",
            &self.edge_paths,
            "</g><g class=\"edgeLabels\">",
            &self.edge_labels,
            "</g><g class=\"nodes\">",
            &self.nodes,
            "</g>",
            &self.animation,
            "</g>",
        ]
    }
}

pub(crate) struct PaintedParts<'a> {
    pub root: RootParts,
    /// The panels and the drawings of the embedded diagrams, which stand beside the host's own
    /// content ([`embed`]).
    pub blocks: String,
    pub coloured_markers: String,
    pub bounds: Option<BBox>,
    pub cluster_labels: Vec<LabelLayout>,
    pub labels: Vec<&'a LabelLayout>,
    pub links: bool,
}

impl PaintedParts<'_> {
    pub(crate) fn all_labels(&self) -> impl Iterator<Item = &LabelLayout> {
        self.cluster_labels
            .iter()
            .chain(self.labels.iter().copied())
    }
}

pub(crate) struct SvgDocument<'a> {
    pub id: &'a str,
    pub svg_class: &'a str,
    pub aria_role_description: &'a str,
    pub acc_title: &'a str,
    pub acc_descr: &'a str,
    pub use_max_width: bool,
    pub view_x: f64,
    pub view_y: f64,
    pub view_width: f64,
    pub view_height: f64,
    pub style: &'a str,
    pub markers: &'a str,
    pub painted: &'a PaintedParts<'a>,
    pub title_svg: &'a str,
    pub defs: &'a str,
}

/// Assembles a complete unified SVG document in a single pre-sized buffer without intermediate
/// header, size-attribute, accessibility, or concatenated-root allocations.
pub(crate) fn assemble_svg(doc: &SvgDocument<'_>) -> String {
    let root_slices = doc.painted.root.slices();
    let root_len: usize = root_slices.iter().map(|s| s.len()).sum();
    let a11y_est = 96
        + doc.aria_role_description.len()
        + if doc.acc_title.is_empty() {
            0
        } else {
            64 + doc.id.len() * 2 + doc.acc_title.len()
        }
        + if doc.acc_descr.is_empty() {
            0
        } else {
            64 + doc.id.len() * 2 + doc.acc_descr.len()
        };
    let cap = 220
        + doc.id.len()
        + doc.svg_class.len()
        + a11y_est
        + doc.style.len()
        + doc.markers.len()
        + root_len
        + doc.painted.coloured_markers.len()
        + doc.painted.blocks.len()
        + doc.title_svg.len()
        + doc.defs.len();
    let mut svg = String::with_capacity(cap);
    svg.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\"");
    if doc.painted.links {
        svg.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    }
    svg.push_str(" id=\"");
    crate::svg::escape_into(&mut svg, doc.id);
    svg.push_str("\" ");
    if doc.use_max_width {
        svg.push_str("width=\"100%\" style=\"max-width: ");
        crate::svg::push_number(&mut svg, doc.view_width);
        svg.push_str("px;\"");
    } else {
        svg.push_str("height=\"");
        crate::svg::push_number(&mut svg, doc.view_height);
        svg.push_str("\" width=\"");
        crate::svg::push_number(&mut svg, doc.view_width);
        svg.push('"');
    }
    svg.push_str(" class=\"");
    svg.push_str(doc.svg_class);
    svg.push_str("\" viewBox=\"");
    crate::svg::push_number(&mut svg, doc.view_x);
    svg.push(' ');
    crate::svg::push_number(&mut svg, doc.view_y);
    svg.push(' ');
    crate::svg::push_number(&mut svg, doc.view_width);
    svg.push(' ');
    crate::svg::push_number(&mut svg, doc.view_height);
    svg.push('"');
    crate::a11y::push_root_attributes_into(
        &mut svg,
        doc.id,
        doc.aria_role_description,
        doc.acc_title,
        doc.acc_descr,
    );
    svg.push('>');
    crate::a11y::push_children_into(&mut svg, doc.id, doc.acc_title, doc.acc_descr);
    svg.push_str("<style>");
    svg.push_str(doc.style);
    svg.push_str("</style>");
    let hosts = !doc.painted.blocks.is_empty();
    if hosts {
        svg.push_str(embed::HOST_OPEN);
    }
    svg.push_str("<g>");
    svg.push_str(doc.markers);
    for slice in root_slices {
        svg.push_str(slice);
    }
    svg.push_str(&doc.painted.coloured_markers);
    svg.push_str("</g>");
    svg.push_str(doc.title_svg);
    svg.push_str(doc.defs);
    if hosts {
        svg.push_str("</g>");
        svg.push_str(&doc.painted.blocks);
    }
    svg.push_str("</svg>");
    svg
}

impl Painted<'_> {
    /// Every label that was drawn: the cluster titles, then the node and edge labels.
    pub fn all_labels(&self) -> impl Iterator<Item = &LabelLayout> {
        self.cluster_labels
            .iter()
            .chain(self.labels.iter().copied())
    }
}

/// The nearest `dir` of the node or one of its subgraphs, else the diagram's direction, as
/// `resolveNodeDir` in `createGraph.ts` finds it.
pub(crate) fn node_dir<'a>(
    data: &'a LayoutData,
    index: usize,
    by_id: &HashMap<&str, &'a Node>,
) -> Option<&'a str> {
    let mut current = Some(&data.nodes[index]);
    let mut seen = std::collections::HashSet::new();
    while let Some(node) = current {
        if let Some(dir) = node.dir.as_deref() {
            return Some(dir);
        }
        let parent = node.parent_id.as_deref()?;
        if !seen.insert(parent) {
            break;
        }
        current = by_id.get(parent).copied();
    }
    Some(data.direction.as_str()).filter(|dir| !dir.is_empty())
}

/// The anchor of a node's label: `anchor`, or the start for a `labelRect` and for a note of a
/// state or a class diagram.
fn label_anchor_of(node: &Node, config: &Config<'_>, anchor: Anchor) -> Anchor {
    if node.shape == "labelRect"
        || (node.shape == "note" && config.section.roles != crate::style::Roles::Flowchart)
    {
        Anchor::Start
    } else {
        anchor
    }
}

/// A node's label as it was laid out last, and the width it was wrapped at, where one was given.
/// The measure step draws a node again when it grows, around the same label unless the label wraps
/// at another width.
struct KeptLabel {
    wrap: Option<f64>,
    label: Option<LabelLayout>,
}

impl KeptLabel {
    /// The label of `node` wrapped at `wrap`: the kept one if it was, else laid out and kept. The
    /// layout does not depend on the node's `size_floor`.
    fn wrapped<'a>(
        kept: &'a mut Option<Self>,
        node: &Node,
        config: &Config<'_>,
        wrap: Option<f64>,
        anchor: Anchor,
    ) -> Result<Option<&'a LabelLayout>, RenderError> {
        if !kept
            .as_ref()
            .is_some_and(|kept| kept.wrap.map(f64::to_bits) == wrap.map(f64::to_bits))
        {
            let label = shapes::node_label(node, config, wrap, anchor)?;
            *kept = Some(Self { wrap, label });
        }
        Ok(kept.as_ref().and_then(|kept| kept.label.as_ref()))
    }
}

/// Draws a node's shape around its label, wrapped at `wrap` where given. The default rendering
/// gives a node room for the edges of its busiest side, `busiest`: it draws the shape again around
/// the same label with that length as its size along the side, and keeps the larger drawing. A node
/// that grows wider wraps its label again at the room inside it where that takes fewer lines. Returns
/// the drawing and the width the label wraps at, where one is set. `kept` holds the node's label
/// between its drawings.
#[allow(clippy::too_many_arguments)]
fn draw_measured(
    node: &Node,
    config: &Config<'_>,
    dir: Option<&str>,
    busiest: Option<(f64, bool)>,
    label_anchor: Anchor,
    wrap: Option<f64>,
    kept: &mut Option<KeptLabel>,
) -> Result<(ShapeOutput, Option<f64>), RenderError> {
    let label = KeptLabel::wrapped(kept, node, config, wrap, label_anchor)?;
    let shape = shapes::draw(&ShapeInput {
        node,
        label,
        config,
        dir,
    })?;
    let grows = !(config.section.roles == crate::style::Roles::State && shapes::is_choice(node));
    let mut grown = None;
    for (length, along_height) in busiest.into_iter().filter(|_| grows) {
        let current = if along_height {
            shape.bbox.height
        } else {
            shape.bbox.width
        };
        if length > current {
            let node = grown.get_or_insert_with(|| node.clone());
            if along_height {
                node.height = Some(length);
            } else {
                node.width = Some(length);
            }
        }
    }
    let Some(grown) = grown else {
        return Ok((shape, wrap));
    };
    // The label keeps its own wrap: the size along the side is room for the edges, which the
    // outline takes around the same label.
    let redrawn = shapes::draw(&ShapeInput {
        node: &grown,
        label,
        config,
        dir,
    })?;
    if redrawn.bbox.width * redrawn.bbox.height <= shape.bbox.width * shape.bbox.height {
        return Ok((shape, wrap));
    }
    // A node that grows wider wraps its label again at the room inside it where that takes fewer
    // lines, as a box of a wider width class does, and stays as wide as it grew.
    if let (Some(label), Some(length)) = (label, grown.width) {
        let drawn = shape
            .label
            .as_ref()
            .map_or(label.bbox.width, |drawn| drawn.bbox.width);
        let room = length - (shape.bbox.width - drawn);
        let relaid = shapes::node_label(node, config, Some(room), label_anchor)?;
        if let Some(relaid) = relaid.filter(|relaid| {
            relaid.lines.len() < label.lines.len() && relaid.bbox.width <= room + 0.5
        }) {
            let rewrapped = shapes::draw(&ShapeInput {
                node: &grown,
                label: Some(&relaid),
                config,
                dir,
            })?;
            if rewrapped.bbox.width <= redrawn.bbox.width + 0.5 {
                *kept = Some(KeptLabel {
                    wrap: Some(room),
                    label: Some(relaid),
                });
                return Ok((rewrapped, Some(room)));
            }
        }
    }
    Ok((redrawn, wrap))
}

/// For each node, the length its busiest side needs in the default rendering
/// ([`crate::style::side_length`]) and whether that side runs along the node's height: it does in
/// a layout from left to right, where edges meet the left and the right side, and it runs along
/// the width in a layout from top to bottom. The edges into a node meet one side and the edges out
/// of it the other; a self-loop is left out, and so is the edge `aside`, which meets its nodes on
/// another side (the edge back from a single retry, `flowchart::turns::retry_return`). The
/// edges of a merged group meet their side as one (`crate::flowchart::merge`).
fn busiest_sides(data: &LayoutData, aside: Option<usize>) -> Vec<(f64, bool)> {
    let by_id: HashMap<&str, &Node> = data
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut degrees: HashMap<&str, (usize, usize)> = HashMap::new();
    for (index, edge) in data.edges.iter().enumerate() {
        // The connector of a state's note is no transition: the note stands beside its state, and
        // its connector meets a side that no transition does.
        if edge.start == edge.end || is_connector(edge) || aside == Some(index) {
            continue;
        }
        degrees.entry(edge.start.as_str()).or_default().1 += 1;
        degrees.entry(edge.end.as_str()).or_default().0 += 1;
    }
    for group in &merged_groups(data) {
        let Some(degree) = degrees.get_mut(group.node.as_str()) else {
            continue;
        };
        let side = if group.incoming {
            &mut degree.0
        } else {
            &mut degree.1
        };
        *side -= group.edges.len() - 1;
    }
    data.nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let (into, out) = degrees.get(node.id.as_str()).copied().unwrap_or_default();
            // `node_dir` gives a node without a parent no direction; the diagram's is meant here.
            let direction = node_dir(data, index, &by_id).unwrap_or(data.direction.as_str());
            let along_height = matches!(direction, "LR" | "RL");
            (crate::style::side_length(into.max(out)), along_height)
        })
        .collect()
}

/// The groups of the edges that run together, none where the diagram's edges do not merge.
fn merged_groups(data: &LayoutData) -> Vec<Group> {
    if data.merge_edges {
        crate::flowchart::merge::groups(data)
    } else {
        Vec::new()
    }
}

/// Deepest container nesting accepted by the unified renderer and ELK layout pipeline.
///
/// Covers both syntactically nested blocks and hierarchies built indirectly via member references
/// (such as flowchart subgraphs listing another subgraph's ID).
pub(crate) const MAX_HIERARCHY_DEPTH: usize = 64;

/// Rejects container cycles and chains deeper than [`MAX_HIERARCHY_DEPTH`].
fn validate_hierarchy(data: &LayoutData) -> Result<(), RenderError> {
    let parent_by_id: HashMap<&str, &str> = data
        .nodes
        .iter()
        .filter_map(|node| Some((node.id.as_str(), node.parent_id.as_deref()?)))
        .collect();
    let mut seen = HashSet::new();
    for node in data.nodes.iter().filter(|node| node.parent_id.is_some()) {
        let mut depth = 0usize;
        let mut current = node.parent_id.as_deref();
        seen.clear();
        seen.insert(node.id.as_str());
        while let Some(parent) = current {
            if !seen.insert(parent) {
                return Err(RenderError::Layout(format!(
                    "diagram container {parent:?} is its own ancestor"
                )));
            }
            depth += 1;
            if depth > MAX_HIERARCHY_DEPTH {
                return Err(RenderError::Layout(format!(
                    "diagram container nesting exceeds {MAX_HIERARCHY_DEPTH} levels"
                )));
            }
            current = parent_by_id.get(parent).copied();
        }
    }
    Ok(())
}

/// The edge render data and the measure step of `createGraphWithElements`, for the layout data
/// of a diagram's `getData`, laid out by ELK. `config` gives the sections and the globals, and the
/// theme's tokens give the sizes.
///
/// # Errors
///
/// Returns an error if a default font cannot be read, a shape is unknown, or the container
/// hierarchy has a cycle or exceeds the supported depth limit.
pub fn measure(mut data: LayoutData, config: &Config<'_>) -> Result<Measured, RenderError> {
    validate_hierarchy(&data)?;
    edges::prepare(&mut data);

    // Direction is only consumed by fork/join shapes. Resolve those before mutating sizes,
    // building the parent index once instead of once per node.
    let directions = if data
        .nodes
        .iter()
        .any(|node| !node.is_group && shapes::uses_direction(node))
    {
        let by_id: HashMap<&str, &Node> = data
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();
        data.nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                (!node.is_group && shapes::uses_direction(node))
                    .then(|| node_dir(&data, index, &by_id).map(str::to_owned))
                    .flatten()
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let anchor = Anchor::Middle;
    // A mindmap's edges do not meet a side of a node in a bundle, so its nodes keep their size.
    let busiest = if data.diagram_type != crate::mindmap::data::DIAGRAM_TYPE {
        // The edge back from a single retry enters its node across the flow.
        let aside = (own_placement(config) && data.diagram_type == super::markers::FLOWCHART)
            .then(|| crate::flowchart::turns::retry_return(&data))
            .flatten();
        busiest_sides(&data, aside)
    } else {
        Vec::new()
    };
    let mut shapes = HashMap::new();
    // The sizes the nodes are given before they are measured, which their labels wrap at.
    let given: Vec<(Option<f64>, Option<f64>)> = data
        .nodes
        .iter()
        .map(|node| (node.width, node.height))
        .collect();
    // The width each node's label wraps at, where the default rendering sets one: a node that grows
    // wider for its edges or for its width class wraps its label again at its new width.
    let mut wraps: Vec<Option<f64>> = vec![None; data.nodes.len()];
    let mut kept: Vec<Option<KeptLabel>> = Vec::new();
    kept.resize_with(data.nodes.len(), || None);
    for index in 0..data.nodes.len() {
        // Set the type size before measuring so wrapping, routing and painting use the same face.
        let node = &mut data.nodes[index];
        use super::data::FlowchartStyle;
        if config.section.roles == crate::style::Roles::State
            && node.shape == "rect"
            && !node.is_group
            && !config.globals.theme_font_size_set
        {
            let size = if config.globals.font_size_set {
                config.globals.font_size
            } else {
                18.0
            };
            node.css_compiled_styles
                .insert(0, format!("font-size:{size}px"));
        }
        if node.flowchart_style != FlowchartStyle::Standard
            && config.theme.font_size.px() == Some(14.0)
        {
            let size = if node.flowchart_style == FlowchartStyle::Decision {
                14
            } else {
                18
            };
            node.css_compiled_styles
                .insert(0, format!("font-size:{size}px"));
            if !config.section.explicit_wrap
                && config.section.flowchart.wrapping_width == 120.0
                && node.wrapping_width.is_none()
            {
                // Process boxes and terminals have the same room for text. Let both
                // use one more width class before breaking a short phrase.
                node.wrapping_width = Some(match node.flowchart_style {
                    FlowchartStyle::Process | FlowchartStyle::Start | FlowchartStyle::Terminal => {
                        160.0 + super::size_classes::STEP
                    }
                    _ => 160.0,
                });
            }
        }
        let node = &data.nodes[index];
        if node.is_group {
            // ELK sizes a subgraph from its title, measured unwrapped unless it is Markdown. The
            // title's box is already a float32 value (`node_label`).
            let unwrapped = node.label_type != LabelType::Markdown;
            let width = unwrapped.then_some(f64::INFINITY);
            // `measureGroupLabel` gives a group without a label no size (`createGraph.ts` 56-58).
            let size = if node.label.is_empty() {
                (0.0, 0.0)
            } else {
                shapes::node_label(node, config, width, anchor)?
                    .map_or((0.0, 0.0), |label| (label.bbox.width, label.bbox.height))
            };
            // The title floor must include both insets before routing. Expanding only the
            // painted frame would leave the ends of its edges behind.
            if config.section.roles != crate::style::Roles::Class
                && size.0 > 0.0
                && !matches!(node.shape.as_str(), "noteGroup" | "divider")
            {
                data.nodes[index].padding =
                    node.padding.max(2.0 * crate::style::GROUP_SIDE_PADDING);
            }
            data.nodes[index].label_bbox = Some(size);
            continue;
        }
        // A `labelRect` is a label that the stylesheet does not center: its lines start at the
        // origin, and `labelRect.ts` moves the label by half its width (`shapes/rect.rs`). A note
        // of a state or a class diagram is a block of text, which the default rendering keeps at
        // the left.
        let label_anchor = label_anchor_of(node, config, anchor);
        let dir = directions.get(index).and_then(Option::as_deref);
        let (shape, wrap) = draw_measured(
            node,
            config,
            dir,
            busiest.get(index).copied(),
            label_anchor,
            None,
            &mut kept[index],
        )?;
        wraps[index] = wrap;
        let id = node.id.clone();
        // `insertMeasuredNode` takes the node's size from the `getBBox` of its group (createGraph.ts
        // 61-71, line 67), so it is a float32 value.
        let bbox = shape.bbox.browser();
        data.nodes[index].width = Some(bbox.width);
        data.nodes[index].height = Some(bbox.height);
        shapes.insert(id, shape);
    }

    let mut edge_labels = HashMap::new();
    let font_size = config.theme.font_size.px().unwrap_or(DEFAULT_FONT_SIZE);
    for edge in &mut data.edges {
        if let Some(label) = edges::label(edge, font_size, &config.fonts)? {
            let (mut width, height) = edges::label_size(&label);
            // Draw the label in a chip; give the layout the chip's width and the room around it.
            width += 2.0 * (crate::style::CHIP_PADDING + crate::style::CHIP_MARGIN);
            edge.width = Some(width);
            edge.height = Some(height);
            edge_labels.insert(edge.id.clone(), label);
        }
        edge.terminals = terminal::measure(edge, &config.fonts)?;
    }

    // The default rendering's width classes, the boxes in one line that share a size, and the
    // room of twins, which needs their labels' sizes: the nodes that take a larger size are drawn
    // again with it.
    // A node that grows wider wraps its label again at its new width where that takes fewer lines.
    let lines: Vec<usize> = data
        .nodes
        .iter()
        .map(|node| {
            shapes
                .get(&node.id)
                .and_then(|shape| shape.label.as_ref())
                .map_or(0, |label| label.lines.len())
        })
        .collect();
    let mut rewrap = |index: usize, width: f64| {
        let node = &data.nodes[index];
        let shape = shapes.get(&node.id)?;
        let label = shape.label.as_ref()?;
        let wrap = width - (shape.bbox.width - label.bbox.width);
        // A label of one line holds its whole text, so one that fits the new width stays as it is.
        if let [line] = &label.lines[..]
            && line.width <= wrap
        {
            return None;
        }
        let mut probe = node.clone();
        (probe.width, probe.height) = given[index];
        let label_anchor = label_anchor_of(&probe, config, anchor);
        let relaid = shapes::node_label(&probe, config, Some(wrap), label_anchor).ok()??;
        if relaid.bbox.height + 0.5 >= label.bbox.height || relaid.bbox.width > wrap + 0.5 {
            return None;
        }
        probe.size_floor = Some((width, 0.0));
        let dir = directions.get(index).and_then(Option::as_deref);
        let busy = busiest.get(index).copied();
        let lines = relaid.lines.len();
        let mut relaid = Some(KeptLabel {
            wrap: Some(wrap),
            label: Some(relaid),
        });
        let (redrawn, _) = draw_measured(
            &probe,
            config,
            dir,
            busy,
            label_anchor,
            Some(wrap),
            &mut relaid,
        )
        .ok()?;
        wraps[index] = Some(wrap);
        kept[index] = relaid;
        Some((redrawn.bbox.browser().height, lines))
    };
    // The label of twins wraps narrower where that keeps it within the sides of their nodes.
    let chrome = 2.0 * (crate::style::CHIP_PADDING + crate::style::CHIP_MARGIN);
    let mut wrap_label = |index: usize, width: f64| {
        let label =
            edges::label_wrapped(&data.edges[index], font_size, &config.fonts, width).ok()??;
        let (size, height) = edges::label_size(&label);
        Some((size + chrome, height, label.lines.len()))
    };
    let sizes = super::size_classes::floors(
        &data,
        config.section.roles,
        &lines,
        &mut rewrap,
        &mut wrap_label,
    );
    for &(index, width) in &sizes.label_wraps {
        let edge = &mut data.edges[index];
        if let Some(label) = edges::label_wrapped(edge, font_size, &config.fonts, width)? {
            let (size, height) = edges::label_size(&label);
            edge.width = Some(size + chrome);
            edge.height = Some(height);
            edge_labels.insert(edge.id.clone(), label);
        }
    }
    data.side_order = sizes.side_order;
    for (index, floor) in sizes.floors.into_iter().enumerate() {
        let Some(floor) = floor else {
            continue;
        };
        let mut node = data.nodes[index].clone();
        node.size_floor = Some(floor);
        (node.width, node.height) = given[index];
        let node = &node;
        let label_anchor = label_anchor_of(node, config, anchor);
        let dir = directions.get(index).and_then(Option::as_deref);
        let busy = busiest.get(index).copied();
        let (shape, _) = draw_measured(
            node,
            config,
            dir,
            busy,
            label_anchor,
            wraps[index],
            &mut kept[index],
        )?;
        let bbox = shape.bbox.browser();
        data.nodes[index].size_floor = Some(floor);
        data.nodes[index].width = Some(bbox.width);
        data.nodes[index].height = Some(bbox.height);
        shapes.insert(node.id.clone(), shape);
    }

    Ok(Measured {
        data,
        shapes,
        edge_labels,
    })
}

/// Lays the measured diagram out with ELK and applies the result.
///
/// # Errors
///
/// Returns an error if the layout fails.
pub fn lay_out(measured: &mut Measured, config: &Config<'_>) -> Result<ElkStages, RenderError> {
    validate_hierarchy(&measured.data)?;
    let merged = merged_groups(&measured.data);
    let elk = elk_build::build_for_layout(&measured.data, config, &merged);
    let layout = if own_placement(config) {
        ferrigura_elk::placement::layout_with(
            &elk.graph,
            false,
            crate::flowchart::placement::Axes {
                share_label_gap: matches!(
                    measured.data.diagram_type.as_str(),
                    super::markers::FLOWCHART | super::markers::ER | crate::state::DIAGRAM_TYPE
                ),
                prefer_forward: crate::flowchart::policy::reading_axis(&measured.data),
            },
        )
    } else {
        ferrigura_elk::elkjs_0_12::layout(&elk.graph, false)
    }
    .map_err(|error| RenderError::Layout(error.to_string()))?;
    let mut layout = layout;
    if measured.data.merge_edges {
        crate::flowchart::merge::restore_ends(&mut layout.graph, &measured.data, &merged);
    }
    apply_layout(measured, config, &layout.graph, &elk.state, &merged);
    Ok(ElkStages {
        input: elk.graph,
        output: layout.graph,
    })
}

/// Lays out a diagram without retaining diagnostic ELK stages.
pub(crate) fn lay_out_for_render(
    measured: &mut Measured,
    config: &Config<'_>,
) -> Result<(), RenderError> {
    if own_placement(config)
        && measured.data.diagram_type == super::markers::FLOWCHART
        && let Some(layout) = crate::flowchart::turns::retry_layout(measured, config)
    {
        measured.data = layout;
        return Ok(());
    }
    lay_out_adjusted(measured, config, &[], |_, _, _| true).map(|_| ())
}

/// Lays out a diagram as [`lay_out_for_render`] does, with a step of the caller's between ELK's
/// layout and its application: `adjust` gets ELK's result, the layout data and the side tables,
/// and may change all three; of the edges it only puts back ones it took out. When it returns
/// `false`, nothing is applied and the result is `false`; the caller then lays the diagram out
/// another way.
///
/// Self-loops stand beside their nodes ([`loops`]): a node whose loops cannot is laid out again
/// with its loops on the sides of the other direction, then with its loops where ELK puts them.
/// A decision whose loop stands at a side tip that a branch would leave from is laid out again
/// with its loops off the tips its branches need. The nodes of `reserved` have their boxes grown
/// for something of the caller's beside them already.
///
/// # Errors
///
/// Returns an error if the layout fails.
pub(crate) fn lay_out_adjusted(
    measured: &mut Measured,
    config: &Config<'_>,
    reserved: &[loops::Reserved],
    adjust: impl FnMut(&mut JsonNode, &mut LayoutData, &mut elk_build::ElkState) -> bool,
) -> Result<bool, RenderError> {
    let sizes = group_sizes(measured, config, reserved)?;
    lay_out_with_loops(measured, config, reserved, &sizes, adjust)
}

/// [`lay_out_adjusted`] in the default rendering, with the sizes of the groups with a loop given.
fn lay_out_with_loops(
    measured: &mut Measured,
    config: &Config<'_>,
    reserved: &[loops::Reserved],
    sizes: &HashMap<String, (f64, f64)>,
    mut adjust: impl FnMut(&mut JsonNode, &mut LayoutData, &mut elk_build::ElkState) -> bool,
) -> Result<bool, RenderError> {
    if !measured
        .data
        .edges
        .iter()
        .any(|edge| edge.start == edge.end)
    {
        return lay_out_once(measured, config, adjust);
    }
    let original = measured.data.clone();
    let (mut kept, mut turned) = (
        std::collections::HashSet::new(),
        std::collections::HashSet::new(),
    );
    let mut avoided = loops::Avoided::default();
    while let Some(beside) = loops::take_out(
        &mut measured.data,
        &kept,
        &turned,
        &avoided,
        reserved,
        sizes,
    ) {
        let mut failed = None;
        let laid = lay_out_once(measured, config, |graph, data, state| {
            if let Err(host) = beside.put_back(graph, data, state) {
                failed = Some(host);
                return false;
            }
            adjust(graph, data, state)
        })?;
        if laid {
            failed = beside.blocked(&measured.data);
            if failed.is_none() {
                // A decision's loop at a side tip that a branch would leave from moves off it.
                if !beside
                    .wanted(&measured.data)
                    .is_some_and(|(host, sides)| avoided.add(host, sides))
                {
                    return Ok(true);
                }
                measured.data.clone_from(&original);
                continue;
            }
        } else if failed.is_none() {
            // The caller's step declined the layout.
            return Ok(false);
        }
        measured.data.clone_from(&original);
        // A node whose loops do not fit tries the sides of the other direction, then keeps them
        // where ELK puts them.
        let Some(host) = failed else {
            break;
        };
        // A decision whose loops do not fit off its side tips keeps them where they stood first.
        if avoided.settle(&host) {
            continue;
        }
        if !turned.insert(host.clone()) && !kept.insert(host) {
            break;
        }
    }
    measured.data = original;
    lay_out_once(measured, config, adjust)
}

/// The sizes of the groups with a self-loop: a loop's room beside a group is a box at a fixed place
/// from the frame's corner, so it needs the frame's size before the layout. A first layout without
/// the loops of groups gives the size of each group that holds no other group with a loop; each
/// further layout, with the loops beside the groups of the sizes before, gives the next level, up to
/// the outermost groups.
fn group_sizes(
    measured: &Measured,
    config: &Config<'_>,
    reserved: &[loops::Reserved],
) -> Result<HashMap<String, (f64, f64)>, RenderError> {
    let looped: HashSet<String> = measured
        .data
        .edges
        .iter()
        .filter(|edge| edge.start == edge.end)
        .filter(|edge| {
            measured
                .data
                .nodes
                .iter()
                .any(|node| node.is_group && node.id == edge.start)
        })
        .map(|edge| edge.start.clone())
        .collect();
    if looped.is_empty() {
        return Ok(HashMap::new());
    }
    let sizes_of = |probe: &Measured| -> HashMap<String, (f64, f64)> {
        probe
            .data
            .nodes
            .iter()
            .filter(|node| looped.contains(&node.id))
            .filter_map(|node| Some((node.id.clone(), (node.width?, node.height?))))
            .collect()
    };
    let mut probe = measured.clone();
    probe
        .data
        .edges
        .retain(|edge| !(edge.start == edge.end && looped.contains(&edge.start)));
    lay_out_with_loops(&mut probe, config, reserved, &HashMap::new(), |_, _, _| {
        true
    })?;
    let mut sizes = sizes_of(&probe);
    for _ in 1..looped.len().min(MAX_HIERARCHY_DEPTH) {
        let mut probe = measured.clone();
        lay_out_with_loops(&mut probe, config, reserved, &sizes, |_, _, _| true)?;
        let next = sizes_of(&probe);
        if next == sizes {
            break;
        }
        sizes = next;
    }
    Ok(sizes)
}

/// One layout with the caller's step: see [`lay_out_adjusted`].
fn lay_out_once(
    measured: &mut Measured,
    config: &Config<'_>,
    adjust: impl FnOnce(&mut JsonNode, &mut LayoutData, &mut elk_build::ElkState) -> bool,
) -> Result<bool, RenderError> {
    validate_hierarchy(&measured.data)?;
    let merged = merged_groups(&measured.data);
    let elk = elk_build::build_for_layout(&measured.data, config, &merged);
    let mut graph = if own_placement(config) {
        ferrigura_elk::placement::layout_graph_with_owned(
            elk.graph,
            crate::flowchart::placement::Axes {
                share_label_gap: matches!(
                    measured.data.diagram_type.as_str(),
                    super::markers::FLOWCHART | super::markers::ER | crate::state::DIAGRAM_TYPE
                ),
                prefer_forward: crate::flowchart::policy::reading_axis(&measured.data),
            },
        )
    } else {
        ferrigura_elk::elkjs_0_12::layout_graph_owned(elk.graph)
    }
    .map_err(|error| RenderError::Layout(error.to_string()))?;
    if measured.data.merge_edges {
        crate::flowchart::merge::restore_ends(&mut graph, &measured.data, &merged);
    }
    let mut state = elk.state;
    let laid_out = measured.data.edges.len();
    if !adjust(&mut graph, &mut measured.data, &mut state) {
        return Ok(false);
    }
    // The step may put edges back that the layout ran without, which moves the others.
    let merged = if measured.data.edges.len() == laid_out {
        merged
    } else {
        merged_groups(&measured.data)
    };
    apply_layout(measured, config, &graph, &state, &merged);
    Ok(true)
}

/// Whether the layout runs with our own node placement, on the layers and the order ELK decided
/// (`crate::flowchart::placement`): enabled unless the configuration names a placement strategy,
/// which is the user's choice. The axes use the 0.9.3 port order: the center ports determine which
/// edges can run straight.
fn own_placement(config: &Config<'_>) -> bool {
    config.section.elk.node_placement_strategy.is_none()
}

fn apply_layout(
    measured: &mut Measured,
    config: &Config<'_>,
    graph: &JsonNode,
    state: &elk_build::ElkState,
    merged: &[Group],
) {
    let crossing = |id: &str, node, probe| {
        measured
            .shapes
            .get(id)
            .map(|shape| shape.intersect.intersect(node, probe))
    };
    elk_apply::apply_with_crossing(
        &mut measured.data,
        graph,
        state,
        &crossing,
        config.section.elk.straighten_edges,
    );
    // Take the branch of a decision or a choice to a node beside it out of the side tip.
    crate::flowchart::turns::side_exits(&mut measured.data);
    let class = measured.data.diagram_type == super::markers::CLASS;
    // The tree reads where the other edges meet a class, so it comes before they are joined.
    if class {
        crate::class::tree::merge_generalizations(&mut measured.data.edges, &measured.data.nodes);
    }
    // The edges of a merged group draw the line they share once.
    if measured.data.merge_edges {
        crate::flowchart::merge::join(&mut measured.data.edges, merged);
    }
    // A class relation's cardinalities stand beside its ends.
    if class {
        super::terminal::place_beside_ends(&mut measured.data.edges, &measured.data.nodes);
    }
}

/// Which accessibility elements (`<title>`, `<desc>`) the caller emits on the root `<svg>`.
#[derive(Clone, Copy, Default)]
pub(crate) struct A11yIds {
    pub(crate) title: bool,
    pub(crate) description: bool,
}

/// Paints a laid-out diagram in the order of `paintLayoutData`: the clusters in the order
/// `orderNodesForElkPaint` left, then the nodes as the measure step inserted them, then the edges
/// and their labels. `id` is the diagram's id, which prefixes every DOM id.
///
/// # Errors
///
/// Returns an error if a default font cannot be read.
pub fn paint<'a>(
    measured: &'a Measured,
    id: &str,
    config: &Config<'_>,
) -> Result<Painted<'a>, RenderError> {
    paint_for_diagram(measured, id, config, A11yIds::default())
}

pub(crate) fn paint_for_diagram<'a>(
    measured: &'a Measured,
    id: &str,
    config: &Config<'_>,
    a11y: A11yIds,
) -> Result<Painted<'a>, RenderError> {
    let parts = paint_with_animation(measured, id, config, None, a11y)?;
    Ok(Painted {
        root: parts.root.slices().concat(),
        coloured_markers: parts.coloured_markers,
        bounds: parts.bounds,
        cluster_labels: parts.cluster_labels,
        labels: parts.labels,
        links: parts.links,
    })
}

/// Applies XML 1.0 attribute-value whitespace normalization (`\r\n`, `\t`, `\n`, `\r` -> `' '`)
/// and [`crate::svg::escape`]'s invalid-XML-character replacement (`!is_xml_char` -> U+FFFD).
pub(crate) fn canonical_xml_attr(raw: &str) -> Cow<'_, str> {
    if !raw
        .chars()
        .any(|ch| matches!(ch, '\t' | '\n' | '\r') || !crate::svg::is_xml_char(ch))
    {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\t' | '\n' => out.push(' '),
            other if !crate::svg::is_xml_char(other) => out.push('\u{fffd}'),
            other => out.push(other),
        }
    }
    Cow::Owned(out)
}

/// Resolves Mermaid entity placeholders once and applies [`canonical_xml_attr`] so collision
/// checks, emitted IDs, and fragment links agree with the serialized XML parser values.
pub(crate) fn canonical_attr_id(raw: &str) -> String {
    let resolved = ferrigura_syntax::url::resolve_url_entity_placeholders(raw);
    canonical_xml_attr(resolved.as_ref()).into_owned()
}

/// Whether a raw node or edge ID contains a Mermaid entity placeholder, XML-normalizable
/// whitespace, or a character that XML 1.0 replaces with U+FFFD.
pub(crate) fn needs_id_normalization(raw: &str) -> bool {
    // Printable ASCII, as most ids are, holds neither a placeholder nor a control character.
    if raw.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
        return false;
    }
    raw.contains("ﬂ°")
        || raw.contains("¶ß")
        || raw
            .chars()
            .any(|ch| matches!(ch, '\t' | '\n' | '\r') || !crate::svg::is_xml_char(ch))
}

/// Optional renderer-owned SVG IDs actually emitted for the current render.
#[derive(Clone, Copy)]
pub(crate) struct ReservedDefs {
    pub(crate) label_gaps: bool,
    pub(crate) a11y_title: bool,
    pub(crate) a11y_desc: bool,
}

/// Checks whether `{a}-{b} == {prefix}{suffix}` without allocating.
fn matches_prefixed(a: &str, b: &str, prefix: &str, suffix: &str) -> bool {
    a.len() + 1 + b.len() == prefix.len() + suffix.len()
        && a.bytes()
            .chain(std::iter::once(b'-'))
            .chain(b.bytes())
            .eq(prefix.bytes().chain(suffix.bytes()))
}

/// Whether `candidate` matches an SVG ID generated by the unified renderer for the current render
/// (root `<svg>`, emitted accessibility `<title>`/`<desc>`, shadow `<filter>`s, and optional
/// `<linearGradient>` or label-gap `<mask>` definitions).
fn is_renderer_owned_id(candidate: &str, canonical_svg_id: &str, defs: ReservedDefs) -> bool {
    if candidate == canonical_svg_id
        || (defs.a11y_title && candidate.strip_prefix("chart-title-") == Some(canonical_svg_id))
        || (defs.a11y_desc && candidate.strip_prefix("chart-desc-") == Some(canonical_svg_id))
    {
        return true;
    }
    let Some(suffix) = candidate
        .strip_prefix(canonical_svg_id)
        .and_then(|rest| rest.strip_prefix('-'))
    else {
        return false;
    };
    is_renderer_owned_suffix(suffix, defs)
}

/// Whether the local part after `{svg_id}-` matches a renderer-owned definition ID emitted by the
/// current render.
fn is_renderer_owned_suffix(suffix: &str, defs: ReservedDefs) -> bool {
    match suffix {
        "drop-shadow" | "drop-shadow-small" => true,
        "label-gaps" => defs.label_gaps,
        _ => false,
    }
}

/// Whether `{canonical_svg_id}-{local}` collides with a renderer-owned ID emitted by the current
/// render, checked without allocating.
fn is_renderer_owned_local(local: &str, canonical_svg_id: &str, defs: ReservedDefs) -> bool {
    is_renderer_owned_suffix(local, defs)
        || (defs.a11y_title
            && matches_prefixed(canonical_svg_id, local, "chart-title-", canonical_svg_id))
        || (defs.a11y_desc
            && matches_prefixed(canonical_svg_id, local, "chart-desc-", canonical_svg_id))
}

/// Serializes a canonical DOM ID as a same-document URL fragment (`#...`), percent-encoding `%`
/// and the WHATWG URL fragment percent-encode set (C0 controls, space, `"`, `<`, `>`, `` ` ``,
/// DEL, and non-ASCII UTF-8 bytes) so URL parsing preserves trailing spaces and percent-decoding
/// recovers the exact DOM ID.
pub(crate) fn format_fragment_url(id: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(1 + id.len());
    out.push('#');
    for byte in id.bytes() {
        if byte <= 0x20 || matches!(byte, b'"' | b'%' | b'<' | b'>' | b'`') || byte >= 0x7F {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        } else {
            out.push(byte as char);
        }
    }
    out
}

/// Percent-encodes a resolved SVG element ID for use as a `#fragment` URL, checking whether the
/// default percent-encoded spelling would collide with another emitted DOM ID via HTML's
/// exact-match-first fragment lookup (for example `graph-G%41` -> `#graph-G%2541` when
/// `graph-G%2541` also exists). When it would, percent-encodes an additional byte so HTML falls
/// through to percent decoding and resolves to `id`.
pub(crate) fn format_fragment_url_for(id: &str, element_owned: &HashSet<String>) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let default = format_fragment_url(id);
    if &default[1..] == id || !element_owned.contains(&default[1..]) {
        return default;
    }
    let bytes = id.as_bytes();
    for extra in 0..bytes.len() {
        let mut candidate = String::with_capacity(default.len() + 2);
        for (idx, &byte) in bytes.iter().enumerate() {
            let must_encode = idx == extra
                || byte <= 0x20
                || matches!(byte, b'"' | b'%' | b'<' | b'>' | b'`')
                || byte >= 0x7F;
            if must_encode {
                candidate.push('%');
                candidate.push(HEX[(byte >> 4) as usize] as char);
                candidate.push(HEX[(byte & 0x0F) as usize] as char);
            } else {
                candidate.push(byte as char);
            }
        }
        if !element_owned.contains(&candidate) {
            return format!("#{candidate}");
        }
    }
    let mut all = String::with_capacity(1 + bytes.len() * 3);
    all.push('#');
    for &byte in bytes {
        all.push('%');
        all.push(HEX[(byte >> 4) as usize] as char);
        all.push(HEX[(byte & 0x0F) as usize] as char);
    }
    all
}

/// Percent-decodes valid `%XX` octets in a URL fragment into UTF-8 while keeping literal UTF-8
/// bytes intact. Returns `None` if the decoded bytes are not valid UTF-8.
pub(crate) fn percent_decode_fragment(fragment: &str) -> Option<String> {
    let bytes = fragment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[index + 1] as char).to_digit(16),
                (bytes[index + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).ok()
}

/// Strips a leading `#` fragment marker (after trimming leading/trailing C0 controls and ASCII
/// spaces, matching URL parsing), including when the marker itself was encoded as a Mermaid entity
/// placeholder (such as `#35;` -> `ﬂ°°35¶ß` or `#num;` -> `ﬂ°num¶ß`), returning the raw fragment
/// body without decoding the target ID.
pub(crate) fn strip_fragment_marker(raw_link: &str) -> Option<&str> {
    let trimmed = raw_link.trim_matches(|ch: char| ch <= ' ');
    if let Some(rest) = trimmed.strip_prefix('#') {
        return Some(rest);
    }
    if (trimmed.starts_with("ﬂ°") || trimmed.starts_with("&ﬂ°"))
        && let Some(close) = trimmed.find("¶ß")
    {
        let end = close + "¶ß".len();
        if ferrigura_syntax::url::resolve_url_entity_placeholders(&trimmed[..end]) == "#" {
            return Some(&trimmed[end..]);
        }
    }
    None
}

/// Pre-resolved, XML-normalized, collision-free DOM and edge IDs for one unified render pass.
struct ResolvedDomIds {
    nodes: Vec<String>,
    edge_ids: Vec<String>,
    edge_path_ids: Vec<String>,
    element_owned: HashSet<String>,
    remapped_fragments: HashMap<String, String>,
}

impl ResolvedDomIds {
    /// Looks up the remapped fragment URL for `raw_link`, matching its percent-decoded fragment
    /// target first (so `#graph-classId-A%20B#45;C` targets `A B-C` — whether `A B-C` was
    /// remapped or kept unchanged — rather than a literal `A%20B-C`), then falling back to its
    /// raw spelling. Also recognizes entity-encoded leading `#` markers (such as `#35;`) and
    /// ignores leading/trailing URL whitespace (C0 controls and ASCII space).
    fn remap_fragment(&self, raw_link: &str) -> Option<Cow<'_, str>> {
        let trimmed = raw_link.trim_matches(|ch: char| ch <= ' ');
        let fragment = strip_fragment_marker(trimmed)?;
        // Per the HTML fragment algorithm, an exact emitted DOM ID takes precedence over
        // percent-decoded aliases (e.g. `#graph-Foo%41` stays on `Foo%41` when both `Foo%41` and
        // `FooA` exist).
        if self.element_owned.contains(fragment) {
            return None;
        }
        if fragment.contains('%')
            && let Some(decoded) = percent_decode_fragment(fragment)
        {
            if self.element_owned.contains(&decoded) {
                // If the original fragment has no Mermaid entity placeholders, it already
                // resolves directly to `decoded` via HTML's percent-decoding step without risking
                // a rewrite collision with another emitted ID (e.g. `#graph-%47%2541` ->
                // `graph-G%41` when `graph-G%2541` also exists).
                if !fragment.contains("ﬂ°") && !fragment.contains("¶ß") {
                    return None;
                }
                return Some(Cow::Owned(format_fragment_url_for(
                    &decoded,
                    &self.element_owned,
                )));
            }
            if let Some(target_id) = self.remapped_fragments.get(&format!("#{decoded}")) {
                return Some(Cow::Owned(format_fragment_url_for(
                    target_id,
                    &self.element_owned,
                )));
            }
            let resolved_decoded = ferrigura_syntax::url::resolve_url_entity_placeholders(&decoded);
            let resolved_target = canonical_xml_attr(resolved_decoded.as_ref());
            if self.element_owned.contains(resolved_target.as_ref()) {
                return Some(Cow::Owned(format_fragment_url_for(
                    resolved_target.as_ref(),
                    &self.element_owned,
                )));
            }
        }
        if let Some(target_id) = if trimmed.starts_with('#') {
            self.remapped_fragments.get(trimmed)
        } else {
            self.remapped_fragments.get(&format!("#{fragment}"))
        } {
            return Some(Cow::Owned(format_fragment_url_for(
                target_id,
                &self.element_owned,
            )));
        }
        let resolved_fragment = ferrigura_syntax::url::resolve_url_entity_placeholders(fragment);
        let resolved_target = canonical_xml_attr(resolved_fragment.as_ref());
        if resolved_target.as_ref() != fragment
            && self.element_owned.contains(resolved_target.as_ref())
        {
            return Some(Cow::Owned(format_fragment_url_for(
                resolved_target.as_ref(),
                &self.element_owned,
            )));
        }
        None
    }

    /// Resolves and disambiguates node/cluster DOM IDs and edge IDs across the entire diagram in a
    /// single pass, reserving unchanged IDs before assigning decoded IDs so declaration order
    /// cannot steal an existing literal ID. Returns `None` without allocating when no ID contains
    /// a Mermaid entity placeholder, XML-normalizable whitespace, invalid XML control characters,
    /// or a collision with a renderer-owned SVG ID emitted by this render.
    fn resolve(data: &LayoutData, svg_id: &str, defs: ReservedDefs) -> Option<Self> {
        let canonical_svg_id = canonical_xml_attr(svg_id);
        let has_literal_collision = || {
            let mut local_seen: HashSet<&str> =
                HashSet::with_capacity(data.nodes.len() + data.edges.len());
            for node in &data.nodes {
                if !local_seen.insert(node.dom_id.as_str()) {
                    return true;
                }
            }
            for edge in &data.edges {
                if !local_seen.insert(edge.id.as_str()) {
                    return true;
                }
            }
            false
        };
        let needs_pass = canonical_svg_id != svg_id
            || data.nodes.iter().any(|node| {
                needs_id_normalization(&node.dom_id)
                    || is_renderer_owned_local(&node.dom_id, &canonical_svg_id, defs)
                    || node.link.as_deref().is_some_and(|link| {
                        strip_fragment_marker(link).is_some_and(|fragment| {
                            fragment.contains('%') || needs_id_normalization(fragment)
                        })
                    })
            })
            || data.edges.iter().any(|edge| {
                needs_id_normalization(&edge.id)
                    || is_renderer_owned_local(&edge.id, &canonical_svg_id, defs)
            })
            || has_literal_collision();
        if !needs_pass {
            return None;
        }

        let mut reserved: HashSet<String> =
            HashSet::with_capacity(data.nodes.len() + data.edges.len());
        let mut node_plans = Vec::with_capacity(data.nodes.len());
        for node in &data.nodes {
            let had_placeholder = node.dom_id.contains("ﬂ°") || node.dom_id.contains("¶ß");
            let canonical_local = canonical_attr_id(&node.dom_id);
            let canonical_full = format!("{canonical_svg_id}-{canonical_local}");
            let unchanged =
                !had_placeholder && canonical_local == node.dom_id && canonical_svg_id == svg_id;
            reserved.insert(canonical_full.clone());
            node_plans.push((had_placeholder, canonical_local, canonical_full, unchanged));
        }

        let mut edge_plans = Vec::with_capacity(data.edges.len());
        for edge in &data.edges {
            let had_placeholder = edge.id.contains("ﬂ°") || edge.id.contains("¶ß");
            let canonical_local = canonical_attr_id(&edge.id);
            let canonical_full = format!("{canonical_svg_id}-{canonical_local}");
            let unchanged =
                !had_placeholder && canonical_local == edge.id && canonical_svg_id == svg_id;
            reserved.insert(canonical_full.clone());
            edge_plans.push((had_placeholder, canonical_local, canonical_full, unchanged));
        }

        // Pass 1: claim unchanged literal IDs first so an earlier decoded/normalized ID cannot
        // steal an existing element's ID and break external selectors or links.
        let mut seen: HashSet<String> = HashSet::with_capacity(reserved.len());
        let mut element_owned: HashSet<String> = HashSet::with_capacity(reserved.len());
        let mut node_claimed = vec![false; node_plans.len()];
        for (index, (_, _, canonical_full, unchanged)) in node_plans.iter().enumerate() {
            if *unchanged
                && !is_renderer_owned_id(canonical_full, &canonical_svg_id, defs)
                && seen.insert(canonical_full.clone())
            {
                element_owned.insert(canonical_full.clone());
                node_claimed[index] = true;
            }
        }
        let mut edge_claimed = vec![false; edge_plans.len()];
        for (index, (_, _, canonical_full, unchanged)) in edge_plans.iter().enumerate() {
            if *unchanged
                && !is_renderer_owned_id(canonical_full, &canonical_svg_id, defs)
                && seen.insert(canonical_full.clone())
            {
                element_owned.insert(canonical_full.clone());
                edge_claimed[index] = true;
            }
        }

        let mut next_suffix: HashMap<String, usize> = HashMap::new();
        let mut remapped_fragments: HashMap<String, String> = HashMap::new();

        // Pass 2: assign decoded, normalized, and colliding IDs.
        let mut nodes = Vec::with_capacity(data.nodes.len());
        for (index, (had_placeholder, canonical_local, canonical_full, _)) in
            node_plans.into_iter().enumerate()
        {
            let node = &data.nodes[index];
            if node_claimed[index] {
                nodes.push(node.dom_id.clone());
                continue;
            }
            let canonical_differs = canonical_local != node.dom_id;
            let collided = is_renderer_owned_id(&canonical_full, &canonical_svg_id, defs)
                || !seen.insert(canonical_full.clone());
            let final_local = if !collided {
                element_owned.insert(canonical_full.clone());
                canonical_local
            } else {
                let suffix = next_suffix.entry(canonical_full.clone()).or_insert(1);
                loop {
                    let candidate_local = format!("{canonical_local}-{}", *suffix);
                    let candidate_full = format!("{canonical_svg_id}-{candidate_local}");
                    *suffix += 1;
                    if !is_renderer_owned_id(&candidate_full, &canonical_svg_id, defs)
                        && !reserved.contains(&candidate_full)
                        && seen.insert(candidate_full.clone())
                    {
                        element_owned.insert(candidate_full);
                        break candidate_local;
                    }
                }
            };
            let normalized_changed =
                had_placeholder || final_local != node.dom_id || canonical_svg_id != svg_id;
            let raw_distinct_from_owner = had_placeholder
                || canonical_differs
                || canonical_svg_id != svg_id
                || !element_owned.contains(&canonical_full);
            if normalized_changed && raw_distinct_from_owner {
                let target_id = format!("{canonical_svg_id}-{final_local}");
                remapped_fragments
                    .entry(format!("#{svg_id}-{}", node.dom_id))
                    .or_insert(target_id);
            }
            if collided || had_placeholder {
                nodes.push(final_local);
            } else {
                nodes.push(node.dom_id.clone());
            }
        }

        let mut edge_ids = Vec::with_capacity(data.edges.len());
        let mut edge_path_ids = Vec::with_capacity(data.edges.len());
        for (index, (had_placeholder, canonical_local, canonical_full, _)) in
            edge_plans.into_iter().enumerate()
        {
            let edge = &data.edges[index];
            let raw_path = format!("{svg_id}-{}", edge.id);
            if edge_claimed[index] {
                edge_path_ids.push(raw_path);
                if had_placeholder {
                    edge_ids.push(canonical_local);
                } else {
                    edge_ids.push(edge.id.clone());
                }
                continue;
            }
            let canonical_differs = canonical_local != edge.id;
            let collided = is_renderer_owned_id(&canonical_full, &canonical_svg_id, defs)
                || !seen.insert(canonical_full.clone());
            let final_local = if !collided {
                element_owned.insert(canonical_full.clone());
                canonical_local.clone()
            } else {
                let suffix = next_suffix.entry(canonical_full.clone()).or_insert(1);
                loop {
                    let candidate_local = format!("{canonical_local}-{}", *suffix);
                    let candidate_full = format!("{canonical_svg_id}-{candidate_local}");
                    *suffix += 1;
                    if !is_renderer_owned_id(&candidate_full, &canonical_svg_id, defs)
                        && !reserved.contains(&candidate_full)
                        && seen.insert(candidate_full.clone())
                    {
                        element_owned.insert(candidate_full);
                        break candidate_local;
                    }
                }
            };
            let normalized_changed =
                had_placeholder || final_local != edge.id || canonical_svg_id != svg_id;
            let raw_distinct_from_owner = had_placeholder
                || canonical_differs
                || canonical_svg_id != svg_id
                || !element_owned.contains(&canonical_full);
            if normalized_changed && raw_distinct_from_owner {
                let target_id = format!("{canonical_svg_id}-{final_local}");
                remapped_fragments
                    .entry(format!("#{raw_path}"))
                    .or_insert(target_id);
            }
            if collided || had_placeholder {
                edge_path_ids.push(format!("{svg_id}-{final_local}"));
            } else {
                edge_path_ids.push(raw_path);
            }
            // Keep the logical edge `data-id` stable when only the SVG `<path id>` was suffixed
            // to resolve a collision (matching the patched reference's `data-id` contract).
            if had_placeholder {
                edge_ids.push(canonical_local);
            } else {
                edge_ids.push(edge.id.clone());
            }
        }

        Some(Self {
            nodes,
            edge_ids,
            edge_path_ids,
            element_owned,
            remapped_fragments,
        })
    }
}

pub(crate) fn paint_with_animation<'a>(
    measured: &'a Measured,
    id: &str,
    config: &Config<'_>,
    animation: Option<crate::animation::Animation>,
    a11y: A11yIds,
) -> Result<PaintedParts<'a>, RenderError> {
    let data = &measured.data;
    let reserved_defs = ReservedDefs {
        label_gaps: data
            .nodes
            .iter()
            .any(|node| node.is_group && !node.label.is_empty())
            || data.edges.iter().any(|edge| {
                measured
                    .edge_labels
                    .get(&edge.id)
                    .is_some_and(|label| label.background.is_some())
            }),
        a11y_title: a11y.title,
        a11y_desc: a11y.description,
    };
    let resolved_ids = ResolvedDomIds::resolve(data, id, reserved_defs);
    let mut bounds: Option<BBox> = None;
    let mut labels: Vec<&LabelLayout> = Vec::new();

    let mut label_gaps: Vec<BBox> = Vec::new();
    let mut clusters = String::new();
    let mut painted_clusters = Vec::new();
    for (index, node) in data
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.is_group)
    {
        // `render` prefixes every node's DOM id with the diagram's id before the layout runs.
        let dom_id = resolved_ids
            .as_ref()
            .map_or(node.dom_id.as_str(), |ids| ids.nodes[index].as_str());
        let prefixed = Node {
            dom_id: format!("{id}-{dom_id}"),
            ..node.clone()
        };
        let cluster = clusters::paint_among(&prefixed, config, &data.edges)?;
        // The frame of an empty subgraph has no height: an unrendered rect, which `getBBox` leaves
        // out of the drawing's box. Its title is text and counts.
        if !cluster.bbox.is_empty() {
            cover(&mut bounds, cluster.bbox);
        }
        if !cluster.title_box.is_empty() {
            cover(&mut bounds, cluster.title_box);
            if config.section.roles != crate::style::Roles::Class
                && let Some(gap) = clusters::title_gap(cluster.title_box, &data.edges)
            {
                label_gaps.push(gap);
            }
        }
        clusters.push_str(&cluster.svg);
        painted_clusters.push(cluster);
    }

    let mut nodes = String::with_capacity(data.nodes.len() * 512);
    let mut node_parts = Vec::new();
    let mut blocks = String::new();
    let mut block_parts = Vec::new();
    let mut links = false;
    let loose = config.globals.security_level == "loose";
    for (index, node) in data
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.is_group)
    {
        let Some(shape) = measured.shapes.get(&node.id) else {
            continue;
        };
        links |= node.link.is_some();
        let (x, y) = (node.x.unwrap_or(0.0), node.y.unwrap_or(0.0));
        cover(&mut bounds, shape.bbox.translate(x, y));
        // A state diagram's links are written after its render (`LinkForm::PostRender`).
        let link_form = if data.diagram_type == crate::state::DIAGRAM_TYPE {
            shapes::LinkForm::PostRender
        } else {
            shapes::LinkForm::Flowchart
        };
        let dom_id = resolved_ids
            .as_ref()
            .map_or(node.dom_id.as_str(), |ids| ids.nodes[index].as_str());
        let remapped_link = resolved_ids.as_ref().and_then(|ids| {
            node.link
                .as_deref()
                .and_then(|link| ids.remap_fragment(link))
        });
        if animation.is_some() {
            let svg = shapes::node_svg_with_resolved(
                node,
                shape,
                id,
                link_form,
                loose,
                dom_id,
                remapped_link.as_deref(),
            );
            node_parts.push((index, svg));
        } else {
            shapes::write_node_svg_with_resolved(
                &mut nodes,
                node,
                shape,
                id,
                link_form,
                loose,
                dom_id,
                remapped_link.as_deref(),
            );
        }
        labels.extend(shape.label.as_ref());
        labels.extend(shape.texts.iter());
        if node.shape == embed::SHAPE {
            let link = shapes::link_open(node, link_form, loose, remapped_link.as_deref());
            let block = embed::paint(node, shape, link.as_deref());
            if animation.is_some() {
                block_parts.extend(block.map(|svg| (index, svg)));
            } else {
                blocks.extend(block);
            }
        }
    }

    let mut path_edges: Cow<'_, [Edge]> = Cow::Borrowed(data.edges.as_slice());
    let jumps = edges::jump_style(&config.section);
    if let Some(ids) = &resolved_ids {
        let edges_mut = path_edges.to_mut();
        for (index, edge) in edges_mut.iter_mut().enumerate() {
            edge.id.clone_from(&ids.edge_ids[index]);
        }
    }
    let mut edge_paths = String::with_capacity(data.edges.len() * 320);
    let mut coloured_markers = String::new();
    let paths = edges::prepare_paths(
        &path_edges,
        id,
        &data.diagram_type,
        &config.section,
        jumps,
        resolved_ids
            .as_ref()
            .map(|ids| ids.edge_path_ids.as_slice()),
    );
    let mut animator = animation
        .map(|options| {
            let mask_prefix = format!("{id}-draw-mask-");
            let mut occupied_mask_ids = HashSet::new();
            for (index, node) in data.nodes.iter().enumerate() {
                let dom_id = resolved_ids
                    .as_ref()
                    .map_or(node.dom_id.as_str(), |ids| ids.nodes[index].as_str());
                if dom_id.starts_with("draw-mask-") {
                    occupied_mask_ids.insert(format!("{id}-{dom_id}"));
                }
            }
            for (index, edge) in path_edges.iter().enumerate() {
                if let Some(ids) = &resolved_ids {
                    let path_id = &ids.edge_path_ids[index];
                    if path_id.starts_with(&mask_prefix) {
                        occupied_mask_ids.insert(path_id.clone());
                    }
                } else if edge.id.starts_with("draw-mask-") {
                    occupied_mask_ids.insert(format!("{id}-{}", edge.id));
                }
            }
            crate::animation::Animator::new_with_occupied_masks(
                id,
                &data.nodes,
                &path_edges,
                &paths,
                options,
                occupied_mask_ids,
            )
        })
        .transpose()?;
    for (index, mut path) in paths.into_iter().enumerate() {
        if let Some(animator) = animator.as_mut() {
            let animated = Some(animator.path(index, &mut path));
            let path = edges::finish_path(path, animated);
            cover(&mut bounds, path.bbox);
            edge_paths.push_str(&path.svg);
            coloured_markers.push_str(&path.markers);
        } else {
            let bbox =
                edges::write_finished_path_into(&path, &mut edge_paths, &mut coloured_markers);
            cover(&mut bounds, bbox);
        }
    }
    let mut edge_labels = String::with_capacity(measured.edge_labels.len() * 320);
    // Edge labels and group titles use the same gap mask.
    let frames: Vec<BBox> = painted_clusters
        .iter()
        .map(|cluster| cluster.bbox)
        .collect();
    for (index, edge) in data.edges.iter().enumerate() {
        let resolved_edge_id = resolved_ids
            .as_ref()
            .map_or(edge.id.as_str(), |ids| ids.edge_ids[index].as_str());
        if let Some(label) = measured.edge_labels.get(&edge.id) {
            // Keep a label's chip off the frame of a group.
            let mut place = edges::label_clear_of_frames(edge, label, &frames);
            // Keep the whole relationship line visible between the two cardinalities.
            if data.diagram_type == super::markers::ER
                && frames.is_empty()
                && edge.points.len() >= 2
                && edge.points.iter().all(|p| (p.y - place.y).abs() <= 0.5)
            {
                place.y -= edges::label_size(label).1 / 2.0 + 5.0;
            }
            let (x, y) = (Some(place.x), Some(place.y));
            let painted =
                edges::paint_label_at(edge, label, &config.section, resolved_edge_id, x, y);
            cover(&mut bounds, painted.bbox);
            if label.background.is_some() {
                label_gaps.push(painted.bbox);
            }
            match &mut animator {
                Some(animator) => edge_labels.push_str(&animator.label(index, &painted.svg)),
                None => edge_labels.push_str(&painted.svg),
            }
            labels.push(label);
        }
        // `insertEdgeLabel` runs for an edge with a label or a terminal label (`hasEdgeLabel`,
        // `edges.js` 55-62): without text, the label has no position, and its background sits beside it.
        if edge.label.is_empty() && !edge.terminals.is_empty() {
            edge_labels.push_str("<g class=\"edgeLabel\"><g class=\"label\" data-id=\"");
            crate::svg::escape_into(&mut edge_labels, resolved_edge_id);
            edge_labels.push_str("\" transform=\"translate(0, 0)\"><text y=\"-10.1\" text-anchor=\"middle\"><tspan class=\"text-outer-tspan row\" x=\"0\" y=\"-0.1em\" dy=\"1.1em\" text-anchor=\"middle\"></tspan></text></g></g><g><rect class=\"background\" style=\"stroke: none\"></rect></g>");
        }
        // The terminal labels of an edge follow its center label in `edgeLabels` (`insertEdgeLabel`).
        for terminal_label in &edge.terminals {
            let (svg, bbox) = terminal::paint(edge, terminal_label);
            cover(&mut bounds, bbox);
            edge_labels.push_str(&svg);
            labels.push(&terminal_label.label);
        }
    }

    let cluster_labels = painted_clusters
        .into_iter()
        .filter_map(|cluster| cluster.label)
        .collect();

    if let Some(animator) = &mut animator {
        for (index, svg) in node_parts {
            nodes.push_str(&animator.node(index, &svg));
        }
        for (index, svg) in block_parts {
            blocks.push_str(&animator.node(index, &svg));
        }
    }
    let animation = animator
        .map(crate::animation::Animator::finish)
        .unwrap_or_default();

    // The default rendering leaves a gap in an edge where its label sits: the edges are masked
    // there, so the label needs no background and reads on any ground.
    if let (false, Some(drawn)) = (label_gaps.is_empty(), bounds) {
        edge_paths = edges::with_label_gaps(&edge_paths, id, drawn, &label_gaps);
    }

    Ok(PaintedParts {
        root: RootParts {
            clusters,
            edge_paths,
            edge_labels,
            nodes,
            animation,
        },
        coloured_markers,
        blocks,
        bounds,
        cluster_labels,
        labels,
        links,
    })
}

/// Adds a painted box to the boxes the viewBox covers.
pub fn cover(bounds: &mut Option<BBox>, bbox: BBox) {
    *bounds = Some(bounds.map_or(bbox, |all| all.union(bbox)));
}

/// The font size of labels when the theme has none.
const DEFAULT_FONT_SIZE: f64 = 16.0;

#[cfg(test)]
mod direction_tests {
    use super::*;

    #[test]
    fn the_busiest_side_counts_the_edges_into_and_out_of_a_node() {
        let node = |id: &str, parent: Option<&str>, dir: Option<&str>| Node {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            dir: dir.map(str::to_owned),
            is_group: dir.is_some(),
            ..Node::default()
        };
        let edge = |start: &str, end: &str| Edge {
            start: start.into(),
            end: end.into(),
            ..Edge::default()
        };
        let data = LayoutData {
            direction: "LR".into(),
            nodes: vec![
                node("a", None, None),
                node("b", None, None),
                node("group", None, Some("TB")),
                node("c", Some("group"), None),
            ],
            edges: vec![
                edge("a", "b"),
                edge("a", "b"),
                edge("a", "c"),
                edge("c", "b"),
                edge("b", "b"),
            ],
            ..LayoutData::default()
        };
        let sides = busiest_sides(&data, None);
        // `a` has three edges out: 2 * 20 + 2 * 24 along its height, from left to right.
        assert_eq!(sides[0], (88.0, true));
        // `b` has three edges in; its self-loop does not count.
        assert_eq!(sides[1], (88.0, true));
        // `c` has one edge on each side and needs nothing; its group runs from top to bottom.
        assert_eq!(sides[3], (0.0, false));
        // An edge that meets its nodes on another side is left out: `b` has two edges in.
        let aside = busiest_sides(&data, Some(3));
        assert_eq!(aside[1], (68.0, true));
    }

    #[test]
    fn node_direction_preserves_parent_lookup_and_fallbacks() {
        let node = |id: &str, parent: Option<&str>, dir: Option<&str>| Node {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            dir: dir.map(str::to_owned),
            ..Node::default()
        };
        let data = LayoutData {
            direction: "TB".into(),
            nodes: vec![
                node("own", None, Some("RL")),
                node("leaf", Some("group"), None),
                node("group", None, Some("LR")),
                node("parentless", None, None),
                node("missing", Some("absent"), None),
                node("cycle1", Some("cycle2"), None),
                node("cycle2", Some("cycle1"), None),
            ],
            ..LayoutData::default()
        };
        let by_id = data.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        assert_eq!(node_dir(&data, 0, &by_id), Some("RL"));
        assert_eq!(node_dir(&data, 1, &by_id), Some("LR"));
        assert_eq!(node_dir(&data, 3, &by_id), None);
        assert_eq!(node_dir(&data, 4, &by_id), Some("TB"));
        assert_eq!(node_dir(&data, 5, &by_id), Some("TB"));
    }

    #[test]
    fn a_container_cycle_or_a_nesting_too_deep_is_rejected() {
        let node = |id: String, parent: Option<String>| Node {
            id,
            parent_id: parent,
            is_group: true,
            ..Node::default()
        };
        let cycle = LayoutData {
            nodes: vec![
                node("a".into(), Some("b".into())),
                node("b".into(), Some("a".into())),
            ],
            ..LayoutData::default()
        };
        let error = validate_hierarchy(&cycle).unwrap_err().to_string();
        assert!(error.contains("is its own ancestor"), "{error}");
        let deep = LayoutData {
            nodes: (0..=MAX_HIERARCHY_DEPTH + 1)
                .map(|level| {
                    node(
                        format!("g{level}"),
                        (level > 0).then(|| format!("g{}", level - 1)),
                    )
                })
                .collect(),
            ..LayoutData::default()
        };
        let error = validate_hierarchy(&deep).unwrap_err().to_string();
        assert!(error.contains("nesting exceeds"), "{error}");
        let flat = LayoutData {
            nodes: vec![node("a".into(), None), node("b".into(), Some("a".into()))],
            ..LayoutData::default()
        };
        assert!(validate_hierarchy(&flat).is_ok());
    }

    #[test]
    fn direction_consumers_include_all_fork_join_aliases() {
        for shape in ["fork", "join", "forkJoin"] {
            assert!(shapes::uses_direction(&Node {
                shape: shape.into(),
                ..Node::default()
            }));
        }
        assert!(!shapes::uses_direction(&Node {
            shape: "rect".into(),
            ..Node::default()
        }));
    }
}
