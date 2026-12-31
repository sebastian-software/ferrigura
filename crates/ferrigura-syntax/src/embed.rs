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
use crate::preprocess::{LineEncoder, Prepared, blank_comments, loose_directive_len};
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
    /// The keyword of a diagram of this type.
    fn header(self) -> &'static str {
        match self {
            Self::Flowchart => "flowchart",
            Self::State => "stateDiagram",
        }
    }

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
    place: Place,
    indent: usize,
}

/// Where a block stands in the text around it. Lines and columns count from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    /// The line of the opener.
    line: usize,
    /// The column of the opener.
    column: usize,
    /// The first line of the body.
    text_line: usize,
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

/// The opener at `at`. `None` when no block starts there: the text is no opener, or it is not the
/// start of a statement.
pub(crate) fn opener_at(text: &str, at: usize, host: Host) -> Option<Opener<'_>> {
    let rest = &text[at..];
    if !rest.starts_with(KEYWORD) || !starts_statement(&text[..at], host) {
        return None;
    }
    opener(rest, host)
}

/// The byte length of the block that starts at `at`, through its closing `}`. `None` when no block
/// starts there.
pub(crate) fn block_at(text: &str, at: usize, host: Host) -> Option<Result<usize, Unclosed>> {
    let opener = opener_at(text, at, host)?;
    Some(match closing_brace(&text[at..]) {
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
            let place = Place {
                line,
                column: column.chars().count() + 1,
                text_line: line + 1,
            };
            Body::new(opener.id, &lines[start..end], place)
        });
        EmbeddedDiagram {
            id: body.id,
            title: js_trim(&sanitize_text(opener.title)).to_owned(),
            label_type: opener.label_type,
            text: body.text,
            folded: false,
            line: body.place.line,
            column: body.place.column,
            text_line: body.place.text_line,
            indent: body.indent,
        }
    }
}

impl Body {
    /// The body as written, without the blanks that its lines have in common. A line of blanks
    /// does not count, and loses at most as many.
    fn new(id: &str, written: &str, place: Place) -> Self {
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
            place,
            indent,
        }
    }
}

/// A host's scanner, which reads along while [`split`] goes through the host's text.
pub(crate) trait Along {
    /// Reads on in `text` up to the next opener that starts a statement, and returns its offset.
    /// The next call reads it as a block. The text of a call is the one of the call before with more
    /// lines at its end.
    ///
    /// `None` when the scanner does not get to an opener: it stops before a token that can go on
    /// after the end of `text`, and at one that no rule takes.
    fn next_opener(&mut self, text: &str) -> Option<usize>;

    /// The offset of the token that comes next.
    fn position(&self) -> usize;
}

/// Takes the blocks out of a host's text.
///
/// A line that looks like an opener can be a part of something else, such as a label of more than
/// one line, and only the scanner of the host knows that. So it reads along, and it sees the text as
/// the host's parser will: without comments, directives and the bodies, and with its entities
/// encoded. What comes after an opener has no say in whether it is one, as the line decides how that
/// text is read.
///
/// A scanner that waits for the end of a token looks at the text again and again. It does so only
/// when the text that it waits with has doubled, which keeps the time linear. When the token ends
/// before some of the openers in between, the reader goes back to the first one after it.
pub(crate) fn split(prepared: &mut Prepared, host: Host, scanner: &mut dyn Along) {
    let text = &prepared.text;
    let mut found = Vec::new();
    if text.contains(KEYWORD) {
        let mut reader = Reader::new(text, host);
        let mut waiting: Vec<Line> = Vec::new();
        let mut due = 0;
        loop {
            let line = reader.next_opener_line();
            let at_end = line.is_none();
            waiting.extend(line);
            if !at_end && reader.scanned.len() < due {
                continue;
            }
            if waiting.is_empty() {
                break;
            }
            if let Some(opener) = scanner.next_opener(&reader.scanned) {
                let line = waiting.drain(..).find(|line| opener < line.scanned);
                // The parser reports a block that has no end, so the text after it does not matter.
                let Some(block) = line.and_then(|line| reader.take_block(&line, opener)) else {
                    break;
                };
                found.push(block);
                due = 0;
            } else if at_end {
                break;
            } else {
                waiting.clear();
                let read = scanner.position();
                due = read + 2 * (reader.scanned.len() - read);
            }
        }
    }
    let bodies = found
        .iter()
        .map(|Found { id, body, place }| {
            let written = &text[body.clone()];
            let place = Place {
                line: place.line + prepared.line_offset,
                text_line: place.text_line + prepared.line_offset,
                ..*place
            };
            Body::new(id, written.strip_suffix('\n').unwrap_or(written), place)
        })
        .collect();
    if !found.is_empty() {
        prepared.text = without_bodies(text, &found);
    }
    prepared.blocks = Some(bodies);
}

/// A block in the host's text.
struct Found {
    id: String,
    /// The lines of the body.
    body: Range<usize>,
    place: Place,
}

/// A host's text, read line by line for its scanner. A body is taken out when its opener is known.
/// So a directive counts only where the host has it, and none reaches into a block or out of it.
struct Reader<'a> {
    text: &'a str,
    host: Host,
    /// The offset of the next line.
    at: usize,
    /// The lines before it as the scanner reads them. Each line break of the text is there.
    scanned: String,
    encoder: LineEncoder,
    /// An offset in the text, and the number of its line.
    counted: (usize, usize),
}

/// A line that looks like it opens a block, and the reader's state after it.
struct Line {
    /// The line in the host's text, which ends after the last of its directives.
    written: Range<usize>,
    /// The length of [`Reader::scanned`].
    scanned: usize,
    encoder: LineEncoder,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, host: Host) -> Self {
        Self {
            text,
            host,
            at: 0,
            scanned: String::with_capacity(text.len() + 1),
            encoder: LineEncoder::new(text, host.header()),
            counted: (0, 1),
        }
    }

    /// Reads on through the next line that looks like it opens a block.
    fn next_opener_line(&mut self) -> Option<Line> {
        let mut line = String::new();
        while self.at < self.text.len() {
            let start = self.at;
            line.clear();
            let (end, _) = copy_line(self.text, start, &mut line, loose_directive_len);
            line.push('\n');
            let from = self.scanned.len();
            self.encoder.push(&blank_comments(&line), &mut self.scanned);
            let opens = self.scanned[from..]
                .match_indices(KEYWORD)
                .any(|(at, _)| opener_at(&self.scanned[from..], at, self.host).is_some());
            self.add_line_breaks(start..end);
            self.at = (end + 1).min(self.text.len());
            if opens {
                return Some(Line {
                    written: start..end,
                    scanned: self.scanned.len(),
                    encoder: self.encoder,
                });
            }
        }
        None
    }

    /// Goes back to the end of `line`, takes out the body of the block that it opens at `opener` of
    /// [`scanned`](Self::scanned), and goes on after that. `None` when the block has no end.
    fn take_block(&mut self, line: &Line, opener: usize) -> Option<Found> {
        self.scanned.truncate(line.scanned);
        self.encoder = line.encoder;
        let end = line.written.end;
        let brace = end + closing_brace(&self.text[end..])?;
        let body = end + 1..self.line_start(brace);
        self.at = body.end;
        let written = self.written_offset(line, opener);
        let column = self.text[self.line_start(written)..written].chars();
        let place = Place {
            column: column.count() + 1,
            line: self.line_number(written),
            text_line: self.line_number(body.start),
        };
        let id = opener_at(&self.scanned, opener, self.host)?.id.to_owned();
        self.add_line_breaks(body.clone());
        Some(Found { id, body, place })
    }

    /// Adds the line breaks of a part of the text that the scanner does not see.
    fn add_line_breaks(&mut self, part: Range<usize>) {
        self.scanned.extend(self.text[part].matches('\n'));
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text[..offset]
            .rfind('\n')
            .map_or(0, |newline| newline + 1)
    }

    /// The offset in the text of the opener at `opener` of [`scanned`](Self::scanned). Entities and
    /// directives move it on its line, but the keywords stay in their order.
    fn written_offset(&self, line: &Line, opener: usize) -> usize {
        let mut visible = String::new();
        let start = line.written.start;
        let (_, cuts) = copy_line(self.text, start, &mut visible, loose_directive_len);
        let after = self.scanned[opener..].matches(KEYWORD).count();
        let offset = visible
            .rmatch_indices(KEYWORD)
            .nth(after - 1)
            .map_or(0, |(at, _)| at);
        let before = cuts.iter().filter(|cut| cut.0 <= offset);
        start + offset + before.map(|cut| cut.1).sum::<usize>()
    }

    /// The number of the line at `offset`, which is not before the one of the last call.
    fn line_number(&mut self, offset: usize) -> usize {
        let (counted, line) = self.counted;
        let line = line + self.text[counted..offset].matches('\n').count();
        self.counted = (offset, line);
        line
    }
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
    let line_end = |at: usize| text[at..].find('\n').map_or(text.len(), |len| at + len);
    let mut end = line_end(at);
    let mut cuts = Vec::new();
    while let Some(start) = text[at..end].find("%%{") {
        visible.push_str(&text[at..at + start]);
        at += start;
        if let Some(len) = directive_len(&text[at..]) {
            cuts.push((visible.len(), len));
            at += len;
            if at > end {
                end = line_end(at);
            }
        } else {
            visible.push_str("%%{");
            at += "%%{".len();
        }
    }
    visible.push_str(&text[at..end]);
    (end, cuts)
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
