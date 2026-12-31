//! Paths: how a statement names a value, written as the box headers write it. `$` is the document,
//! `fruits[0].details` goes through a key, an index and a key, and a key that is not an identifier
//! is written `["first name"]`.

use std::collections::HashMap;

use ferrigura_model::json::{JsonContent, JsonValue};

use super::reader::Reader;
use crate::error::ParseError;

pub(super) const BAD_PATH: &str = "This is not a path. Write it as the box headers do: `key`, `key[0].other`, `[\"a key\"]`, or `$` for the document.";

/// One step from a value to a value in it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Key(String),
    Index(usize),
}

/// The steps from the document to a value; empty for the document itself.
pub(super) type Path = Vec<Step>;

/// Reads the path that starts here, up to the first character that cannot go on with it.
pub(super) fn read(reader: &mut Reader<'_>) -> Result<Path, ParseError> {
    let mut path = Vec::new();
    let rest = reader.rest();
    if rest.starts_with('$') && bare_key(rest).len() == 1 {
        reader.advance(1);
    } else if !rest.starts_with('[') {
        let key = bare_key(rest);
        if key.is_empty() {
            return Err(reader.error(BAD_PATH));
        }
        reader.advance(key.len());
        path.push(Step::Key(key.to_owned()));
    }
    loop {
        match reader.peek() {
            Some(b'.') => {
                let key = bare_key(&reader.rest()[1..]);
                if key.is_empty() {
                    return Err(reader.error(BAD_PATH));
                }
                reader.advance(1 + key.len());
                path.push(Step::Key(key.to_owned()));
            }
            Some(b'[') => path.push(in_brackets(reader)?),
            _ => return Ok(path),
        }
    }
}

/// `[0]` or `["a key"]`.
fn in_brackets(reader: &mut Reader<'_>) -> Result<Step, ParseError> {
    let start = reader.at();
    reader.advance(1);
    let step = if reader.peek() == Some(b'"') {
        let quote = reader.at();
        let key = reader.string()?;
        reader.data.push(quote..reader.at());
        Step::Key(key)
    } else {
        let digits = reader.word();
        let is_index = digits.bytes().all(|byte| byte.is_ascii_digit())
            && !digits.is_empty()
            && (digits == "0" || !digits.starts_with('0'));
        if !is_index {
            return Err(reader.error_at(start, BAD_PATH));
        }
        reader.advance(digits.len());
        // An index past every array names nothing, however long it is.
        Step::Index(digits.parse().unwrap_or(usize::MAX))
    };
    if reader.eat(b']') {
        Ok(step)
    } else {
        Err(reader.error_at(start, BAD_PATH))
    }
}

/// The key at the start of `text` that a path writes without quotes.
fn bare_key(text: &str) -> &str {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$');
    if text.as_bytes().first().is_none_or(u8::is_ascii_digit) {
        return "";
    }
    let len = text.bytes().position(|byte| !is_part(byte));
    &text[..len.unwrap_or(text.len())]
}

/// The length of the path at the start of `text` when `@{` follows it right away, which makes it
/// the start of a fold. A quoted key can hold anything.
pub(super) fn len_before_fold(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => at = quoted_end(bytes, at),
            b'_' | b'$' | b'.' | b'[' | b']' => at += 1,
            _ if byte.is_ascii_alphanumeric() => at += 1,
            _ => break,
        }
    }
    (at > 0 && bytes[at..].starts_with(b"@{")).then_some(at)
}

/// Where the string that opens at `start` ends: after its closing quote, or before the line break.
fn quoted_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => return at + 1,
            b'\n' => return at,
            b'\\' if bytes.get(at + 1).is_some_and(|&next| next != b'\n') => at += 2,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// The step to an entry of an object or an array, borrowed from it.
#[derive(PartialEq, Eq, Hash)]
enum Entry<'a> {
    Key(&'a str),
    Index(usize),
}

/// The values of a document by their paths. A value's number is its place in the order of the text,
/// and the document is 0.
pub(super) struct Index<'a> {
    values: Vec<&'a JsonContent>,
    entries: HashMap<(usize, Entry<'a>), usize>,
}

impl<'a> Index<'a> {
    pub(super) fn new(root: &'a JsonValue) -> Self {
        let mut index = Self {
            values: Vec::new(),
            entries: HashMap::new(),
        };
        index.add(root);
        index
    }

    fn add(&mut self, value: &'a JsonValue) -> usize {
        let number = self.values.len();
        self.values.push(&value.content);
        match &value.content {
            JsonContent::Array(items) => {
                for (at, item) in items.iter().enumerate() {
                    let child = self.add(item);
                    self.entries.insert((number, Entry::Index(at)), child);
                }
            }
            JsonContent::Object(members) => {
                for member in members {
                    let child = self.add(&member.value);
                    // A path names the first one of a repeated key.
                    self.entries
                        .entry((number, Entry::Key(&member.key)))
                        .or_insert(child);
                }
            }
            _ => {}
        }
        number
    }

    /// The number of the value at `path`, and the value.
    pub(super) fn find(&self, path: &'a [Step]) -> Option<(usize, &'a JsonContent)> {
        let number = path.iter().try_fold(0, |number, step| {
            let entry = match step {
                Step::Key(key) => Entry::Key(key),
                Step::Index(index) => Entry::Index(*index),
            };
            self.entries.get(&(number, entry)).copied()
        })?;
        Some((number, self.values[number]))
    }
}
