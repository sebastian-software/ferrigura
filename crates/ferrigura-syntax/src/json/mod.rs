//! The JSON diagram parser, written by hand after the grammar of Mermaid 13
//! (`packages/diagram-json/src/parser`). The rules are in `docs/diagrams/json.md`.
//!
//! A text is the header on a line of its own, one JSON value, and statements before or after the
//! value, each on a line of its own. The value is strict JSON (RFC 8259) and is read as written:
//! nothing takes comments, directives or entities out of it, so the parser reads the prepared text
//! itself and every error is at its place in the source.

mod path;
mod reader;
mod statements;

use std::borrow::Cow;
use std::collections::HashSet;

use ferrigura_model::json::{JsonContent, JsonDiagram, JsonMember, JsonValue};

use crate::error::{ParseError, Source};
use crate::preprocess::{Prepared, prepare};
use reader::Reader;
use statements::Statements;

/// How deep objects and arrays may nest, as in Mermaid 13. The parser and the renderer recurse once
/// per level.
const MAX_DEPTH: usize = 256;

const A_VALUE: &str =
    "a value (a string, a number, an object, an array, `true`, `false` or `null`)";
const NO_TRAILING_COMMA: &str = "JSON allows no comma after the last entry.";

/// Parses a JSON diagram and returns its model.
///
/// # Errors
/// Returns the first problem of the front matter, a statement or the JSON value, at its position in
/// the original input.
pub fn parse(raw: &str) -> Result<JsonDiagram, ParseError> {
    parse_prepared_with_warnings(&prepare(raw)?).map(|(diagram, _)| diagram)
}

/// Parses an already prepared source. The second part names what has no effect: a key that an
/// object repeats, and a path that names nothing.
///
/// # Errors
/// As [`parse`].
pub fn parse_prepared_with_warnings(
    prepared: &Prepared,
) -> Result<(JsonDiagram, Vec<String>), ParseError> {
    let source = Source::new(&prepared.text, prepared.line_offset);
    let mut parser = Parser::new(source);
    let mut root = parser.document()?;
    let Parser {
        statements,
        mut warnings,
        ..
    } = parser;
    let mut diagram = JsonDiagram {
        title: prepared.title.clone().unwrap_or_default(),
        ..JsonDiagram::new()
    };
    statements.finish(&mut diagram, &mut root, &mut warnings);
    diagram.root = root;
    Ok((diagram, warnings))
}

/// `text` without what is data in it, which is the JSON value and the quoted keys of the paths: a
/// `%%{init}%%` in one of their strings sets nothing. A text that does not parse is returned whole.
pub(crate) fn without_data(text: &str) -> Cow<'_, str> {
    if !text.contains("%%") {
        return Cow::Borrowed(text);
    }
    let mut parser = Parser::new(Source::new(text, 0));
    if parser.document().is_err() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut end = 0;
    for data in &parser.reader.data {
        out.push_str(&text[end..data.start]);
        end = data.end;
    }
    out.push_str(&text[end..]);
    Cow::Owned(out)
}

struct Parser<'a> {
    reader: Reader<'a>,
    statements: Statements,
    warnings: Vec<String>,
}

impl<'a> Parser<'a> {
    fn new(source: Source<'a>) -> Self {
        Self {
            reader: Reader::new(source),
            statements: Statements::default(),
            warnings: Vec::new(),
        }
    }

    /// The whole text: the header, then the statements and the value, which is returned.
    fn document(&mut self) -> Result<JsonValue, ParseError> {
        self.header()?;
        let mut value = None;
        loop {
            self.reader.skip_hidden_lines();
            if self.reader.rest().is_empty() {
                return value.ok_or_else(|| self.reader.expected("a JSON value"));
            }
            if self.statements.read(&mut self.reader)? {
                if !self.reader.at_line_end() {
                    return Err(self
                        .reader
                        .expected("the end of the line after the statement"));
                }
                continue;
            }
            if value.is_some() {
                return Err(self.after_value());
            }
            let start = self.reader.at();
            let content = self.value(0)?;
            self.reader.data.push(start..self.reader.at());
            value = Some(JsonValue::from(content));
            if !self.reader.at_line_end() {
                return Err(self.after_value());
            }
        }
    }

    fn header(&mut self) -> Result<(), ParseError> {
        self.reader.skip_front_matter();
        let word = self.reader.word();
        if !matches!(word, "json" | "json-beta") {
            return Err(self.reader.expected("`json` or `json-beta`"));
        }
        self.reader.advance(word.len());
        if self.reader.at_line_end() {
            return Ok(());
        }
        let found = self.reader.found();
        Err(self.reader.error(format!(
            "The header stands alone on its line: start the JSON document on the next line, not with {found} here."
        )))
    }

    fn after_value(&self) -> ParseError {
        let found = self.reader.found();
        self.reader.error(format!(
            "Unexpected {found} after the JSON value: a JSON diagram holds one value after its header."
        ))
    }

    fn value(&mut self, depth: usize) -> Result<JsonContent, ParseError> {
        match self.reader.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.reader.string().map(JsonContent::String),
            Some(b'-' | b'0'..=b'9') => self.reader.number().map(JsonContent::Number),
            _ => {
                let word = self.reader.word();
                let content = match word {
                    "true" => JsonContent::Boolean(true),
                    "false" => JsonContent::Boolean(false),
                    "null" => JsonContent::Null,
                    _ => return Err(self.reader.expected(A_VALUE)),
                };
                self.reader.advance(word.len());
                Ok(content)
            }
        }
    }

    /// Takes the bracket that opens an object or an array, and the space after it.
    fn open(&mut self, depth: usize) -> Result<(), ParseError> {
        if depth >= MAX_DEPTH {
            return Err(self.reader.error(format!(
                "The value is nested deeper than {MAX_DEPTH} levels."
            )));
        }
        self.reader.advance(1);
        self.reader.skip_space();
        Ok(())
    }

    /// Takes the comma after an entry and the space after that. Without a comma, `close` has to
    /// follow, which is taken; then there is no next entry.
    fn next_entry(&mut self, close: u8, expected: &str) -> Result<bool, ParseError> {
        self.reader.skip_space();
        if self.reader.eat(b',') {
            self.reader.skip_space();
            return Ok(true);
        }
        if self.reader.eat(close) {
            return Ok(false);
        }
        Err(self.reader.expected(expected))
    }

    fn object(&mut self, depth: usize) -> Result<JsonContent, ParseError> {
        self.open(depth)?;
        let mut members = Vec::new();
        if self.reader.eat(b'}') {
            return Ok(JsonContent::Object(members));
        }
        loop {
            if self.reader.peek() != Some(b'"') {
                return Err(if members.is_empty() {
                    self.reader.expected("a key in double quotes or `}`")
                } else {
                    self.after_comma("a key in double quotes", b'}')
                });
            }
            let key = self.reader.string()?;
            self.reader.skip_space();
            if !self.reader.eat(b':') {
                return Err(self.reader.expected("`:` after the key"));
            }
            self.reader.skip_space();
            let value = JsonValue::from(self.value(depth + 1)?);
            members.push(JsonMember { key, value });
            if !self.next_entry(b'}', "`,` or `}`")? {
                break;
            }
        }
        self.warn_of_repeated_keys(&members);
        Ok(JsonContent::Object(members))
    }

    fn array(&mut self, depth: usize) -> Result<JsonContent, ParseError> {
        self.open(depth)?;
        let mut items = Vec::new();
        if self.reader.eat(b']') {
            return Ok(JsonContent::Array(items));
        }
        loop {
            if !items.is_empty() && self.reader.peek() == Some(b']') {
                return Err(self.after_comma("a value", b']'));
            }
            items.push(JsonValue::from(self.value(depth + 1)?));
            if !self.next_entry(b']', "`,` or `]`")? {
                break;
            }
        }
        Ok(JsonContent::Array(items))
    }

    /// The error for what stands after a comma where `what` is expected.
    fn after_comma(&self, what: &str, close: u8) -> ParseError {
        let mut error = self.reader.expected(what);
        if self.reader.peek() == Some(close) {
            error.message = format!("{} {NO_TRAILING_COMMA}", error.message);
        }
        error
    }

    fn warn_of_repeated_keys(&mut self, members: &[JsonMember]) {
        let mut seen = HashSet::with_capacity(members.len());
        for JsonMember { key, .. } in members {
            if !seen.insert(key.as_str()) {
                self.warnings.push(format!(
                    "the key {key:?} is used more than once in an object: every row is drawn, and a path names the first one"
                ));
            }
        }
    }
}
