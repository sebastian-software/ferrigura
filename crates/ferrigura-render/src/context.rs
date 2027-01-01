//! What a renderer receives (`docs/decisions/0008-canonical-model-and-typed-views.md`): its diagram, its configuration section,
//! the global options that it reads, the theme as typed tokens, and the id of the SVG.
//!
//! The facade resolves the globals and the tokens once per resolved view, so a render gets them by
//! reference and nothing below the facade writes to them.

use ferrigura_model::config::{MermaidConfig, MermaidConfigTop};
use ferrigura_model::theme::ThemeTokens;

/// What a renderer gets: its diagram, the section of its configuration, the globals, the theme and
/// the id. `Section` is the configuration section of the diagram type (`()` for a diagram without
/// one).
pub struct Context<'a, Model, Section> {
    /// Explicit host font inputs. `None` preserves the verified defaults.
    pub fonts: Option<&'a std::sync::Arc<ferrigura_text::FontRegistry>>,
    /// The parsed diagram.
    pub diagram: &'a Model,
    /// The section of the configuration that the diagram type reads.
    pub section: &'a Section,
    /// The global options the renderers read.
    pub globals: &'a Globals,
    /// The theme the render draws with.
    pub theme: ThemeView<'a>,
    /// The id of the SVG element. It scopes every selector and prefixes the element ids, so it must
    /// be a CSS identifier.
    pub id: &'a str,
}

impl<Model, Section> Context<'_, Model, Section> {
    /// The primary configured family and explicit font inputs for this render.
    #[must_use]
    pub fn text_fonts(&self) -> crate::fonts::FontContext {
        let family = self
            .theme
            .light
            .font_family
            .text()
            .unwrap_or_else(|| self.globals.font_family.clone());
        crate::fonts::FontContext::new(self.fonts, &family)
    }
}

/// The global options that renderers read, taken from the top level of the configuration and
/// resolved once per view. The list is closed: a renderer that needs another global value adds it
/// here. Sections of other diagram types (the `flowchart` section that the unified renderer reads for
/// classes, states and entity relations) are not globals: they are part of the renderer's section
/// (`unified::Section`).
#[derive(Debug, Clone, PartialEq)]
pub struct Globals {
    /// `look`: `classic`, `neo` or `handDrawn`, as the configuration gives it.
    pub look: String,
    /// `theme`: the name of the configured theme.
    pub theme: String,
    /// `fontFamily`.
    pub font_family: String,
    /// `fontSize`, in pixels.
    pub font_size: f64,
    /// Whether the author set the theme font size, even if it equals the theme default.
    pub theme_font_size_set: bool,
    /// Whether the author set the top-level font size.
    pub font_size_set: bool,
    /// Whether the author supplied a title color for the theme.
    pub title_color_set: bool,
    /// `securityLevel`.
    pub security_level: String,
    /// `layout`, as the view resolves it: a mindmap without a user's layout uses `cose-bilkent`.
    pub layout: String,
    /// `htmlLabels`, when the configuration sets it.
    pub html_labels: Option<bool>,
    /// The top-level `markdownAlwaysOn`, when the configuration sets it.
    pub markdown_always_on: Option<bool>,
    /// The top-level `groupTitlePosition`, when the configuration sets it.
    pub group_title_position: Option<String>,
}

/// The globals of a configuration, from the whole configuration or from its top level only.
macro_rules! globals_of {
    ($config:expr) => {
        Globals {
            look: $config.look.clone(),
            theme: $config.theme.clone(),
            font_family: $config.font_family.clone(),
            font_size: $config.font_size,
            theme_font_size_set: false,
            font_size_set: false,
            title_color_set: false,
            security_level: $config.security_level.clone(),
            layout: $config.layout.clone(),
            html_labels: $config.html_labels,
            markdown_always_on: $config.markdown_always_on,
            group_title_position: $config.group_title_position.clone(),
        }
    };
}

impl Globals {
    /// The body size for tables of fields or values. Authored sizes win even at 14 px.
    pub(crate) fn row_size(&self, theme: &ThemeTokens) -> f64 {
        if self.theme_font_size_set {
            theme
                .font_size
                .px()
                .filter(|size| *size > 0.0)
                .unwrap_or(16.0)
        } else if self.font_size_set && self.font_size > 0.0 {
            self.font_size
        } else {
            16.0
        }
    }

    /// The globals of a configuration.
    #[must_use]
    pub fn of(config: &MermaidConfig) -> Self {
        globals_of!(config)
    }

    /// Whether every label of a diagram is read as Markdown (`markdownAlwaysOn`): the value of the
    /// diagram type's section when it sets one, else the top level's, else the type's `default`
    /// (Mermaid 13: on for state, ER and mindmap diagrams).
    #[must_use]
    pub fn markdown_always_on(&self, section: Option<bool>, default: bool) -> bool {
        section.or(self.markdown_always_on).unwrap_or(default)
    }

    /// Where the titles of a diagram's groups sit (`groupTitlePosition`): the value of the diagram
    /// type's section when it is a position the type takes, else the top level's when it is, else
    /// none (Mermaid 13, D899). `bottom` says whether the type takes the bottom positions; a state
    /// diagram does not.
    #[must_use]
    pub fn group_title_position(
        &self,
        section: Option<&str>,
        bottom: bool,
    ) -> Option<crate::unified::clusters::TitlePosition> {
        use crate::unified::clusters::TitlePosition;
        [section, self.group_title_position.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(TitlePosition::parse)
            .find(|position| bottom || !position.is_bottom())
            // Without the bottom border, `auto` keeps to the top border, where the default title
            // already slides past the edges that cross it.
            .map(|position| match position {
                TitlePosition::Auto if !bottom => TitlePosition::TopLeft,
                position => position,
            })
    }

    /// The globals of the top level of a configuration, which is all they read.
    #[must_use]
    pub fn of_top(config: &MermaidConfigTop) -> Self {
        globals_of!(config)
    }
}

/// The theme of a render. `light` gives the presentation attributes and the sizes, and it is the only
/// set of a render with one color scheme. With both schemes (`colorScheme: auto`), `dark` is set, and
/// its colors become the second values of `light-dark()` (`docs/decisions/0011-themes-as-css-variables.md`).
#[derive(Debug, Clone, Copy)]
pub struct ThemeView<'a> {
    /// The tokens of the light scheme, or of the one scheme that the render draws.
    pub light: &'a ThemeTokens,
    /// The tokens of the dark scheme, when the SVG carries both.
    pub dark: Option<&'a ThemeTokens>,
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// The files below `src` that name the whole configuration outside their tests: the two
    /// constructors from the whole configuration (`Globals::of` here, `unified::Section::of`), and a
    /// module that only the tests compile.
    const WHOLE_CONFIG: [&str; 3] = [
        "context.rs",
        "unified/mod.rs",
        "unified/shapes/test_support.rs",
    ];

    /// No renderer takes the whole configuration: each reads its section, the globals and the theme
    /// of its [`Context`](super::Context) (`docs/decisions/0008-canonical-model-and-typed-views.md`). The theme by name cannot be
    /// read at all: the helpers of `variables` are compiled for the tests only.
    #[test]
    fn no_renderer_takes_the_whole_configuration() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect(&root, &mut files);
        assert!(files.len() > 100, "the sources were not found");
        for file in files {
            let name = file
                .strip_prefix(&root)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            if WHOLE_CONFIG.contains(&name.as_str()) {
                continue;
            }
            let source = fs::read_to_string(&file).unwrap_or_default();
            for (number, line) in outside_tests(&source) {
                assert!(
                    !names_whole_config(line),
                    "{name}:{number} names the whole configuration"
                );
            }
        }
    }

    /// The `.rs` files below a directory.
    fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    /// The lines of a source, numbered from 1, without the items marked `#[cfg(test)]` and without
    /// comments. An item ends where its braces close, or at its `;` when it has none.
    fn outside_tests(source: &str) -> Vec<(usize, &str)> {
        let mut lines = Vec::new();
        let mut skipping = false;
        let mut opened = false;
        let mut depth = 0_i64;
        for (index, line) in source.lines().enumerate() {
            let trimmed = line.trim();
            if !skipping && trimmed == "#[cfg(test)]" {
                (skipping, opened, depth) = (true, false, 0);
                continue;
            }
            if skipping {
                for c in line.chars() {
                    match c {
                        '{' => (opened, depth) = (true, depth + 1),
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                if (opened && depth <= 0) || (!opened && trimmed.ends_with(';')) {
                    skipping = false;
                }
                continue;
            }
            if !trimmed.starts_with("//") {
                lines.push((index + 1, line));
            }
        }
        lines
    }

    /// Whether a line names `MermaidConfig` itself, not a longer name such as `MermaidConfigElk`.
    fn names_whole_config(line: &str) -> bool {
        line.match_indices("MermaidConfig").any(|(at, name)| {
            line[at + name.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
        })
    }
}
