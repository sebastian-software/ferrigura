//! The sequence diagram parser: `sequenceDiagram.jison` and the sequence DB `sequenceDb.ts`, ported
//! to Rust. The rules and the quirks are in `docs/diagrams/sequence.md#parsing`.
//!
//! The text goes through the same steps as the reference before the grammar sees it: front matter
//! (the shared preparation), directives and comment lines (removed here, as `preprocessDiagram`
//! does), and the entity encoding with a line break (`Diagram.fromText`).

mod db;
mod grammar;
mod lexer;

use ferrigura_model::sequence::SequenceDiagram;

use crate::error::{ParseError, Source};
use crate::preprocess::{
    cleanup_comments, encode_entities, prepare, remap_encoded_error, remove_directives,
};

/// Options of the parser. The defaults are the reference's defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// The value of `autoWrap()`: whether a text without a `wrap:` or `nowrap:` prefix wraps. The
    /// reference reads it from the configuration (`wrap`, then `sequence.wrap`), and the caller
    /// resolves it. It is `false` by default.
    pub wrap: bool,
}

/// Parses a sequence diagram with the default options.
pub fn parse(raw: &str) -> Result<SequenceDiagram, ParseError> {
    parse_with(raw, Options::default())
}

/// Parses a sequence diagram with the given options.
pub fn parse_with(raw: &str, options: Options) -> Result<SequenceDiagram, ParseError> {
    let prepared = prepare(raw)?;
    parse_prepared(&prepared, options)
}

/// Parses an already prepared source with the given options.
pub fn parse_prepared(
    prepared: &crate::preprocess::Prepared,
    options: Options,
) -> Result<SequenceDiagram, ParseError> {
    // `preprocessDiagram` removes the directives and the comment lines; `Diagram.fromText` encodes
    // the entities and adds the line break that the grammar expects at the end.
    let directives_removed = remove_directives(&prepared.text);
    let cleaned = cleanup_comments(&directives_removed);
    // `cleanupComments` trims the start of the text, which removes the line breaks before the first
    // statement. They count towards the line of an error. The comment lines it removes do not, so
    // a position after a removed comment line is one line too small (a known limit, see `docs/diagrams/sequence.md#parsing`).
    let leading_breaks = directives_removed
        .len()
        .saturating_sub(directives_removed.trim_start().len());
    let leading_line_breaks = directives_removed[..leading_breaks].matches('\n').count();
    let text = encode_entities(&cleaned) + "\n";
    let line_offset = prepared.line_offset + leading_line_breaks;
    parse_text(
        Source::new(&text, line_offset),
        options,
        prepared.title.as_deref(),
    )
    .map_err(|error| remap_encoded_error(&cleaned, line_offset, error))
}

fn parse_text(
    source: Source<'_>,
    options: Options,
    title: Option<&str>,
) -> Result<SequenceDiagram, ParseError> {
    let tokens =
        lexer::lex(source.text()).map_err(|error| source.error(error.offset, error.message))?;
    let parsed = grammar::parse(source, tokens)?;

    // `yy.apply` runs after the whole parse, so a DB error comes after every syntax error.
    let mut db = db::Db::new(options);
    for (item, offset) in &parsed.items {
        db.apply(item)
            .map_err(|db::DbError(message)| source.error(*offset, message))?;
    }
    // The front matter's title is set before the parse, and the body's title replaces it.
    let title = parsed.title.as_deref().or(title);
    Ok(db.into_model(
        title,
        parsed.acc_title.as_deref(),
        parsed.acc_descr.as_deref(),
    ))
}
