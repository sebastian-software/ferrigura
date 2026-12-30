//! The gantt parser: `gantt.jison`, the gantt DB `ganttDb.js` and the date rules they use. The
//! quirks and the canonical model are in `docs/diagrams/gantt.md`.
//!
//! The text goes through the reference's steps before the grammar sees it: front matter, CRLF and
//! attribute quotes (the shared preparation), directives, comment lines, entities and the line
//! break at the end. The DB then compiles the dates, so a diagram with a date that cannot be read
//! is rejected here, as the reference rejects it in `getTasks`.

mod date;
mod db;
mod parser;
mod scanner;

use std::time::{SystemTime, UNIX_EPOCH};

use ferrigura_model::gantt::GanttDiagram;

use crate::error::{ParseError, Source};
use crate::preprocess::prepare;
use crate::preprocess::{
    cleanup_comments, encode_entities, remap_encoded_error, remove_directives,
};
use crate::url::SecurityLevel;

/// Options of the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The clock, in milliseconds since the epoch. The reference reads `new Date()` where a date
    /// format leaves out a day, and for `after` and `until` without a known task; the port reads
    /// this value instead, so the same text and clock always give the same model.
    pub now: i64,
}

impl Default for Options {
    /// The system clock.
    fn default() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
            });
        Self { now }
    }
}

/// `isInvalidDate` of the reference's gantt DB for a model: whether the day that starts at `time`
/// (epoch milliseconds, UTC) is excluded by its `includes`, `excludes`, `weekend` and `dateFormat`.
/// The renderer's excluded ranges use it. The error is the reference's message for a format that
/// its dayjs plugins cannot print.
///
/// # Errors
///
/// Returns the message when the model's date format uses a token that the reference cannot print.
pub fn is_invalid_date(diagram: &GanttDiagram, time: f64) -> Result<bool, String> {
    db::invalid_date(
        &diagram.date_format,
        &diagram.includes,
        &diagram.excludes,
        &diagram.weekend,
        time,
        0,
    )
    .map_err(|error| error.message)
}

/// Parses a gantt diagram with the system clock.
pub fn parse(raw: &str) -> Result<GanttDiagram, ParseError> {
    parse_with(raw, Options::default())
}

/// Parses a gantt diagram and compiles its dates, as the reference's `parse` and `getTasks` do.
pub fn parse_with(raw: &str, options: Options) -> Result<GanttDiagram, ParseError> {
    let prepared = prepare(raw)?;
    parse_prepared(&prepared, options)
}

/// Parses an already prepared source with the given options.
pub fn parse_prepared(
    prepared: &crate::preprocess::Prepared,
    options: Options,
) -> Result<GanttDiagram, ParseError> {
    parse_prepared_with_security(prepared, options, SecurityLevel::Strict)
}

/// Parses an already prepared source with the given options and host `securityLevel`.
pub fn parse_prepared_with_security(
    prepared: &crate::preprocess::Prepared,
    options: Options,
    security_level: SecurityLevel,
) -> Result<GanttDiagram, ParseError> {
    parse_prepared_with_warnings_and_security(prepared, options, security_level)
        .map(|(diagram, _)| diagram)
}

/// Parses an already prepared source with its warnings, which name the click callbacks: they are
/// not part of the model.
pub fn parse_prepared_with_warnings_and_security(
    prepared: &crate::preprocess::Prepared,
    options: Options,
    security_level: SecurityLevel,
) -> Result<(GanttDiagram, Vec<String>), ParseError> {
    // `Diagram.fromText`: the directives and comment lines go, then the entities are encoded and a
    // line break is added for the grammar.
    let without_directives = remove_directives(&prepared.text);
    let cleaned = cleanup_comments(&without_directives);
    let text = encode_entities(&cleaned) + "\n";
    let source = Source::new(&text, prepared.line_offset);

    let mut db = db::Db::new(options.now as f64, security_level);
    if let Some(title) = &prepared.title {
        db.set_diagram_title(title);
    }
    let tokens = scanner::tokenize(&text);
    parser::parse_statements(&tokens, source, &mut db)
        .and_then(|()| {
            db.get_tasks()
                .map_err(|error| source.error(error.offset, error.message))
        })
        .map_err(|error| remap_encoded_error(&cleaned, prepared.line_offset, error))?;
    Ok(db.into_model())
}
