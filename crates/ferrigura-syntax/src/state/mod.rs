//! The state diagram parser: `parser/stateDiagram.jison` and the state DB `stateDb.ts`, ported to
//! Rust. The scanner's rules, the grammar, the DB and the quirks that are kept are in
//! `docs/diagrams/state.md#parsing`.
//!
//! The text goes through the same steps as the reference before the grammar sees it: front matter
//! (the shared preparation), directives, comment lines, entity encoding and one line break at the
//! end (`Diagram.fromText`). [`parse_grammar`] runs the grammar and the DB alone, as the ported
//! specs call the reference's parser directly.

mod db;
mod grammar;
mod scanner;

pub use db::sanitize_state_id;

use ferrigura_model::state::{StateDiagram, Statement};

pub(crate) use scanner::reads_id;

use crate::embed::{Body, Host, ready, split};
use crate::error::{ParseError, Source};
use crate::preprocess::{Prepared, Visible, prepare};
use crate::sanitize::sanitize_text;

/// Parses a state diagram with its front matter, directives and comments, as the reference's
/// `Diagram.fromText` gives the text to the parser, and returns its model.
pub fn parse(raw: &str) -> Result<StateDiagram, ParseError> {
    let mut prepared = prepare(raw)?;
    split_blocks(&mut prepared);
    parse_prepared(&prepared)
}

/// Takes the embedded diagrams out of the text of a state diagram.
pub(crate) fn split_blocks(prepared: &mut Prepared) {
    split(prepared, Host::State, &mut scanner::Along::new());
}

/// Parses an already prepared source.
pub fn parse_prepared(prepared: &Prepared) -> Result<StateDiagram, ParseError> {
    parse_prepared_with_warnings(prepared).map(|(diagram, _)| diagram)
}

/// Parses an already prepared source with its warnings: the statements that the grammar takes and
/// that have no effect. The warnings are not part of the model.
pub fn parse_prepared_with_warnings(
    prepared: &Prepared,
) -> Result<(StateDiagram, Vec<String>), ParseError> {
    let prepared = ready(prepared, split_blocks);
    let visible = Visible::new(&prepared);
    let text = visible.encoded() + "\n";
    // `setDiagramTitle` sanitizes the front matter's title.
    let title = prepared
        .title
        .as_deref()
        .map(sanitize_text)
        .unwrap_or_default();
    let blocks = prepared.blocks.as_deref().unwrap_or_default();
    build(&text, prepared.line_offset, title, blocks).map_err(|error| visible.error(error))
}

/// Parses text with the grammar and the DB alone: no front matter, no directive or comment
/// removal, no entity encoding, no line break. It is the entry point of the ported specs, which
/// call the reference's parser directly. [`parse`] is the entry point for diagram text.
pub fn parse_grammar(text: &str) -> Result<StateDiagram, ParseError> {
    build(text, 0, String::new(), &[]).map(|(diagram, _)| diagram)
}

/// The grammar and the DB over prepared text, with the warnings of the grammar.
fn build(
    text: &str,
    line_offset: usize,
    title: String,
    blocks: &[Body],
) -> Result<(StateDiagram, Vec<String>), ParseError> {
    let source = Source::new(text, line_offset);
    let tokens = scanner::tokenize(text).map_err(|error| grammar::scan_error(&source, error))?;
    let parsed = grammar::Parser::new(source, tokens, blocks).start()?;

    let mut document = parsed.document;
    // The reference translates the document twice during the parse: `setRootDoc` calls
    // `getRootDocV2`, and so does the `dataFetcher` call inside `extract`. A composite id written
    // with a trailing blank (`state "x" as [*] {`) is trimmed by the first pass and becomes a start
    // marker on the second. Later passes change nothing.
    let mut regions = 0;
    db::translate_root(&mut document, &mut regions);
    // `extract` keys the DB with the ids of the first pass, which the second pass then changes in
    // the document only.
    let first_pass_ids = db::root_state_ids(&document);
    db::translate_root(&mut document, &mut regions);
    let db = db::extract(&mut document, &first_pass_ids);
    if let Some(message) = db::group_label_error(&document) {
        return Err(source.error(0, message));
    }
    // The ids of the `[*]` states are made from the one of their composite.
    let markers = db::marker_ids(&document);
    if let Some((block, &opener)) = parsed
        .blocks
        .iter()
        .zip(&parsed.openers)
        .find(|(block, _)| markers.contains(block.id.as_str()))
    {
        let id = &block.id;
        return Err(source.error(
            opener,
            format!("Duplicate id `{id}`: a `[*]` state has the id of the `mermaid {id}` block. Give the block its own id."),
        ));
    }

    // `getDirection` is the first root direction; the layout's `getDir` is the last one.
    let directions: Vec<&str> = document
        .iter()
        .filter_map(|statement| match statement {
            Statement::Dir(dir) => Some(dir.value.as_str()),
            _ => None,
        })
        .collect();
    let mut diagram = StateDiagram::new();
    diagram.title = title;
    diagram.acc_title = parsed.acc_title;
    diagram.acc_descr = parsed.acc_descr;
    if let Some(first) = directions.first() {
        diagram.direction = (*first).to_owned();
    }
    if let Some(last) = directions.last() {
        diagram.layout_direction = (*last).to_owned();
    }
    diagram.document = document;
    diagram.states = db.states;
    diagram.relations = db.relations;
    diagram.classes = db.classes;
    diagram.links = db.links;
    diagram.blocks = parsed.blocks;
    Ok((diagram, parsed.warnings))
}
