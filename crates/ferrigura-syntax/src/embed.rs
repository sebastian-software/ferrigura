//! Embedded diagrams: the `mermaid <id>["Title"] { … }` block that a flowchart and a state diagram
//! take as a statement. The line rules here are the ones both scanners share; where a statement may
//! start is the host's ([`Host`]).
//!
//! The text of a block is a diagram of its own, with its own comments, directives and front matter,
//! and the host never reads it. [`split`] therefore takes the bodies out of the host's text before
//! the host's directives are read: their lines stay, empty, so that every line of the host keeps
//! its number. See `docs/decisions/0029-embedded-diagrams.md`.

use std::borrow::Cow;
use std::ops::Range;

use ferrigura_model::embed::EmbeddedDiagram;
use ferrigura_model::flowchart::LabelType;

use crate::error::Source;
use crate::preprocess::{Prepared, blank_hidden_lines, encode_entities};
use crate::sanitize::sanitize_text;
use crate::text::{is_js_space, js_trim};

/// A diagram type that takes blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    /// A flowchart, whose statements also end at a `;`.
    Flowchart,
    /// A state diagram.
    State,
}

impl Host {
    /// Whether a statement of the host that starts with `id` reads all of it as an id.
    fn reads_id(self, id: &str) -> bool {
        match self {
            Self::Flowchart => crate::flowchart::reads_id(id),
            Self::State => crate::state::reads_id(id),
        }
    }
}

/// The first line of a block: `mermaid <id>`, an optional title in brackets, and `{` at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Opener<'a> {
    pub id: &'a str,
    /// The title without its brackets, quotes and backticks, empty when there is none.
    pub title: &'a str,
    pub label_type: LabelType,
    /// Byte length of the opener, through its `{`.
    len: usize,
}

/// A block whose closing `}` is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unclosed {
    pub id: String,
}

impl Unclosed {
    pub(crate) fn message(&self) -> String {
        let id = &self.id;
        format!(
            "Unclosed block: the `mermaid {id}` block has no closing `}}`. Add `}}` on its own line to close it."
        )
    }
}

/// A block that [`split`] took out of the host's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Body {
    id: String,
    text: String,
    line: usize,
    indent: usize,
}

const KEYWORD: &str = "mermaid";

/// Whether `c` is a blank within a line.
fn is_blank(c: char) -> bool {
    c != '\n' && is_js_space(c)
}

/// `text` without the blanks at its start.
fn skip_blanks(text: &str) -> &str {
    text.trim_start_matches(is_blank)
}

/// `mermaid <id>["Title"] {` at the start of `rest`, with nothing but blanks after the `{`.
///
/// The rule is narrower than Mermaid 13's, which takes every line of that start that ends in `{`:
/// an id starts with a letter, a digit or `_`, and is one that the other statements of the host can
/// name, so a line that already meant something keeps its meaning.
pub(crate) fn opener(rest: &str, host: Host) -> Option<Opener<'_>> {
    let after = rest.strip_prefix(KEYWORD)?;
    let head = skip_blanks(after);
    if head.len() == after.len() || !head.starts_with(|c: char| c == '_' || c.is_alphanumeric()) {
        return None;
    }
    let end = head.find(|c: char| {
        is_js_space(c)
            || matches!(
                c,
                '[' | ']' | '{' | '}' | '(' | ')' | '<' | '>' | '"' | '|' | '&' | ';' | ':' | ','
            )
            || matches!(c, '%' | '@')
    })?;
    let id = &head[..end];
    let mut tail = skip_blanks(&head[end..]);
    let mut title = ("", LabelType::Text);
    if let Some(bracket) = tail.strip_prefix('[') {
        let (text, after_title) = bracket_title(bracket)?;
        title = text;
        tail = skip_blanks(after_title);
    }
    let after_brace = tail.strip_prefix('{')?;
    let line_end = skip_blanks(after_brace);
    let opens = (line_end.is_empty() || line_end.starts_with('\n')) && host.reads_id(id);
    opens.then_some(Opener {
        id,
        title: title.0,
        label_type: title.1,
        len: rest.len() - after_brace.len(),
    })
}

/// A title and its kind.
type Title<'a> = (&'a str, LabelType);

/// The title after its `[`, and the text after its `]`: quoted, as a Markdown string between
/// backticks, or plain.
fn bracket_title(text: &str) -> Option<(Title<'_>, &str)> {
    if let Some(quoted) = skip_blanks(text).strip_prefix('"') {
        let end = quoted.find(['"', '\n'])?;
        let after = skip_blanks(quoted[end..].strip_prefix('"')?).strip_prefix(']')?;
        let title = &quoted[..end];
        let markdown = title
            .strip_prefix('`')
            .and_then(|inner| inner.strip_suffix('`'));
        return Some(match markdown {
            Some(inner) => ((js_trim(inner), LabelType::Markdown), after),
            None => ((js_trim(title), LabelType::String), after),
        });
    }
    let end = text.find(['[', ']', '"', '\n'])?;
    let after = text[end..].strip_prefix(']')?;
    Some(((js_trim(&text[..end]), LabelType::Text), after))
}

/// The offset of the `}` that closes the block whose body starts after the first line break of
/// `rest`. A line that ends in a `{` outside of quotes opens a level, and a line that starts with a
/// `}` closes one.
fn closing_brace(rest: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = rest.find('\n')? + 1;
    for line in rest[at..].split_inclusive('\n') {
        let content = skip_blanks(line);
        if content.starts_with('}') {
            if depth == 0 {
                return Some(at + line.len() - content.len());
            }
            depth -= 1;
        }
        if ends_in_brace(content) {
            depth += 1;
        }
        at += line.len();
    }
    None
}

/// Whether the last character of a line that is no blank is a `{` outside of quotes.
fn ends_in_brace(line: &str) -> bool {
    js_trim(line).ends_with('{') && line.matches('"').count().is_multiple_of(2)
}

/// The byte length of the block that starts at `at`, through its closing `}`. `None` when no block
/// starts there: the text is no opener, or it is not the start of a statement.
pub(crate) fn block_at(text: &str, at: usize, host: Host) -> Option<Result<usize, Unclosed>> {
    let rest = &text[at..];
    if !rest.starts_with(KEYWORD) {
        return None;
    }
    let before = text[..at].trim_end_matches(is_blank);
    let starts = before.is_empty()
        || before.ends_with('\n')
        || (host == Host::Flowchart && before.ends_with(';'));
    if !starts {
        return None;
    }
    let opener = opener(rest, host)?;
    Some(match closing_brace(rest) {
        Some(brace) => Ok(brace + 1),
        None => Err(Unclosed {
            id: opener.id.to_owned(),
        }),
    })
}

/// The bodies of the blocks that [`split`] found, handed out in source order.
pub(crate) struct Bodies<'a> {
    host: Host,
    found: std::slice::Iter<'a, Body>,
    source: Source<'a>,
    /// An offset in the source, and the number of its line.
    read: (usize, usize),
}

impl<'a> Bodies<'a> {
    /// `source` is the text that the host's grammar reads.
    pub(crate) fn new(host: Host, found: &'a [Body], source: Source<'a>) -> Self {
        Self {
            host,
            found: found.iter(),
            source,
            read: (0, source.first_line()),
        }
    }

    /// The model of the block with the source text `block` at `at`, which a scanner found with
    /// [`block_at`]. Text that was parsed without [`split`] still holds its body, which is then
    /// taken from it.
    pub(crate) fn block(&mut self, block: &str, at: usize) -> EmbeddedDiagram {
        let (read, line) = self.read;
        let line = line + self.source.text()[read..at].matches('\n').count();
        self.read = (at, line);
        let opener = opener(block, self.host).unwrap_or(Opener {
            id: "",
            title: "",
            label_type: LabelType::Text,
            len: block.len(),
        });
        let body = match self.found.as_slice().first() {
            Some(body) if body.id == opener.id => self.found.next().cloned(),
            _ => None,
        };
        let body = body.unwrap_or_else(|| {
            let lines = block.get(opener.len..).unwrap_or_default();
            let start = lines.find('\n').map_or(lines.len(), |index| index + 1);
            let end = lines.rfind('\n').map_or(start, |index| index.max(start));
            Body::new(opener.id, &lines[start..end], line)
        });
        EmbeddedDiagram {
            id: body.id,
            title: js_trim(&sanitize_text(opener.title)).to_owned(),
            label_type: opener.label_type,
            text: body.text,
            folded: false,
            line: body.line,
            indent: body.indent,
        }
    }
}

impl Body {
    /// The body as written, without the blanks that its lines have in common. A line of blanks
    /// does not count, and loses at most as many.
    fn new(id: &str, written: &str, line: usize) -> Self {
        let indent_of = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
        let indent = written
            .split('\n')
            .filter(|line| !js_trim(line).is_empty())
            .map(indent_of)
            .min()
            .unwrap_or(0);
        let lines: Vec<&str> = written
            .split('\n')
            .map(|line| &line[indent.min(indent_of(line))..])
            .collect();
        Self {
            id: id.to_owned(),
            text: lines.join("\n"),
            line,
            indent,
        }
    }
}

/// A block in the host's text: its id, the line of its opener, counted from 0, and the lines of its
/// body.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    id: String,
    line: usize,
    body: Range<usize>,
}

/// How often [`split`] looks for the blocks of a text. The second look settles every text whose
/// blocks do not change how the host around them is read.
const LOOKS: usize = 4;

/// Takes the blocks out of a host's text. `blocks` gives the offset and the text of every block
/// that the host's scanner finds, as far as it can read the text.
///
/// The scanner decides what a block is, because the same line may be a part of a label or a note.
/// It reads the text as the host's parser will: without comments and directives, and with its
/// entities encoded. The first look still sees the bodies, whose quotes and directives may reach
/// into the host, so the text is read again without the bodies found, until that finds the same.
pub(crate) fn split(
    prepared: &mut Prepared,
    host: Host,
    blocks: impl Fn(&str) -> Vec<(usize, usize)>,
) {
    let mut found = Vec::new();
    let may_open = |(at, _)| opener(&prepared.text[at..], host).is_some();
    if prepared.text.match_indices(KEYWORD).any(may_open) {
        for _ in 0..LOOKS {
            let again = find(&prepared.text, &found, host, &blocks);
            let settled = again == found;
            found = again;
            if settled {
                break;
            }
        }
    }
    let bodies = found
        .iter()
        .map(|block| {
            let written = &prepared.text[block.body.clone()];
            Body::new(
                &block.id,
                written.strip_suffix('\n').unwrap_or(written),
                block.line + 1 + prepared.line_offset,
            )
        })
        .collect();
    if !found.is_empty() {
        prepared.text = without_bodies(&prepared.text, &found);
    }
    prepared.blocks = Some(bodies);
}

/// The blocks that the scanner finds in `text` when it does not see the bodies of `known`.
fn find(
    text: &str,
    known: &[Found],
    host: Host,
    blocks: impl Fn(&str) -> Vec<(usize, usize)>,
) -> Vec<Found> {
    let scanned = encode_entities(&blank_hidden_lines(&without_bodies(text, known))) + "\n";
    let starts = line_starts(text);
    let start_of = |line: usize| starts.get(line).copied().unwrap_or(text.len());
    let mut line = 0;
    let mut read = 0;
    blocks(&scanned)
        .into_iter()
        .map(|(at, len)| {
            line += scanned[read..at].matches('\n').count();
            read = at;
            let block = &scanned[at..at + len];
            let last = line + block.matches('\n').count();
            Found {
                id: opener(block, host)
                    .map_or("", |opener| opener.id)
                    .to_owned(),
                line,
                body: start_of(line + 1)..start_of(last),
            }
        })
        .collect()
}

/// `prepared` after `split`, whether or not that has run.
pub(crate) fn ready(prepared: &Prepared, split: impl FnOnce(&mut Prepared)) -> Cow<'_, Prepared> {
    if prepared.blocks.is_some() {
        return Cow::Borrowed(prepared);
    }
    let mut prepared = prepared.clone();
    split(&mut prepared);
    Cow::Owned(prepared)
}

/// `text` with the bodies of `blocks` left out; their line breaks stay.
fn without_bodies(text: &str, blocks: &[Found]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for Found { body, .. } in blocks {
        out.push_str(&text[copied..body.start]);
        out.extend(text[body.clone()].matches('\n'));
        copied = body.end;
    }
    out.push_str(&text[copied..]);
    out
}

/// Where each line of `text` starts.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(index, _)| index + 1))
        .collect()
}
