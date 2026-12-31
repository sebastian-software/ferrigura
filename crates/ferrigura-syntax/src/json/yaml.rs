//! The YAML diagram: a YAML document drawn as the JSON diagram draws one, after the grammar of
//! Mermaid 13 (`packages/diagram-json/src/parser/yaml.ts`). The rules are in `docs/diagrams/yaml.md`.
//!
//! A text is the header, statements, and one YAML document that goes to the end of the text. The
//! first line that is none of a statement, a comment and a directive starts the document, and from
//! there on everything is YAML: a `%%` is text, and a directive sets nothing.

use std::borrow::Cow;

use ferrigura_model::json::JsonDiagram;

use super::path;
use super::reader::Reader;
use super::statements::Statements;
use crate::error::{ParseError, Source};
use crate::preprocess::{Prepared, prepare};
use crate::text::is_js_space;
use crate::yaml::{self, YamlError};

const SINGLE_DOCUMENT: &str = "a YAML diagram holds a single document";
const AFTER_START: &str = "start the YAML document on the next line after `---`";
const AFTER_END: &str = "unexpected content after `...`";
const BAD_INDENTATION: &str = "bad indentation of a mapping entry";

/// Parses a YAML diagram and returns its model, which is that of the JSON diagram.
///
/// # Errors
/// Returns the first problem of the front matter, a statement or the YAML document, at its position
/// in the original input.
pub fn parse(raw: &str) -> Result<JsonDiagram, ParseError> {
    parse_prepared_with_warnings(&prepare(raw)?).map(|(diagram, _)| diagram)
}

/// Parses an already prepared source. The second part names what has no effect: a key that a mapping
/// repeats, and a path that names nothing.
///
/// # Errors
/// As [`parse`].
pub fn parse_prepared_with_warnings(
    prepared: &Prepared,
) -> Result<(JsonDiagram, Vec<String>), ParseError> {
    let source = Source::new(&prepared.text, prepared.line_offset);
    let (_, statements, start) = before_document(source)?;
    let text = source.text();
    let error = |at, message| source.error(at, format!("Invalid YAML: {message}."));

    let Some(document) = Document::find(text, start) else {
        return Err(error(
            text.len(),
            "expected a YAML value, got the end of the text",
        ));
    };
    let mut warnings = Vec::new();
    let body = &text[document.start..document.end];
    let read = yaml::document(body, &mut warnings);
    // What is wrong first in the text is reported.
    let root = match (read, document.error) {
        (Ok(root), None) => root,
        (Err(found), problem) => {
            let at = document.start + offset(body, &found);
            return Err(match problem {
                Some((before, message)) if before <= at => error(before, message),
                _ => error(at, &found.message),
            });
        }
        (Ok(_), Some((at, message))) => return Err(error(at, message)),
    };
    let diagram = statements.finish(prepared.title.clone(), root, &mut warnings);
    Ok((diagram, warnings))
}

/// `text` without what is data in it, which is the YAML document and the quoted keys of the paths. A
/// text whose statements do not parse is returned whole.
pub(crate) fn without_data(text: &str) -> Cow<'_, str> {
    if !text.contains("%%") {
        return Cow::Borrowed(text);
    }
    match before_document(Source::new(text, 0)) {
        Ok((mut reader, _, start)) => {
            reader.data.push(start..text.len());
            Cow::Owned(reader.without_data())
        }
        Err(_) => Cow::Borrowed(text),
    }
}

/// Reads the header and the statements, and returns where the document starts.
fn before_document(source: Source<'_>) -> Result<(Reader<'_>, Statements, usize), ParseError> {
    let mut reader = Reader::new(source);
    let mut statements = Statements::default();
    reader.header("yaml", "YAML document")?;
    loop {
        let line = reader.at();
        if reader.at_line_end() {
            if reader.eat(b'\n') {
                continue;
            }
            let end = reader.at();
            return Ok((reader, statements, end));
        }
        if !(is_statement(reader.rest()) && statements.read(&mut reader)?) {
            // The blanks before the document are its indentation.
            let is_indentation = source.text()[line..reader.at()].chars().all(is_js_space);
            let start = if is_indentation { line } else { reader.at() };
            return Ok((reader, statements, start));
        }
    }
}

/// Whether the line at the start of `rest` is a statement and not an entry of the document, such as
/// `direction: TB`.
fn is_statement(rest: &str) -> bool {
    let keywords = ["direction", "classDef", "class", "style"];
    path::len_before_fold(rest).is_some()
        // The colon belongs to these statements.
        || rest.starts_with("accTitle")
        || rest.starts_with("accDescr")
        || keywords.iter().any(|keyword| {
            rest.strip_prefix(keyword).is_some_and(|after| {
                let blank = |c: char| c != '\n' && is_js_space(c);
                let argument = after.trim_start_matches(blank);
                let ends = argument.is_empty() || argument.starts_with('\n');
                ends || argument.starts_with("%%")
                    || (argument.len() < after.len() && !argument.starts_with([':', '#']))
            })
        })
}

/// Where the YAML of the document is in the text, without the lines that only mark its start and
/// its end.
struct Document {
    start: usize,
    end: usize,
    /// What the lines show to be wrong, with its place. The reader can find something before it.
    error: Option<(usize, &'static str)>,
}

impl Document {
    /// The document in the lines of `text` from `start` on; `None` when they hold nothing.
    fn find(text: &str, start: usize) -> Option<Self> {
        let mut lines = Line::all(text, start);
        let first = lines.next()?;
        let mut content = first;
        let document = |start, end, error| Some(Self { start, end, error });
        match first.marker("---") {
            Marker::None => {}
            Marker::Alone => content = lines.next()?,
            Marker::Before(at) => {
                return document(first.start, first.start, Some((at, AFTER_START)));
            }
        }
        let document = |end, error| document(content.start, end, error);
        let mut line = content;
        loop {
            // The markers can stand further to the left than the document.
            if line.indent == content.indent || line.indent == first.indent {
                if !matches!(line.marker("---"), Marker::None) {
                    return document(text.len(), Some((line.text_start(), SINGLE_DOCUMENT)));
                }
                match line.marker("...") {
                    Marker::None => {}
                    Marker::Alone => {
                        let after = lines.next();
                        if line.start == content.start && after.is_none() {
                            return None;
                        }
                        let error = after.map(|line| (line.text_start(), SINGLE_DOCUMENT));
                        return document(line.start, error);
                    }
                    Marker::Before(at) => return document(line.start, Some((at, AFTER_END))),
                }
            }
            if line.indent < content.indent {
                return document(text.len(), Some((line.text_start(), BAD_INDENTATION)));
            }
            match lines.next() {
                Some(next) => line = next,
                None => return document(text.len(), None),
            }
        }
    }
}

/// A line of the document that holds more than blanks and a comment.
#[derive(Clone, Copy)]
struct Line<'a> {
    start: usize,
    text: &'a str,
    /// The number of spaces it starts with.
    indent: usize,
}

/// What a line has of `---` or `...`.
enum Marker {
    None,
    Alone,
    /// The marker, and text at this place.
    Before(usize),
}

impl<'a> Line<'a> {
    /// The lines of `text` from `start` on.
    fn all(text: &'a str, start: usize) -> impl Iterator<Item = Self> {
        let mut next = start;
        text[start..].split_inclusive('\n').filter_map(move |line| {
            let start = next;
            next += line.len();
            let text = line.trim_end_matches('\n');
            (!is_empty(text)).then(|| Self {
                start,
                text,
                indent: text.len() - text.trim_start_matches(' ').len(),
            })
        })
    }

    /// Where the text after the blanks starts.
    fn text_start(&self) -> usize {
        self.start + self.text.len() - self.text.trim_start_matches([' ', '\t']).len()
    }

    /// Whether the line starts with `marker`, which a blank or the end of the line follows.
    fn marker(&self, marker: &str) -> Marker {
        match self.text[self.indent..].strip_prefix(marker) {
            Some(rest) if rest.is_empty() || rest.starts_with([' ', '\t']) => {
                if is_empty(rest) {
                    return Marker::Alone;
                }
                let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                Marker::Before(self.start + self.text.len() - rest.len() + blanks)
            }
            _ => Marker::None,
        }
    }
}

/// Whether `text` holds only blanks and a comment.
fn is_empty(text: &str) -> bool {
    let text = text.trim_start_matches([' ', '\t']);
    text.is_empty() || text.starts_with('#')
}

/// The place in `text` that an error of the reader names. Its columns count UTF-16 code units.
fn offset(text: &str, error: &YamlError) -> usize {
    let lines = text.split_inclusive('\n');
    let start: usize = lines.take(error.line.saturating_sub(1)).map(str::len).sum();
    let mut column = 0;
    let before = text[start..].chars().take_while(|c| {
        column += c.len_utf16();
        column <= error.column
    });
    start + before.map(char::len_utf8).sum::<usize>()
}
