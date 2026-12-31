//! What a diagram's text sets without an effect on its drawing: the list that
//! [`Renderer::diagram_warnings`](crate::Renderer::diagram_warnings) returns.
//!
//! Each function reads one diagram type, and only its [`Plugin`](crate::diagrams::Plugin) refers to
//! it, so a program links the ones of the types it registers (decision 0020).

use std::collections::HashSet;
use std::fmt;

use ferrigura_model::config::{ConfigWarning, SiteConfig, type_warnings};
use ferrigura_model::er::{Cardinality, ErDiagram};
use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::mindmap::MindmapDiagram;
use ferrigura_model::sequence::SequenceDiagram;
use ferrigura_model::value::Value;
use ferrigura_syntax::DiagramType;

/// Something a diagram's text sets that has no effect on the drawing, or that is drawn in another
/// way than the text asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DiagramWarning {
    /// What has no effect, for a person to read. The wording may change.
    pub message: String,
}

impl fmt::Display for DiagramWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// The warnings of one diagram in the order of the text, each once.
#[derive(Debug, Default)]
pub(crate) struct Warnings {
    list: Vec<DiagramWarning>,
    messages: HashSet<String>,
    /// The values of the wrong type in the configurations, which
    /// [`Renderer::config_warnings`](crate::Renderer::config_warnings) returns.
    types: Vec<ConfigWarning>,
}

impl Warnings {
    fn add(&mut self, message: String) {
        if self.messages.insert(message.clone()) {
            self.list.push(DiagramWarning { message });
        }
    }

    pub(crate) fn into_vec(self) -> Vec<DiagramWarning> {
        self.list
    }

    /// The values of the wrong type in one more configuration. An embedded diagram has the
    /// configuration of its host as well, whose warnings are not repeated.
    pub(crate) fn types(&mut self, effective: &Value) {
        for warning in type_warnings(effective) {
            if !self.types.contains(&warning) {
                self.types.push(warning);
            }
        }
    }

    pub(crate) fn into_types(self) -> Vec<ConfigWarning> {
        self.types
    }

    /// The settings of an embedded diagram that the diagram around it decides.
    pub(crate) fn ignored_in_block(&mut self, settings: &[String]) {
        if settings.is_empty() {
            return;
        }
        let names: Vec<String> = settings.iter().map(|name| format!("`{name}`")).collect();
        self.add(format!(
            "an embedded diagram can set only diagram sections (such as `sequence`), not {}: the rest, theme and font included, comes from the diagram around it",
            names.join(", ")
        ));
    }

    /// The warnings of a parser.
    pub(crate) fn parsed(&mut self, messages: Vec<String>) {
        messages.into_iter().for_each(|message| self.add(message));
    }

    /// A curve of an edge: the layout decides how an edge bends, and its corners are round.
    fn curve(&mut self, name: &str) {
        if !matches!(name, "" | "rounded") {
            self.add(format!(
                "the curve {name:?} has no effect: edges are drawn with rounded corners"
            ));
        }
    }

    /// The settings of the text's front matter and directives.
    pub(crate) fn settings(&mut self, directive: &Value, site: &SiteConfig, kind: DiagramType) {
        let host_only = site.host_only_settings(directive);
        for path in &host_only {
            self.add(format!(
                "the setting {path:?} has no effect in a diagram: only the host can set it"
            ));
        }
        let is_open = |path: &str| host_only.iter().all(|closed| closed != path);
        let section = kind.config_key();
        let fields = directive.get(section).filter(|_| is_open(section));
        // The texts a key has on the top level and in the diagram's section, where the diagram may
        // set it.
        let texts = |key: &str| -> Vec<&str> {
            let own = directive.get(key).filter(|_| is_open(key));
            let of_section = fields.and_then(|fields| fields.get(key));
            let of_section = of_section.filter(|_| is_open(&format!("{section}.{key}")));
            let values = own.into_iter().chain(of_section);
            values.filter_map(Value::as_str).collect()
        };
        for theme in texts("theme") {
            self.theme(theme);
        }
        if !matches!(
            kind,
            DiagramType::Flowchart
                | DiagramType::Class
                | DiagramType::State
                | DiagramType::Er
                | DiagramType::Mindmap
        ) {
            return;
        }
        // A layout in the section replaces the one of the top level, and nothing where that has none.
        let open = directive.get("layout").filter(|_| is_open("layout"));
        let is_set = |layout: &Value| !layout.is_null();
        if open.is_some_and(is_set) || site.settings().get("layout").is_some_and(is_set) {
            for layout in texts("layout") {
                if !has_layout(kind, layout) {
                    self.add(format!(
                        "the layout {layout:?} is not available: ferrigura uses another one"
                    ));
                }
            }
        } else if !texts("layout").is_empty() {
            self.add(format!(
                "the setting \"{section}.layout\" has no effect without a \"layout\" on the top level"
            ));
        }
        if kind != DiagramType::Mindmap {
            for curve in texts("curve") {
                self.curve(curve);
            }
        }
    }

    /// A theme of Mermaid's that does not ship. The names of its default and dark themes give the
    /// shipped light and dark theme, which needs no word.
    fn theme(&mut self, name: &str) {
        match name {
            "base" | "default" | "neo" | "null" | "redux" | "redux-color" => {}
            "dark" | "neo-dark" | "redux-dark" | "redux-dark-color" => {}
            "forest" | "neutral" => self.add(format!(
                "the theme {name:?} is not available: ferrigura uses another one"
            )),
            _ => self.add(format!("the theme {name:?} is unknown and has no effect")),
        }
    }

    /// The warnings of a flowchart, `parsed` being those of its parser.
    pub(crate) fn flowchart(&mut self, diagram: &FlowchartDiagram, parsed: Vec<String>) {
        self.parsed(parsed);
        let is_set = |text: &&String| !text.is_empty();
        for node in &diagram.vertices {
            let Some(icon) = node.icon.as_ref().filter(is_set) else {
                continue;
            };
            // The renderer draws the image of a node that has both.
            self.add(if node.img.as_ref().is_some_and(|img| is_set(&img)) {
                format!("the icon {icon:?} has no effect: the node shows its image")
            } else {
                format!("the icon {icon:?} is drawn as a placeholder: ferrigura has no icon packs")
            });
        }
        let of_edges = diagram.edges.iter().map(|edge| &edge.interpolate);
        for curve in std::iter::once(&diagram.default_interpolate).chain(of_edges) {
            self.curve(curve.as_deref().unwrap_or_default());
        }
        for subgraph in &diagram.subgraphs {
            let algorithm = subgraph.metadata.get("algorithm").and_then(Value::as_str);
            if let Some(name) = algorithm.filter(|name| *name != "elk.layered") {
                self.add(format!(
                    "the layout algorithm {name:?} of a subgraph is not available: the subgraph is \
                     laid out like the rest of the diagram"
                ));
            }
        }
    }

    pub(crate) fn er(&mut self, diagram: &ErDiagram) {
        let parent = |cardinality: &Cardinality| *cardinality == Cardinality::MdParent;
        let ends =
            |ends: &ferrigura_model::er::RelSpec| parent(&ends.card_a) || parent(&ends.card_b);
        if diagram
            .relationships
            .iter()
            .any(|relationship| ends(&relationship.rel_spec))
        {
            self.add("the parent end \"u\" of a relationship is drawn without a marker".to_owned());
        }
    }

    pub(crate) fn sequence(&mut self, diagram: &SequenceDiagram, security_level: &str) {
        // An embedded icon is a `use` element, which a sanitized diagram does not keep.
        if matches!(security_level, "loose" | "sandbox") {
            return;
        }
        for actor in &diagram.actors {
            let icon = actor.properties.get("icon").and_then(Value::as_str);
            if let Some(icon) = icon.map(str::trim).filter(|icon| icon.starts_with('@')) {
                self.add(format!(
                    "the icon {icon:?} of an actor is not drawn under the security level \
                     {security_level:?}"
                ));
            }
        }
    }

    pub(crate) fn mindmap(&mut self, diagram: &MindmapDiagram) {
        let mut open: Vec<_> = diagram.root.iter().collect();
        while let Some(node) = open.pop() {
            if !node.icon.is_empty() {
                self.add(format!("the icon {:?} of a node is not drawn", node.icon));
            }
            open.extend(node.children.iter().rev());
        }
    }
}

/// Whether ferrigura runs the layout of this name for a diagram type that is laid out by an engine.
fn has_layout(kind: DiagramType, name: &str) -> bool {
    match name {
        "elk" | "elk.layered" => true,
        "cose-bilkent" | "tidy-tree" => kind == DiagramType::Mindmap,
        #[cfg(feature = "tala")]
        "tala" => kind == DiagramType::Flowchart,
        _ => false,
    }
}
