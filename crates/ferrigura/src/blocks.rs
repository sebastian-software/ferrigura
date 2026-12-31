//! The diagrams that the blocks of a flowchart or a state diagram embed: how a renderer reads and
//! draws them for their host (`docs/decisions/0029-embedded-diagrams.md`).
//!
//! An embedded diagram is a diagram of its own, drawn by the plugin of its type. It takes the
//! configuration of its host, theme included, and its own text can set only diagram sections. The
//! limits of the site count the whole text, and an error names the line in it.

use std::cell::{Cell, OnceCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use ferrigura_model::config::deep_merge;
use ferrigura_model::embed::EmbeddedDiagram;
use ferrigura_model::value::Value;
use ferrigura_render::RenderError;
use ferrigura_render::unified::embed::{Block, Content, Drawing};
use ferrigura_syntax::{DiagramType, ParseError, prepare_and_detect, preprocess};

use crate::diagrams::Plugin;
use crate::warnings::Warnings;
use crate::{Prepared, RenderOptions, is_empty_object, read_settings, validate_layout_engine};

/// How deep blocks nest: a block of the outermost diagram is at depth 1.
const MAX_DEPTH: usize = 4;

/// What a diagram knows of the blocks it holds and of the text around it.
#[derive(Debug, Default)]
pub(crate) struct Nesting {
    /// How many diagrams are around this one.
    depth: usize,
    /// The flowchart edges read before this diagram, which count towards the same `maxEdges`.
    before: usize,
    /// The flowchart edges read so far, those of this diagram and its blocks included.
    edges: Cell<usize>,
    /// The blocks, drawn once: a flowchart that TALA declines is drawn a second time with ELK.
    drawn: OnceCell<Vec<Block>>,
}

/// A diagram in a block, ready to be read.
struct Embedded<'a> {
    diagram: &'a EmbeddedDiagram,
    plugin: Plugin,
    prepared: Prepared<'a>,
    /// The sections that the block's own text sets.
    sections: Value,
    /// The settings of the block's text that have no effect.
    ignored: Vec<String>,
}

impl Prepared<'_> {
    /// Counts the edges of this flowchart towards `maxEdges`, with those of the text around it.
    pub(crate) fn count_edges(&self, own: usize) -> Result<(), RenderError> {
        let found = self.nesting.before + own;
        if own > 0 && found > self.max_edges {
            return Err(RenderError::Parse(ParseError {
                line: 1,
                column: 1,
                message: format!(
                    "Edge limit exceeded. {found} edges found in the diagram and its embedded diagrams, but the limit is {}. Only the host can raise maxEdges.",
                    self.max_edges
                ),
            }));
        }
        self.nesting.edges.set(found.max(self.nesting.edges.get()));
        Ok(())
    }

    /// What the blocks of this diagram show: each open one drawn, and each folded one by the name
    /// of its type.
    pub(crate) fn blocks(&self, embedded: &[EmbeddedDiagram]) -> Result<&[Block], RenderError> {
        if self.nesting.drawn.get().is_none() {
            let blocks = self.draw_blocks(embedded)?;
            let _ = self.nesting.drawn.set(blocks);
        }
        Ok(self.nesting.drawn.get().map_or(&[], Vec::as_slice))
    }

    fn draw_blocks(&self, embedded: &[EmbeddedDiagram]) -> Result<Vec<Block>, RenderError> {
        let mut drawn = Vec::with_capacity(embedded.len());
        let options = RenderOptions {
            now: self.now,
            ..RenderOptions::default()
        };
        for mut block in self.open_blocks(embedded)? {
            block.prepared.nesting.before = self.nesting.edges.get();
            block.prepared.nesting.edges.set(self.nesting.edges.get());
            let svg = self
                .renderer
                .draw(&block.prepared, block.plugin, &options)
                .map_err(|error| in_host(error, block.diagram))?;
            self.nesting.edges.set(block.prepared.nesting.edges.get());
            // A mindmap without a node draws nothing, not even a view box: its panel stays empty.
            let Some(drawing) = Drawing::new(&svg) else {
                continue;
            };
            drawn.push(Block {
                id: block.diagram.id.clone(),
                content: Content::Drawn(Arc::new(drawing)),
            });
        }
        drawn.extend(
            embedded
                .iter()
                .filter(|diagram| diagram.folded)
                .map(|diagram| Block {
                    id: diagram.id.clone(),
                    content: Content::Folded(type_name(&diagram.text)),
                }),
        );
        Ok(drawn)
    }

    /// Adds the warnings of the embedded diagrams to `found`, those of the blocks in them included.
    pub(crate) fn block_warnings(
        &self,
        embedded: &[EmbeddedDiagram],
        found: &mut Warnings,
    ) -> Result<(), RenderError> {
        for mut block in self.open_blocks(embedded)? {
            block.prepared.nesting.before = self.nesting.edges.get();
            block.prepared.nesting.edges.set(self.nesting.edges.get());
            found.ignored_in_block(&block.ignored);
            found.settings(&block.sections, self.site, block.plugin.kind());
            found.types(&block.prepared.view.effective);
            block
                .plugin
                .warnings(&block.prepared, found)
                .map_err(|error| in_host(error, block.diagram))?;
            self.nesting.edges.set(block.prepared.nesting.edges.get());
        }
        Ok(())
    }

    /// The open blocks of this diagram, each with its type and its configuration.
    fn open_blocks<'b>(
        &'b self,
        embedded: &'b [EmbeddedDiagram],
    ) -> Result<Vec<Embedded<'b>>, RenderError> {
        let mut open = Vec::new();
        let mut missing = Vec::new();
        for diagram in embedded {
            let id = &diagram.id;
            let at_opener = |message| {
                RenderError::Parse(ParseError {
                    line: diagram.line,
                    column: diagram.column,
                    message,
                })
            };
            if self.nesting.depth == MAX_DEPTH {
                return Err(at_opener(format!(
                    "The `mermaid {id}` block is nested more than {MAX_DEPTH} deep."
                )));
            }
            if diagram.folded {
                continue;
            }
            let Ok((source, kind)) = prepare_and_detect(&diagram.text) else {
                if let Some(name) = ferrigura_syntax::detect_unsupported(&diagram.text) {
                    missing.push(format!("`{id}` ({name})"));
                    continue;
                }
                return Err(match preprocess::prepare(&diagram.text) {
                    Ok(source) => at_opener(no_type(id, &source)),
                    Err(error) => in_host(error.into(), diagram),
                });
            };
            let Ok(plugin) = self.renderer.plugin(kind) else {
                missing.push(format!("`{id}` ({})", kind.name()));
                continue;
            };
            open.push(
                self.embedded(diagram, plugin, source)
                    .map_err(|error| in_host(error.into(), diagram))?,
            );
        }
        if missing.is_empty() {
            return Ok(open);
        }
        let drawn: Vec<&str> = DiagramType::ALL
            .iter()
            .filter(|kind| self.renderer.plugin(**kind).is_ok())
            .map(|kind| kind.name())
            .collect();
        Err(RenderError::Unsupported(format!(
            "cannot draw the embedded {} {}: this renderer draws {} diagrams",
            if missing.len() == 1 {
                "diagram"
            } else {
                "diagrams"
            },
            crate::list(&missing),
            crate::list(&drawn),
        )))
    }

    /// The diagram of one block. It is drawn with the configuration of this one, its host, with the
    /// diagram sections of its own text merged on top.
    fn embedded<'b>(
        &'b self,
        diagram: &'b EmbeddedDiagram,
        plugin: Plugin,
        source: preprocess::Prepared,
    ) -> Result<Embedded<'b>, ParseError> {
        let mut settings = read_settings(&source, plugin.kind())?;
        self.site.drop_secure_keys(&mut settings);
        let (sections, ignored) = diagram_sections(&settings);
        let mut directive = self.directive.clone();
        deep_merge(&mut directive, &sections);
        let mut view = if is_empty_object(&directive) {
            self.renderer.view(plugin)
        } else {
            self.renderer.directive_view(plugin, &directive).0
        };
        // The section of the host's type or of the block's can name a theme for its own type.
        if view.globals.theme != self.view.globals.theme {
            let mut own = (*view).clone();
            own.globals.theme.clone_from(&self.view.globals.theme);
            view = Arc::new(own);
        }
        let prepared = Prepared {
            renderer: self.renderer,
            site: self.site,
            engine: self
                .engine
                .filter(|engine| validate_layout_engine(plugin.kind(), *engine).is_ok()),
            source,
            directive,
            max_edges: self.max_edges,
            fonts: self.fonts,
            id: format!("{}__{}", self.id, encoded(&diagram.id)),
            view,
            light_tokens: Arc::clone(&self.light_tokens),
            dark_tokens: Arc::clone(&self.dark_tokens),
            scheme: self.scheme,
            tone: self.tone,
            now: self.now,
            nesting: Nesting {
                depth: self.nesting.depth + 1,
                ..Nesting::default()
            },
        };
        Ok(Embedded {
            diagram,
            plugin,
            prepared,
            sections,
            ignored,
        })
    }
}

/// The diagram sections of a block's settings, without a theme of their own, and the names of the
/// other settings, which have no effect: the host decides them.
fn diagram_sections(settings: &Value) -> (Value, Vec<String>) {
    let mut ignored = Vec::new();
    let mut kept = BTreeMap::new();
    for (key, value) in settings.as_object().into_iter().flatten() {
        if !DiagramType::ALL.iter().any(|kind| kind.config_key() == key) {
            ignored.push(key.clone());
            continue;
        }
        let mut value = value.clone();
        if let Some(section) = value.as_object_mut()
            && section.remove("theme").is_some()
        {
            ignored.push(format!("{key}.theme"));
        }
        kept.insert(key.clone(), value);
    }
    (Value::Object(kept), ignored)
}

/// A block's id as a part of an element id: a letter or a digit as it is, and any other character
/// as its code in hexadecimal between underscores, so that no two blocks share an id.
fn encoded(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for c in id.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            out.push_str(&format!("_{:x}_", u32::from(c)));
        }
    }
    out
}

/// The type a folded block names: only its header is read, so it can be one that no renderer here
/// draws. Empty for a text without a known header.
fn type_name(text: &str) -> String {
    ferrigura_syntax::detect(text)
        .map(DiagramType::name)
        .or_else(|| ferrigura_syntax::detect_unsupported(text))
        .unwrap_or_default()
        .to_owned()
}

/// The message for a block whose text does not start with a diagram type.
fn no_type(id: &str, source: &preprocess::Prepared) -> String {
    let word = ferrigura_syntax::header_word(source);
    let found = if word.is_empty() {
        String::new()
    } else {
        format!("; `{word}` is not a diagram type")
    };
    format!(
        "The `mermaid {id}` block must start with a diagram type, such as `sequenceDiagram` or `classDiagram`, after any blank lines, comments and front matter{found}."
    )
}

/// An error in the text of a block, with its position in the text around the block.
fn in_host(error: RenderError, diagram: &EmbeddedDiagram) -> RenderError {
    match error {
        RenderError::Parse(mut error) => {
            error.line += diagram.text_line - 1;
            error.column += diagram.indent;
            RenderError::Parse(error)
        }
        other => other,
    }
}
