//! The class diagram parser: `parser/classDiagram.jison` and the class DB `classDb.ts`, ported to
//! Rust. The rules and the quirks that are kept are in
//! `docs/diagrams/class.md#parsing`.
//!
//! The text goes through the same steps as the reference before the grammar sees it: front matter
//! (the shared preparation), directives, comment lines, and `encodeEntities`. The class grammar
//! takes no other change: no closing-brace rewrite and no trailing line break.

mod db;
mod grammar;
mod lexer;
mod member;

/// `parseGenericTypes` of `diagrams/common/common.ts`, which the ER and class renderers share.
pub use member::parse_generic_types;

pub use crate::url::SecurityLevel;

use ferrigura_model::class::{ClassDiagram, ClassMember};
use ferrigura_model::value::Value;

use crate::error::ParseError;
use crate::flowchart::clean_comments;
use crate::preprocess::{encode_entities, prepare, remap_encoded_error, remove_directives};
use crate::text::js_trim;

/// The options of the parser, which change how the DB sanitizes its texts. The defaults are the
/// reference's defaults: `htmlLabels` is on and `securityLevel` is `strict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// `htmlLabels`, on by default.
    pub html_labels: bool,
    /// `securityLevel`, `strict` by default.
    pub security_level: SecurityLevel,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            html_labels: true,
            security_level: SecurityLevel::Strict,
        }
    }
}

impl Options {
    /// Reads the parser settings from the merged site and diagram configuration.
    #[must_use]
    pub fn from_config(effective: &Value) -> Self {
        let html_labels = effective
            .get("htmlLabels")
            .filter(|value| !value.is_null())
            .or_else(|| {
                effective
                    .get("flowchart")
                    .and_then(|flowchart| flowchart.get("htmlLabels"))
                    .filter(|value| !value.is_null())
            });
        let security_level = effective
            .get("securityLevel")
            .and_then(Value::as_str)
            .map_or_else(SecurityLevel::default, SecurityLevel::from_config);
        Self {
            html_labels: html_labels.is_none_or(evaluate_html_labels),
            security_level,
        }
    }
}

/// Mermaid's `evaluate()` compares the trimmed, lowercased JavaScript string with three false
/// values. Arrays with more than one item stringify with a comma, and null array items are empty.
fn evaluate_html_labels(mut value: &Value) -> bool {
    while let Value::Array(items) = value {
        let [item] = items.as_slice() else {
            return true;
        };
        value = item;
    }
    match value {
        Value::Bool(flag) => *flag,
        Value::Number(number) => *number != 0.0,
        Value::String(text) => !matches!(
            js_trim(text).to_ascii_lowercase().as_str(),
            "false" | "null" | "0"
        ),
        _ => true,
    }
}

/// Parses a class diagram with the default options.
pub fn parse(raw: &str) -> Result<ClassDiagram, ParseError> {
    parse_with(raw, Options::default())
}

/// Parses a class diagram with the given options. The text is the diagram text, as
/// `Diagram.fromText` gives it to the parser.
pub fn parse_with(raw: &str, options: Options) -> Result<ClassDiagram, ParseError> {
    let prepared = prepare(raw)?;
    parse_prepared(&prepared, options)
}

/// Parses an already prepared source with the given options.
pub fn parse_prepared(
    prepared: &crate::preprocess::Prepared,
    options: Options,
) -> Result<ClassDiagram, ParseError> {
    parse_prepared_with_warnings(prepared, options).map(|(diagram, _)| diagram)
}

/// Parses an already prepared source with its warnings, which name the click callbacks.
pub fn parse_prepared_with_warnings(
    prepared: &crate::preprocess::Prepared,
    options: Options,
) -> Result<(ClassDiagram, Vec<String>), ParseError> {
    let cleaned = clean_comments(&remove_directives(&prepared.text));
    let encoded = encode_entities(&cleaned);
    let mut db = db::ClassDb::new(options);
    // `Diagram.ts` sets the front matter's title before the parser runs, and only when it is set.
    if let Some(title) = prepared.title.as_deref().filter(|title| !title.is_empty()) {
        db.set_diagram_title(title);
    }
    grammar::parse(&encoded, prepared.line_offset, db)
        .map_err(|error| remap_encoded_error(&cleaned, prepared.line_offset, error))
}

/// `new ClassMember(input, type)` of the reference, with the default options: the text is
/// sanitized, then parsed as an attribute or a method. `None` where the reference throws (a
/// method whose text has a `)` but no `(` before it).
pub fn class_member(input: &str, is_method: bool) -> Option<ClassMember> {
    db::member_model(Options::default(), input, is_method)
}

/// Parses the grammar and the DB alone, with the default options: the text is not preprocessed
/// (no front matter, directive or comment removal). The ported parser specs call the reference's
/// parser this way.
pub fn parse_grammar(text: &str) -> Result<ClassDiagram, ParseError> {
    grammar::parse(text, 0, db::ClassDb::new(Options::default())).map(|(diagram, _)| diagram)
}
