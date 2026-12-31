//! Embedded diagrams: the `mermaid <id>["Title"] { … }` block that a flowchart and a state diagram
//! take as a statement. The line rules here are the ones both scanners share; where a statement may
//! start is the host's ([`Host`]).
//!
//! The text of a block is a diagram of its own, with its own comments, directives and front matter,
//! and the host never reads it. [`split`] therefore takes the bodies out of the host's text before
//! the host's directives and comments are read: their lines stay, empty, so that every line of the
//! host keeps its number. See `docs/decisions/0029-embedded-diagrams.md`.

use std::borrow::Cow;
use std::ops::Range;

use ferrigura_model::embed::EmbeddedDiagram;
use ferrigura_model::flowchart::LabelType;

use crate::error::Source;
use crate::preprocess::{Prepared, blank_comments, encode_entities, loose_directive_len};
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
    column: usize,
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
/// `}` closes one. The comments and directives of the body do not count.
fn closing_brace(rest: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = rest.find('\n')? + 1;
    let mut visible = String::new();
    while at < rest.len() {
        visible.clear();
        let (end, _) = copy_line(rest, at, &mut visible, whole_directive_len);
        let written = skip_blanks(&rest[at..end]);
        if written.starts_with('}') {
            if depth == 0 {
                return Some(end - written.len());
            }
            depth -= 1;
        }
        // What is left of a directive has no end, and is no text of the diagram either.
        let shown = visible.split("%%{").next().unwrap_or_default();
        if ends_in_brace(shown) && !skip_blanks(shown).starts_with("%%") {
            depth += 1;
        }
        at = end + 1;
    }
    None
}

/// The length of the directive at the start of `text`. One without its `}%%` ends at none: the next
/// directive's is not its own.
fn whole_directive_len(text: &str) -> Option<usize> {
    let open = "%%{".len();
    let next = text[open..].find("%%{");
    // The `%%` of the next one can be the end of this one: `%%{wrap}%%{init: {}}%%`.
    let own = next.map_or(text, |next| &text[..open + next + "%%".len()]);
    Some(own.find("}%%")? + "}%%".len())
}

/// Whether the last character of a line that is no blank is a `{` outside of quotes.
fn ends_in_brace(line: &str) -> bool {
    js_trim(line).ends_with('{') && line.matches('"').count().is_multiple_of(2)
}

/// Whether a statement of the host can start after the text `before`.
fn starts_statement(before: &str, host: Host) -> bool {
    let before = before.trim_end_matches(is_blank);
    before.is_empty()
        || before.ends_with('\n')
        || (host == Host::Flowchart && before.ends_with(';'))
}

/// The byte length of the block that starts at `at`, through its closing `}`. `None` when no block
/// starts there: the text is no opener, or it is not the start of a statement.
pub(crate) fn block_at(text: &str, at: usize, host: Host) -> Option<Result<usize, Unclosed>> {
    let rest = &text[at..];
    if !rest.starts_with(KEYWORD) {
        return None;
    }
    if !starts_statement(&text[..at], host) {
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
            let before = &self.source.text()[..at];
            let column = before
                .rfind('\n')
                .map_or(before, |newline| &before[newline + 1..]);
            Body::new(
                opener.id,
                &lines[start..end],
                (line, column.chars().count() + 1),
            )
        });
        EmbeddedDiagram {
            id: body.id,
            title: js_trim(&sanitize_text(opener.title)).to_owned(),
            label_type: opener.label_type,
            text: body.text,
            folded: false,
            line: body.line,
            column: body.column,
            indent: body.indent,
        }
    }
}

impl Body {
    /// The body as written, without the blanks that its lines have in common. A line of blanks
    /// does not count, and loses at most as many.
    /// `(line, column)` is the position of the opener.
    fn new(id: &str, written: &str, (line, column): (usize, usize)) -> Self {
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
            column,
            indent,
        }
    }
}

/// A block in the host's text.
#[derive(Debug)]
struct Found {
    /// The offset of the opener.
    at: usize,
    id: String,
    /// The number of line breaks before the opener in [`Reading::visible`].
    row: usize,
    /// The number of line breaks before the last line of the opener, which the body follows.
    line: usize,
    /// The number of characters before the opener on its line.
    column: usize,
    /// The lines of the body.
    body: Range<usize>,
}

/// A host's text as [`read`] reads it.
struct Reading {
    /// The text without its directives and the bodies of its blocks. Their line breaks stay.
    visible: String,
    found: Vec<Found>,
}

/// How many openers of a text can turn out to be none: those that [`split`] takes back, and those
/// without a closing `}`. Each one costs another look at the text.
const FALSE_OPENERS: usize = 16;

/// Takes the blocks out of a host's text. `scan` gives the offsets of the blocks that the host's
/// scanner finds, and the offset of its last token, which is the end of the text when it can read
/// all of it.
///
/// Every line that opens a block does so unless it is a part of something else, such as a label of
/// more than one line. Only the scanner knows that. It reads the text as the host's parser will:
/// without comments, directives and the bodies, and with its entities encoded. The first opener that
/// it passes over is none, and as the lines after it are then the host's, the text is read again.
pub(crate) fn split(
    prepared: &mut Prepared,
    host: Host,
    scan: impl Fn(&str) -> (Vec<usize>, usize),
) {
    let text = &prepared.text;
    let mut found = Vec::new();
    if text.contains(KEYWORD) {
        let mut others = Vec::new();
        found = loop {
            let Reading { visible, found } = read(text, host, &others);
            if found.is_empty() || others.len() == FALSE_OPENERS {
                break found;
            }
            let scanned = encode_entities(&blank_comments(&visible)) + "\n";
            match passed_over(&scanned, &found, scan(&scanned)) {
                Some(at) => others.push(at),
                None => break found,
            }
        };
    }
    let bodies = found
        .iter()
        .map(|block| {
            let written = &text[block.body.clone()];
            Body::new(
                &block.id,
                written.strip_suffix('\n').unwrap_or(written),
                (block.line + 1 + prepared.line_offset, block.column + 1),
            )
        })
        .collect();
    if !found.is_empty() {
        prepared.text = without_bodies(text, &found);
    }
    prepared.blocks = Some(bodies);
}

/// The first of the blocks `found` that the host's scanner read as something else. One after its
/// last token is not decided: the scanner stopped at an error, which the parser reports.
fn passed_over(
    scanned: &str,
    found: &[Found],
    (blocks, last): (Vec<usize>, usize),
) -> Option<usize> {
    let mut rows = blocks.into_iter().scan((0, 0), |(read, row), at| {
        *row += scanned[*read..at].matches('\n').count();
        *read = at;
        Some(*row)
    });
    let last_row = scanned[..last].matches('\n').count();
    found
        .iter()
        .find(|block| rows.all(|row| row != block.row) && block.row < last_row)
        .map(|block| block.at)
}

/// Reads a host's text line by line, and takes the body of each block out when its opener comes. So
/// a directive counts only where the host has it, and none reaches into a block or out of it. The
/// openers at `others` are none.
fn read(text: &str, host: Host, others: &[usize]) -> Reading {
    let mut visible = String::with_capacity(text.len());
    let mut found = Vec::new();
    let mut unclosed = 0;
    let mut at = 0;
    let mut row = 0;
    while at < text.len() {
        let start = visible.len();
        let (end, cuts) = copy_line(text, at, &mut visible, loose_directive_len);
        let mut next = (end + 1).min(text.len());
        let left_out = |offset: usize| -> usize {
            let before = cuts.iter().filter(|cut| cut.0 <= offset);
            before.map(|cut| cut.1).sum()
        };
        if let Some((offset, id)) = opener_in(&visible[start..], host)
            && let opener = at + offset + left_out(start + offset)
            && !others.contains(&opener)
            && unclosed < FALSE_OPENERS
        {
            if let Some(brace) = closing_brace(&text[end..]) {
                let line_start = |offset: usize| text[..offset].rfind('\n').map_or(0, |at| at + 1);
                let body = next..line_start(end + brace);
                next = body.end;
                found.push(Found {
                    at: opener,
                    id,
                    row,
                    line: row + text[at..end].matches('\n').count(),
                    column: text[line_start(opener)..opener].chars().count(),
                    body,
                });
            } else {
                unclosed += 1;
            }
        }
        let breaks = text[at..next].matches('\n').count();
        visible.extend(std::iter::repeat_n('\n', breaks));
        row += breaks;
        at = next;
    }
    Reading { visible, found }
}

/// Copies the line at `at` to `visible` without its directives, which can take line breaks along;
/// `directive_len` gives the length of one. Returns where the line ends, and the directives: where
/// each one is missing in `visible`, and its length.
fn copy_line(
    text: &str,
    mut at: usize,
    visible: &mut String,
    directive_len: fn(&str) -> Option<usize>,
) -> (usize, Vec<(usize, usize)>) {
    let mut cuts = Vec::new();
    loop {
        let rest = &text[at..];
        let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let Some(start) = line.find("%%{") else {
            visible.push_str(line);
            return (at + line.len(), cuts);
        };
        visible.push_str(&rest[..start]);
        at += start;
        match directive_len(&rest[start..]) {
            Some(len) => {
                cuts.push((visible.len(), len));
                at += len;
            }
            None => {
                visible.push_str("%%{");
                at += "%%{".len();
            }
        }
    }
}

/// The offset of the block opener that ends the line, and its id.
fn opener_in(line: &str, host: Host) -> Option<(usize, String)> {
    if skip_blanks(line).starts_with("%%") {
        return None;
    }
    line.match_indices(KEYWORD).find_map(|(at, _)| {
        if !starts_statement(&line[..at], host) {
            return None;
        }
        let opener = opener(&encode_entities(&line[at..]), host)?.id.to_owned();
        Some((at, opener))
    })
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
