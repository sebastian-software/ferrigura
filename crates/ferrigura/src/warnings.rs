//! What a diagram's text sets without an effect on its drawing: the list that
//! [`Renderer::diagram_warnings`](crate::Renderer::diagram_warnings) returns.
//!
//! Each function reads one diagram type, and only its [`Plugin`](crate::diagrams::Plugin) refers to
//! it, so a program links the ones of the types it registers (decision 0020).

use std::fmt;

use ferrigura_model::class::ClassDiagram;
use ferrigura_model::er::{Cardinality, ErDiagram};
use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::gantt::GanttDiagram;
use ferrigura_model::mindmap::MindmapDiagram;
use ferrigura_model::sequence::SequenceDiagram;
use ferrigura_model::state::{StateDiagram, Statement};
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
pub(crate) struct Warnings(Vec<DiagramWarning>);

impl Warnings {
    fn add(&mut self, message: String) {
        if self.0.iter().all(|known| known.message != message) {
            self.0.push(DiagramWarning { message });
        }
    }

    pub(crate) fn into_vec(self) -> Vec<DiagramWarning> {
        self.0
    }

    /// A curve of an edge: the layout decides how an edge bends, and its corners are round.
    fn curve(&mut self, name: &str) {
        if !matches!(name, "" | "rounded") {
            self.add(format!(
                "the curve {name:?} has no effect: edges are drawn with rounded corners"
            ));
        }
    }

    fn callback(&mut self, id: &str) {
        self.add(format!(
            "the click callback of {id:?} has no effect: the SVG runs no script"
        ));
    }

    /// The settings of the text's front matter and directives.
    pub(crate) fn settings(&mut self, directive: &Value, kind: DiagramType) {
        for path in ferrigura_model::config::host_only_settings(directive) {
            self.add(format!(
                "the setting {path:?} has no effect in a diagram: only the host can set it"
            ));
        }
        let section = directive.get(kind.config_key());
        let texts = |key| {
            [Some(directive), section]
                .into_iter()
                .flatten()
                .filter_map(move |settings| settings.get(key).and_then(Value::as_str))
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
        for layout in texts("layout").filter(|name| !has_layout(kind, name)) {
            self.add(format!(
                "the layout {layout:?} is not available: ferrigura uses another one"
            ));
        }
        if kind != DiagramType::Mindmap {
            texts("curve").for_each(|curve| self.curve(curve));
        }
    }

    /// A theme of Mermaid's that does not ship. The names of its default and dark themes give the
    /// shipped light and dark theme, which needs no word.
    fn theme(&mut self, name: &str) {
        match name {
            "base" | "default" | "neo" | "null" | "redux" | "redux-color" => {}
            "dark" | "neo-dark" | "redux-dark" | "redux-dark-color" => {}
            "forest" | "neutral" => self.add(format!(
                "the theme {name:?} is not available: the light theme is used"
            )),
            _ => self.add(format!("the theme {name:?} is unknown and has no effect")),
        }
    }

    /// The warnings of a flowchart, `parsed` being those of its parser.
    pub(crate) fn flowchart(&mut self, diagram: &FlowchartDiagram, parsed: Vec<String>) {
        for message in parsed {
            self.add(message);
        }
        for icon in diagram
            .vertices
            .iter()
            .filter_map(|node| node.icon.as_ref())
        {
            self.add(format!(
                "the icon {icon:?} is drawn as a placeholder: ferrigura has no icon packs"
            ));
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

    pub(crate) fn class(&mut self, diagram: &ClassDiagram) {
        for class in diagram
            .classes
            .iter()
            .filter(|class| class.have_callback == Some(true))
        {
            self.callback(&class.id);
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

    pub(crate) fn state(&mut self, diagram: &StateDiagram) {
        // Inside a composite state the two are names of states, not statements.
        for statement in &diagram.document {
            let Statement::Text(text) = statement else {
                continue;
            };
            let text = text.to_ascii_lowercase();
            // The keyword keeps the blanks behind it, which tells it from an accessibility text.
            if text.trim_end() == "scale" && text != "scale" {
                self.add("a \"scale\" line has no effect".to_owned());
            } else if text == "hide empty description" {
                self.add("\"hide empty description\" has no effect".to_owned());
            }
        }
    }

    pub(crate) fn gantt(&mut self, diagram: &GanttDiagram) {
        for task in &diagram.tasks {
            // Only `click` gives a task this class, with a link or with a callback.
            if task.classes.iter().any(|class| class == "clickable")
                && !diagram.links.contains_key(&task.id)
            {
                self.callback(&task.id);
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
