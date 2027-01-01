//! Text measurement for ferrigura labels, with local registered or cached fonts.
//!
//! The crate answers the questions a diagram layout asks about its labels: how wide a run of
//! text is in a given face and size, where the text box of a line lies, how Mermaid wraps a
//! label, and how to embed the glyphs a diagram uses as a font subset. See
//! `docs/decisions/0010-text-measurement-and-fonts.md` for the choices behind it.
//!
//! [`FontRegistry`] owns host-supplied TTF or OTF files and resolves CSS family lists, weights,
//! styles, and explicit per-character fallback. Resolved faces are shared owned handles; runs
//! borrow them without requiring static storage. Missing glyphs can be reported through
//! [`FontRegistry::missing_glyphs`]. Registration never discovers system fonts or downloads files.
//!
//! The compatibility selector [`face`] still supplies the diagram renderer's default Ferrigura
//! Sans and Atkinson Hyperlegible Mono faces, with Noto symbols and Twemoji fallback.
//! Their licenses and sources are in the default font package.

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod bbox;
pub mod defaults;
pub mod embed;
mod error;
pub(crate) mod fast_hash;
pub mod fonts;
pub mod format;
mod kern;
pub mod measure;
pub mod metrics;
mod missing;
pub mod registry;
mod webfont;
pub mod wrap;

pub use bbox::{Extent, measure_box, measure_line_box, measure_line_metrics};
pub use embed::{
    EmbeddedFamily, FontSource, SubsetCache, cut_font, embed_runs, subset_face, with_subset_cache,
};
pub use error::TextError;
pub use fonts::{CODE_VARIABLE, Face, FontFamily, FontStyle, FontWeight, code_face, face};
pub use format::{Script, ScriptMetrics, TextFormat, script_metrics};
pub use measure::{
    Run, fallback_faces, fallback_runs, layout_width, measure, measure_data, measure_line,
};
#[doc(hidden)]
pub use measure::{SharedShapeCache, checked_fallback_runs, with_shape_cache};
pub use metrics::{FontMetrics, TextBox, font_metrics, text_box};
#[doc(hidden)]
pub use missing::{NOTDEF_MARKER, missing_glyph_positions, notdef_font_css};
pub use registry::{FontRegistry, MissingGlyph};
pub use wrap::{
    Word, fit_line, fit_line_keeping_words, measure_words, split_line_keeping_words,
    split_line_to_fit_width, split_line_to_words, split_text_to_chars, split_wide_word,
    split_word_to_fit_width, wrap_line,
};
