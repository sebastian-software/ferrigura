//! The flowchart parser: `flow.jison` and the flowchart DB `flowDb.ts`, ported to Rust. The
//! grammar's quirks and the model are in `docs/diagrams/flowchart.md#parsing`.
//!
//! The text goes through the same steps as the reference before the grammar sees it: front matter
//! (the shared preparation), directives, comment lines, and the line break after a closing brace.

mod db;
mod grammar;
pub(crate) mod scanner;
pub(crate) mod shapes;
pub(crate) mod unicode;

use std::error::Error;
use std::fmt;

use ferrigura_model::flowchart::FlowchartDiagram;

use crate::embed::{Host, ready, split};
use crate::error::ParseError;
use crate::preprocess::{
    Prepared, cleanup_comments, encode_entities, prepare, remap_encoded_error, remove_directives,
};
use crate::text::is_js_space;
pub use crate::url::SecurityLevel;

/// Options of the parser. The defaults are the reference's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The most edges a diagram may have; more is an error (`maxEdges`, 500 by default).
    pub max_edges: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_edges: db::DEFAULT_MAX_EDGES,
        }
    }
}

/// Why a flowchart could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowchartError {
    /// The text is not a flowchart, or the DB rejects it (an unknown shape, too many edges, …).
    Syntax(ParseError),
}

impl fmt::Display for FlowchartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(error) => write!(f, "{error}"),
        }
    }
}

impl Error for FlowchartError {}

/// Parses a flowchart with the default options.
pub fn parse(raw: &str) -> Result<FlowchartDiagram, FlowchartError> {
    parse_with(raw, Options::default())
}

/// Parses a flowchart with the given options.
pub fn parse_with(raw: &str, options: Options) -> Result<FlowchartDiagram, FlowchartError> {
    parse_with_security(raw, options, SecurityLevel::Strict)
}

/// Parses a flowchart with the given options and `securityLevel`.
pub fn parse_with_security(
    raw: &str,
    options: Options,
    security_level: SecurityLevel,
) -> Result<FlowchartDiagram, FlowchartError> {
    let mut prepared = prepare(raw).map_err(FlowchartError::Syntax)?;
    split_blocks(&mut prepared);
    parse_prepared_with_warnings_and_security(&prepared, options, security_level)
        .map(|(diagram, _)| diagram)
}

/// Takes the embedded diagrams out of the text of a flowchart.
pub(crate) fn split_blocks(prepared: &mut Prepared) {
    split(prepared, Host::Flowchart, scanner::blocks);
}

/// Parses flowchart text with the grammar and the DB alone, and nothing else. It exists for the
/// ported parser specs, which call the reference's parser directly. The text gets only the parser
/// wrapper's closing-brace rule: no front matter, no directive removal, no comment removal, no
/// entity encoding and no trailing line break. [`parse`] is the diagram text, as `Diagram.fromText`
/// gives it to the parser, and it is the entry point for everything else.
pub fn parse_grammar(text: &str) -> Result<FlowchartDiagram, FlowchartError> {
    let (text, shifts) = close_braces(text);
    grammar::parse_text(
        &text,
        0,
        String::new(),
        &[],
        Options::default(),
        SecurityLevel::Strict,
    )
    .map(|(diagram, _)| diagram)
    .map_err(|FlowchartError::Syntax(error)| {
        FlowchartError::Syntax(remap_brace_error(&shifts, 0, error))
    })
}

/// The comment removal of the reference (`cleanupComments`): the lines that start with `%%`
/// (not `%%{`), and the leading blanks of the text.
#[must_use]
pub fn clean_comments(text: &str) -> String {
    cleanup_comments(text).into_owned()
}

/// Parses a flowchart and returns its warnings: those the reference would log while parsing, such as
/// a style given to a node that does not exist yet, and the click callbacks, which have no effect. The
/// warnings are not part of the model.
pub fn parse_with_warnings(
    raw: &str,
    options: Options,
) -> Result<(FlowchartDiagram, Vec<String>), FlowchartError> {
    let prepared = prepare(raw).map_err(FlowchartError::Syntax)?;
    parse_prepared_with_warnings(&prepared, options)
}

/// Parses an already prepared source with its warnings.
pub fn parse_prepared_with_warnings(
    prepared: &Prepared,
    options: Options,
) -> Result<(FlowchartDiagram, Vec<String>), FlowchartError> {
    parse_prepared_with_warnings_and_security(prepared, options, SecurityLevel::Strict)
}

/// Parses an already prepared source with its warnings and `securityLevel`.
pub fn parse_prepared_with_warnings_and_security(
    prepared: &Prepared,
    options: Options,
    security_level: SecurityLevel,
) -> Result<(FlowchartDiagram, Vec<String>), FlowchartError> {
    // `Diagram.fromText` encodes the entities and adds a line break before the parser sees the
    // text; the parser's own wrapper then closes the braces.
    let prepared = ready(prepared, split_blocks);
    let without_directives = remove_directives(&prepared.text);
    let cleaned = cleanup_comments(&without_directives);
    let (text, shifts) = close_braces(&(encode_entities(&cleaned) + "\n"));
    let title = prepared.title.clone().unwrap_or_default();
    grammar::parse_text(
        &text,
        prepared.line_offset,
        title,
        prepared.blocks.as_deref().unwrap_or_default(),
        options,
        security_level,
    )
    .map_err(|FlowchartError::Syntax(error)| {
        let error = remap_brace_error(&shifts, prepared.line_offset, error);
        FlowchartError::Syntax(remap_encoded_error(&cleaned, prepared.line_offset, error))
    })
}

struct BraceShift {
    line: usize,
    newline_column: usize,
    skipped_columns: usize,
    skipped_lines: usize,
}

/// `}\s*\n` becomes `}\n`: the blanks after a closing brace are dropped up to the last line
/// break before the next text, as the parser wrapper of the reference does. Record the positions
/// of the shortened line endings so parser errors can be mapped back to the original lines.
fn close_braces(text: &str) -> (String, Vec<BraceShift>) {
    let mut out = String::with_capacity(text.len());
    let mut shifts = Vec::new();
    let mut rest = text;
    let mut line = 1;
    while let Some(index) = rest.find('}') {
        let through_brace = &rest[..=index];
        out.push_str(through_brace);
        line += through_brace.matches('\n').count();
        let after = &rest[index + 1..];
        let spaces = after.len() - after.trim_start_matches(is_js_space).len();
        match after[..spaces].rfind('\n') {
            Some(newline) => {
                if newline > 0 {
                    let skipped = &after[..newline];
                    let trailing = skipped.split('\n').next().unwrap_or_default();
                    let line_text = out.rsplit('\n').next().unwrap_or_default();
                    shifts.push(BraceShift {
                        line,
                        newline_column: line_text.chars().count() + 1,
                        skipped_columns: trailing.chars().count(),
                        skipped_lines: skipped.matches('\n').count(),
                    });
                }
                out.push('\n');
                line += 1;
                rest = &after[newline + 1..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    (out, shifts)
}

fn remap_brace_error(
    shifts: &[BraceShift],
    line_offset: usize,
    mut error: ParseError,
) -> ParseError {
    let line = error.line - line_offset;
    for shift in shifts.iter().take_while(|shift| shift.line <= line) {
        if shift.line < line {
            error.line += shift.skipped_lines;
        } else if error.column == shift.newline_column {
            error.column += shift.skipped_columns;
        }
    }
    error
}

/// Parses an already prepared source.
pub fn parse_prepared(
    prepared: &Prepared,
    options: Options,
) -> Result<FlowchartDiagram, FlowchartError> {
    parse_prepared_with_security(prepared, options, SecurityLevel::Strict)
}

/// Parses an already prepared source with the given `securityLevel`.
pub fn parse_prepared_with_security(
    prepared: &Prepared,
    options: Options,
    security_level: SecurityLevel,
) -> Result<FlowchartDiagram, FlowchartError> {
    parse_prepared_with_warnings_and_security(prepared, options, security_level)
        .map(|(diagram, _)| diagram)
}
