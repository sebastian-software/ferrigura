//! Label text as Mermaid 13 reads it: the one rule every diagram type's labels follow.
//!
//! Mermaid 13 reads every label with one handler in its core (`packages/core/src/text`): the
//! character references it decodes (`entities.ts`, decisions D561 and D709 of its log), how a label
//! as written becomes the text and the mode that label layout takes (`label-source.ts`, D797,
//! D798, D799), and how a line of that text becomes styled pieces (`label.ts`, D562, D710, D801).
//! This module is the port of that rule, and the renderers read labels through it.
//!
//! - **Entities.** A small named set decodes (the 45 names of [`NAMED`] that labels use and the
//!   25 ASCII punctuation names, `colon`, `percnt` and the like), and every numeric reference. A
//!   numeric reference and one of HTML's legacy names need no `;`. Any other name stays as
//!   written, and so does a Mermaid code (`#name;`) whose name the set does not hold
//!   ([`decode_code`]).
//! - **Tags.** `<br>` breaks the line, `<b>`/`<strong>` draw bold, `<i>`/`<em>` italic,
//!   `<u>`/`<ins>` underlined, `<s>`/`<strike>`/`<del>` struck through, and `<sub>`/`<sup>` smaller
//!   below or above the baseline (D566, D710). A tag holds until it is closed, across the lines of
//!   the label. Any other tag is drawn as the text it is written as.
//! - **Line breaks.** A written `\n` breaks the line in every label, as `<br>` does, except in
//!   `$$…$$` math. Blank lines between lines and breaks at the end are dropped.
//! - **Markdown.** A label is Markdown when it is a quoted markdown string (`` "`…`" ``), when the
//!   parser marked it as one, or when `markdownAlwaysOn` is set for its diagram. Markdown reads
//!   `**`/`__` bold, `*`/`_` italic, code spans, backslash escapes and `- `/`* ` list items. Any
//!   other label is plain: its Markdown is drawn as written.

use std::borrow::Cow;

/// The named character references a label decodes, as Mermaid 13's core table has them. The first
/// twenty are HTML's legacy names, which decode without `;` as well (D709).
pub const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("nbsp", "\u{a0}"),
    ("shy", "\u{ad}"),
    ("copy", "\u{a9}"),
    ("reg", "\u{ae}"),
    ("deg", "\u{b0}"),
    ("plusmn", "\u{b1}"),
    ("times", "\u{d7}"),
    ("divide", "\u{f7}"),
    ("middot", "\u{b7}"),
    ("sect", "\u{a7}"),
    ("para", "\u{b6}"),
    ("pound", "\u{a3}"),
    ("yen", "\u{a5}"),
    ("cent", "\u{a2}"),
    ("laquo", "\u{ab}"),
    ("raquo", "\u{bb}"),
    ("apos", "'"),
    ("trade", "\u{2122}"),
    ("bull", "\u{2022}"),
    ("hellip", "\u{2026}"),
    ("ndash", "\u{2013}"),
    ("mdash", "\u{2014}"),
    ("lsquo", "\u{2018}"),
    ("rsquo", "\u{2019}"),
    ("ldquo", "\u{201c}"),
    ("rdquo", "\u{201d}"),
    ("euro", "\u{20ac}"),
    ("larr", "\u{2190}"),
    ("rarr", "\u{2192}"),
    ("uarr", "\u{2191}"),
    ("darr", "\u{2193}"),
    ("harr", "\u{2194}"),
    ("rArr", "\u{21d2}"),
    ("lArr", "\u{21d0}"),
    ("hArr", "\u{21d4}"),
    ("ne", "\u{2260}"),
    ("le", "\u{2264}"),
    ("ge", "\u{2265}"),
    ("infin", "\u{221e}"),
    ("check", "\u{2713}"),
    ("hearts", "\u{2665}"),
    ("colon", ":"),
    ("semi", ";"),
    ("vert", "|"),
    ("verbar", "|"),
    ("lpar", "("),
    ("rpar", ")"),
    ("lsqb", "["),
    ("rsqb", "]"),
    ("lcub", "{"),
    ("rcub", "}"),
    ("num", "#"),
    ("excl", "!"),
    ("quest", "?"),
    ("commat", "@"),
    ("equals", "="),
    ("plus", "+"),
    ("comma", ","),
    ("period", "."),
    ("sol", "/"),
    ("bsol", "\\"),
    ("grave", "`"),
    ("lowbar", "_"),
    ("percnt", "%"),
    ("dollar", "$"),
    ("ast", "*"),
];

/// How many names at the start of [`NAMED`] are legacy names.
const LEGACY: usize = 20;

fn named(name: &str) -> Option<&'static str> {
    NAMED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| *value)
}

fn legacy(name: &str) -> Option<&'static str> {
    NAMED[..LEGACY]
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| *value)
}

/// The character reference that starts at byte `at` of `source` (an `&`), as HTML reads one in
/// text (D709): `&#` and decimal digits, `&#x` and hex digits, or `&` and a name, each with an
/// optional `;`. Returns the text it stands for and its length in bytes, or `None` when no
/// reference starts there or its name is unknown. A numeric reference needs no `;`; a name of the
/// table needs its `;`, unless it is or starts with a legacy name, of which the longest wins.
#[must_use]
pub fn entity_at(source: &str, at: usize) -> Option<(Cow<'static, str>, usize)> {
    let rest = source.get(at..)?.strip_prefix('&')?;
    let bytes = rest.as_bytes();
    if let Some(number) = rest.strip_prefix('#') {
        let (digits, radix, prefix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, 2),
            None => (number, 10, 1),
        };
        let length = digits
            .bytes()
            .take_while(|byte| {
                if radix == 16 {
                    byte.is_ascii_hexdigit()
                } else {
                    byte.is_ascii_digit()
                }
            })
            .count();
        if length == 0 {
            return None;
        }
        let value = digits[..length].bytes().fold(0u64, |value, byte| {
            let digit = u64::from(char::from(byte).to_digit(radix).unwrap_or(0));
            value.saturating_mul(u64::from(radix)).saturating_add(digit)
        });
        let semi = usize::from(digits[length..].starts_with(';'));
        return Some((
            Cow::Owned(numeric(value).to_string()),
            1 + prefix + length + semi,
        ));
    }
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    let length = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric())
        .count();
    let name = &rest[..length];
    if rest[length..].starts_with(';')
        && let Some(value) = named(name)
    {
        return Some((Cow::Borrowed(value), 1 + length + 1));
    }
    (2..=length)
        .rev()
        .find_map(|end| legacy(&name[..end]).map(|value| (Cow::Borrowed(value), 1 + end)))
}

/// A numeric reference's character: NUL, a surrogate and a code point out of range are U+FFFD, as
/// in HTML.
fn numeric(value: u64) -> char {
    u32::try_from(value)
        .ok()
        .filter(|&code| code > 0)
        .and_then(char::from_u32)
        .unwrap_or('\u{fffd}')
}

/// `text` with every character reference [`entity_at`] knows decoded, in one pass: `decodeEntities`
/// of Mermaid 13. A reference it does not know stays as written, and a decoded `&` does not start
/// another reference.
#[must_use]
pub fn decode_label_entities(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut index = 0;
    while let Some(offset) = text[index..].find('&') {
        let at = index + offset;
        // `/&[#\w]+;?/`: the reference is read within the `#`, word characters and `;` after `&`.
        let word = text[at + 1..]
            .bytes()
            .take_while(|&byte| byte == b'#' || byte == b'_' || byte.is_ascii_alphanumeric())
            .count();
        if word == 0 {
            index = at + 1;
            continue;
        }
        let end = at + 1 + word + usize::from(text[at + 1 + word..].starts_with(';'));
        let reference = &text[at..end];
        if let Some((value, length)) = entity_at(reference, 0) {
            out.push_str(&text[copied..at]);
            out.push_str(&value);
            out.push_str(&reference[length..]);
            copied = end;
        }
        index = end;
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// The reference a Mermaid code `#name;` stands for, from the name between `#` and `;` (D561): a
/// number is `&#number;`, and a name that [`entity_at`] reads is `&name;`. Any other name is
/// written back as the author wrote it, `#name;`.
#[must_use]
pub fn decode_code(name: &str) -> String {
    if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()) {
        return format!("&#{name};");
    }
    let reference = format!("&{name};");
    if entity_at(&reference, 0).is_some() {
        reference
    } else {
        format!("#{name};")
    }
}

/// `text` with each Mermaid code (`#name;`, `#123;`) written as the reference it stands for
/// ([`decode_code`]), for text the parser did not encode. A code labels do not decode stays as
/// written.
#[must_use]
pub fn decode_codes(text: &str) -> Cow<'_, str> {
    if !text.contains('#') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('#') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let length = after
            .bytes()
            .take_while(|&byte| byte == b'_' || byte.is_ascii_alphanumeric())
            .count();
        if length > 0 && after[length..].starts_with(';') {
            out.push_str(&decode_code(&after[..length]));
            rest = &after[length + 1..];
        } else {
            out.push('#');
            rest = after;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// How a label's text is read: `LabelMarkup` of Mermaid 13's core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelMarkup {
    /// Character references, `<br>` and the drawn tags; Markdown is text.
    Plain,
    /// Plain, and Markdown: emphasis, code spans, backslash escapes and list items.
    Markdown,
}

/// A label as label layout takes it: `labelSource` of Mermaid 13 (D797).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelSource<'a> {
    /// The text, with each written `\n` a `<br>`, without blank lines and the breaks at its end.
    pub text: Cow<'a, str>,
    /// How the text is read.
    pub markup: LabelMarkup,
}

/// Reads a label as written (D797). A quoted markdown string (`` "`…`" ``, with no backtick inside
/// the outer pair) is Markdown without its wrapper, and so is a label the parser marked
/// (`markdown`) or any label when `always_on` (`markdownAlwaysOn`) is set. Any other label is
/// plain. In every label a written `\n` (either case) breaks the line as `<br>` does, except in
/// `$$…$$`; blank lines between lines and the breaks at the end are dropped.
#[must_use]
pub fn label_source(label: &str, markdown: bool, always_on: bool) -> LabelSource<'_> {
    let read = label.contains(['`', '\\', '\n'])
        || label
            .chars()
            .next_back()
            .is_some_and(|last| last <= ' ' || last == '>');
    let quoted = if markdown || !read {
        None
    } else {
        quoted_markdown(label.trim_matches(is_js_space))
    };
    let markup = if markdown || quoted.is_some() || always_on {
        LabelMarkup::Markdown
    } else {
        LabelMarkup::Plain
    };
    if !read {
        return LabelSource {
            text: Cow::Borrowed(label),
            markup,
        };
    }
    let breaks = written_breaks(quoted.unwrap_or(label));
    let text = without_end_breaks(&without_blank_lines(&breaks)).to_owned();
    LabelSource {
        text: Cow::Owned(text),
        markup,
    }
}

/// The text of a quoted markdown string (`"` followed by a backtick, text without backticks, and a
/// backtick followed by `"`), or `None`.
#[must_use]
pub fn quoted_markdown(label: &str) -> Option<&str> {
    let inner = label.strip_prefix("\"`")?.strip_suffix("`\"")?;
    (!inner.contains('`')).then_some(inner)
}

/// `/\$\$[\s\S]*?\$\$|\\n/gi`: each written `\n` (a backslash and an `n`, either case) becomes
/// `<br>`, and `$$…$$` is passed over. A renderer that splits its own lines at `<br>` reads a
/// written `\n` as a break through this (decision D797 of Mermaid 13's log).
#[must_use]
pub fn written_breaks(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while !rest.is_empty() {
        let math = rest.find("$$");
        let written = rest
            .as_bytes()
            .windows(2)
            .position(|pair| pair[0] == b'\\' && pair[1].eq_ignore_ascii_case(&b'n'));
        match (math, written) {
            (Some(open), written) if written.is_none_or(|at| open < at) => {
                let Some(close) = rest[open + 2..].find("$$") else {
                    // No closing `$$`: the `$$` is text, and the search goes on after it.
                    out.push_str(&rest[..open + 2]);
                    rest = &rest[open + 2..];
                    continue;
                };
                let end = open + 2 + close + 2;
                out.push_str(&rest[..end]);
                rest = &rest[end..];
            }
            (_, Some(at)) => {
                out.push_str(&rest[..at]);
                out.push_str("<br>");
                rest = &rest[at + 2..];
            }
            (_, None) => {
                out.push_str(rest);
                rest = "";
            }
        }
    }
    Cow::Owned(out)
}

/// `replace(/\n\s*\n/g, '\n')`: a blank line between two lines goes.
fn without_blank_lines(text: &str) -> Cow<'_, str> {
    if !text.contains('\n') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        // `\s*` is greedy and backtracks to the last newline of the run of white space.
        let run = after
            .char_indices()
            .take_while(|&(_, c)| is_js_space(c))
            .last()
            .map_or(0, |(index, c)| index + c.len_utf8());
        match after[..run].rfind('\n') {
            Some(last) => {
                out.push('\n');
                rest = &after[last + 1..];
            }
            None => {
                out.push('\n');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// `withoutEndBreaks`: the text without the blanks (`<= ' '`) and `<br>` tags at its end.
#[must_use]
pub fn without_end_breaks(text: &str) -> &str {
    let mut end = text.len();
    loop {
        while text[..end].chars().next_back().is_some_and(|c| c <= ' ') {
            end -= 1;
        }
        let Some(open) = text[..end].rfind('<') else {
            return &text[..end];
        };
        if br_tag_length(&text[open..end]) == Some(end - open) {
            end = open;
        } else {
            return &text[..end];
        }
    }
}

/// The length of `/<br\s*\/?>/i` at the start of `text`, or `None`.
fn br_tag_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.len() < 4 || bytes[0] != b'<' || !bytes[1..3].eq_ignore_ascii_case(b"br") {
        return None;
    }
    let mut index = 3;
    for c in text[3..].chars() {
        if !is_js_space(c) {
            break;
        }
        index += c.len_utf8();
    }
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    (bytes.get(index) == Some(&b'>')).then_some(index + 1)
}

/// JavaScript's `\s`.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// The style bit of bold text.
pub const BOLD: u8 = 1;
/// The style bit of italic text.
pub const ITALIC: u8 = 2;
/// The style bit of a code span, drawn in a monospace face.
pub const CODE: u8 = 4;
/// The style bit of subscript text, smaller and below the baseline (`<sub>`).
pub const SUB: u8 = 8;
/// The style bit of superscript text, smaller and above the baseline (`<sup>`).
pub const SUP: u8 = 16;
/// The style bit of underlined text (`<u>`, `<ins>`).
pub const UNDERLINE: u8 = 32;
/// The style bit of struck-through text (`<s>`, `<strike>`, `<del>`).
pub const STRIKE: u8 = 64;

/// The bits a tag can set, in the order of [`TagDepths`].
const TAG_BITS: [u8; 6] = [BOLD, ITALIC, SUB, SUP, UNDERLINE, STRIKE];

/// How deep each tag of [`TAG_BITS`] is open: Mermaid 13's `tags`, which a label keeps from one
/// line to the next.
type TagDepths = [usize; 6];

/// A run of a line in one style: its text, decoded, and its style bits ([`BOLD`], [`ITALIC`],
/// [`CODE`], [`SUB`], [`SUP`], [`UNDERLINE`], [`STRIKE`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// The text as it is drawn.
    pub text: String,
    /// The style bits.
    pub style: u8,
}

/// The bullets of a list item, top level and nested.
const BULLETS: [&str; 2] = ["\u{2022} ", "\u{25e6} "];

/// The lines of a label read as `markup` takes it, each a list of styled pieces with its white
/// space collapsed and trimmed. A list item's line starts with its bullet. `text` is the text of a
/// [`LabelSource`].
#[must_use]
pub fn label_lines(text: &str, markup: LabelMarkup) -> Vec<Vec<Piece>> {
    let markdown = markup == LabelMarkup::Markdown;
    let lines = source_lines(text);
    let mut tags = TagDepths::default();
    if !markdown {
        return lines
            .iter()
            .map(|line| tidy(inline(line, false, &mut tags)))
            .collect();
    }
    let common = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    // A Markdown label without text is one empty line, as a plain one is.
    let mut out = Vec::new();
    let mut top: Option<usize> = None;
    for raw in &lines {
        if raw.trim().is_empty() {
            continue;
        }
        let line = raw.get(common..).unwrap_or(raw);
        match bullet(line) {
            None => out.push(tidy(inline(line, true, &mut tags))),
            Some((indent, length)) => {
                let nested = top.is_some_and(|top| indent > top);
                if !nested {
                    top = Some(indent);
                }
                let mut pieces = vec![Piece {
                    text: BULLETS[usize::from(nested)].to_owned(),
                    style: 0,
                }];
                pieces.extend(tidy(inline(&line[length..], true, &mut tags)));
                out.push(pieces);
            }
        }
    }
    if out.is_empty() {
        out.push(Vec::new());
    }
    out
}

/// `text.replace(/<br\s*\/?>|\r\n?/gi, '\n').split('\n')`.
fn source_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let length = match byte {
            b'\n' => 1,
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => 2,
            b'\r' => 1,
            b'<' => br_tag_length(&text[index..]).unwrap_or(0),
            _ => 0,
        };
        if length > 0 {
            lines.push(&text[start..index]);
            start = index + length;
        }
        index += length.max(1);
    }
    lines.push(&text[start..]);
    lines
}

/// `/^([ \t]*)[-*] +(?=\S)/`: the indentation of a list item and the length of its marker.
fn bullet(line: &str) -> Option<(usize, usize)> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let after = &line[indent..];
    let marker = after.strip_prefix(['-', '*'])?;
    let spaces = marker.len() - marker.trim_start_matches(' ').len();
    if spaces == 0 {
        return None;
    }
    let next = marker[spaces..].chars().next()?;
    (!is_js_space(next)).then_some((indent, indent + 1 + spaces))
}

/// The tags a label draws, with the style bit each sets; `br` sets none (`TAG_STYLE` of Mermaid
/// 13's `formatting-tag.ts`).
fn tag_style(name: &str) -> Option<u8> {
    match name.to_ascii_lowercase().as_str() {
        "br" => Some(0),
        "b" | "strong" => Some(BOLD),
        "i" | "em" => Some(ITALIC),
        "sub" => Some(SUB),
        "sup" => Some(SUP),
        "u" | "ins" => Some(UNDERLINE),
        "s" | "strike" | "del" => Some(STRIKE),
        _ => None,
    }
}

/// The drawn tag at the start of `source`, `/<(\/?)(name)(?:\s[^<>]*)?\/?>/i`: its length, whether
/// it closes, and its style bit.
fn formatting_tag(source: &str) -> Option<(usize, bool, u8)> {
    let rest = source.strip_prefix('<')?;
    let (closing, rest) = match rest.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let name_length = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let style = tag_style(&rest[..name_length])?;
    let after = &rest[name_length..];
    let tail = match after.chars().next()? {
        '>' => 1,
        '/' if after[1..].starts_with('>') => 2,
        c if is_js_space(c) => {
            // `\s[^<>]*` is greedy; it gives back a `/` before the `>`.
            let body = after.find(['<', '>'])?;
            if !after[body..].starts_with('>') {
                return None;
            }
            body + 1
        }
        _ => return None,
    };
    Some((
        1 + usize::from(closing) + name_length + tail,
        closing,
        style,
    ))
}

/// `[!-/:-@[-`{-~]`: the ASCII punctuation a backslash escapes in Markdown.
fn is_escapable(c: char) -> bool {
    c.is_ascii_punctuation()
}

/// The length (1, or 2 for bold) of the emphasis mark `mark` at byte `at` when it opens or closes
/// emphasis, given the bits already open; 0 when it is text: `emphasisAt`.
fn emphasis_at(source: &str, at: usize, mark: char, marked: u8) -> usize {
    let double = source[at + 1..].starts_with(mark);
    let length = if double { 2 } else { 1 };
    let prev = source[..at].chars().next_back().unwrap_or(' ');
    let next = source[at + length..].chars().next().unwrap_or(' ');
    let opening = marked & (if double { BOLD } else { ITALIC }) == 0;
    let can = if opening {
        let closer = if double {
            format!("{mark}{mark}")
        } else {
            mark.to_string()
        };
        // The closer is searched from after the character that follows the mark.
        let skip = source[at + length..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        !is_js_space(next)
            && source
                .get(at + length + skip..)
                .is_some_and(|rest| rest.contains(&closer))
    } else {
        !is_js_space(prev)
    };
    let word = |c: char| c == '_' || c.is_ascii_alphanumeric();
    let intra_word = mark == '_' && word(prev) && word(next);
    if can && !intra_word { length } else { 0 }
}

/// One line of a label as styled pieces: the drawn tags, character references, and in Markdown
/// emphasis, code spans and backslash escapes (`inline` of Mermaid 13's `label.ts`). `tags` holds
/// the tags open from the lines before, and the line leaves its own open for the next.
fn inline(source: &str, markdown: bool, tags: &mut TagDepths) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut marked = 0;
    let flush = |out: &mut Vec<Piece>, text: &mut String, style: u8| {
        if !text.is_empty() {
            out.push(Piece {
                text: std::mem::take(text),
                style,
            });
        }
    };
    let restyle = |marked: u8, tags: &TagDepths| -> u8 {
        TAG_BITS
            .iter()
            .zip(tags)
            .filter(|(_, depth)| **depth > 0)
            .fold(marked, |next, (bit, _)| next | bit)
    };
    let mut style = restyle(0, tags);
    let mut index = 0;
    let special: &[char] = if markdown {
        &['<', '&', '\\', '`', '*', '_']
    } else {
        &['<', '&']
    };
    while index < source.len() {
        // The text up to the next character that can start markup is drawn as it is.
        let length = source[index..]
            .find(special)
            .unwrap_or(source.len() - index);
        text.push_str(&source[index..index + length]);
        index += length;
        let Some(c) = source[index..].chars().next() else {
            break;
        };
        if c == '<'
            && let Some((length, closing, bit)) = formatting_tag(&source[index..])
        {
            if let Some(slot) = TAG_BITS.iter().position(|&known| known == bit) {
                tags[slot] = if closing {
                    tags[slot].saturating_sub(1)
                } else {
                    tags[slot] + 1
                };
            }
            let next = restyle(marked, tags);
            if next != style {
                flush(&mut out, &mut text, style);
                style = next;
            }
            index += length;
            continue;
        }
        if c == '&'
            && let Some((value, length)) = entity_at(source, index)
        {
            text.push_str(&value);
            index += length;
            continue;
        }
        if markdown {
            if c == '\\'
                && let Some(next) = source[index + 1..].chars().next()
                && is_escapable(next)
            {
                text.push(next);
                index += 1 + next.len_utf8();
                continue;
            }
            if c == '`'
                && let Some(end) = source[index + 1..].find('`')
                && end > 0
            {
                flush(&mut out, &mut text, style);
                out.push(Piece {
                    text: source[index + 1..index + 1 + end].to_owned(),
                    style: style | CODE,
                });
                index += end + 2;
                continue;
            }
            if c == '*' || c == '_' {
                let length = emphasis_at(source, index, c, marked);
                if length > 0 {
                    marked ^= if length == 2 { BOLD } else { ITALIC };
                    let next = restyle(marked, tags);
                    if next != style {
                        flush(&mut out, &mut text, style);
                        style = next;
                    }
                    index += length;
                    continue;
                }
            }
        }
        text.push(c);
        index += c.len_utf8();
    }
    flush(&mut out, &mut text, style);
    out
}

/// `text` with its white space collapsed (`[ \t]+` to one space), without the space at its start
/// when it follows a space.
fn collapse(text: &str, after_space: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = after_space;
    for c in text.chars() {
        if c == ' ' || c == '\t' {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

/// White space collapsed within and across pieces (`[ \t]+` to one space), pieces of one style
/// next to each other joined, and the line trimmed.
fn tidy(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    let mut space = true;
    for piece in pieces {
        let bytes = piece.text.as_bytes();
        let collapsed = !(space && bytes.first() == Some(&b' '))
            && !bytes.contains(&b'\t')
            && !bytes.windows(2).any(|pair| pair == b"  ");
        let text = if collapsed {
            piece.text
        } else {
            collapse(&piece.text, space)
        };
        if text.is_empty() {
            continue;
        }
        space = text.ends_with(' ');
        // Pieces of one style next to each other are one run (`mergePieces`).
        match out.last_mut() {
            Some(last) if last.style == piece.style => last.text.push_str(&text),
            _ => out.push(Piece {
                text,
                style: piece.style,
            }),
        }
    }
    if let Some(last) = out.last_mut()
        && last.text.ends_with(' ')
    {
        last.text.pop();
    }
    out.retain(|piece| !piece.text.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emphasis_opens_before_a_character_of_several_bytes() {
        let lines = label_lines("**→** *漢*", LabelMarkup::Markdown);
        let pieces: Vec<(&str, u8)> = lines[0]
            .iter()
            .map(|piece| (piece.text.as_str(), piece.style))
            .collect();
        assert_eq!(pieces, [("→", BOLD), (" ", 0), ("漢", ITALIC)]);
    }

    fn runs(label: &str, markdown: bool, always_on: bool) -> Vec<Vec<(String, u8)>> {
        let source = label_source(label, markdown, always_on);
        label_lines(&source.text, source.markup)
            .into_iter()
            .map(|line| line.into_iter().map(|p| (p.text, p.style)).collect())
            .collect()
    }

    fn plain(label: &str) -> Vec<Vec<(String, u8)>> {
        runs(label, false, false)
    }

    fn line(pieces: &[(&str, u8)]) -> Vec<(String, u8)> {
        pieces.iter().map(|(t, s)| ((*t).to_owned(), *s)).collect()
    }

    #[test]
    fn a_character_that_starts_no_markup_is_text() {
        for text in ["a < b & c", "2 * 3 _ 4", "a \\b", "a ` b", "&", "a_b_c"] {
            assert_eq!(runs(text, true, false), [line(&[(text, 0)])], "{text}");
        }
    }

    #[test]
    fn a_numeric_reference_needs_a_digit() {
        assert_eq!(entity_at("&#;", 0), None);
        assert_eq!(entity_at("&#x;", 0), None);
        assert_eq!(decode_codes("no codes"), "no codes");
    }

    #[test]
    fn readers_return_nothing_where_nothing_starts() {
        assert_eq!(entity_at("&amp;", 9), None);
        assert_eq!(entity_at("amp;", 0), None);
        assert_eq!(entity_at("&;", 0), None);
        assert_eq!(quoted_markdown("\"`open"), None);
        assert_eq!(bullet("-  "), None);
        assert_eq!(formatting_tag("b>"), None);
        assert_eq!(formatting_tag("<b"), None);
        assert_eq!(formatting_tag("<b x"), None);
    }

    #[test]
    fn an_unclosed_math_block_is_text() {
        assert_eq!(written_breaks("a $$ b\\nc"), "a $$ b<br>c");
    }

    #[test]
    fn reads_the_line_ends_and_blank_runs_of_a_label() {
        assert_eq!(
            plain("a\r\nb\rc"),
            [line(&[("a", 0)]), line(&[("b", 0)]), line(&[("c", 0)])]
        );
        assert_eq!(
            label_lines("a\n\nb", LabelMarkup::Markdown).len(),
            2,
            "a blank Markdown line is dropped"
        );
        assert_eq!(
            label_lines("", LabelMarkup::Markdown),
            [Vec::<Piece>::new()]
        );
        let tidied: Vec<String> = label_lines("<b> </b>a  b ", LabelMarkup::Plain)[0]
            .iter()
            .map(|piece| piece.text.clone())
            .collect();
        assert_eq!(tidied, ["a b"]);
    }

    #[test]
    fn reads_tags_with_attributes_self_closing_and_malformed() {
        // A `<br>` with attributes is a tag that does not break the line, as in Mermaid 13.
        assert_eq!(plain("a<br class=\"x\">b"), [line(&[("ab", 0)])]);
        // Only a `/` before the name closes a tag, so `<b/>` opens bold.
        assert_eq!(plain("a<b/>c"), [line(&[("a", 0), ("c", BOLD)])]);
        assert_eq!(plain("<b x<y"), [line(&[("<b x<y", 0)])]);
        assert_eq!(plain("<b1>"), [line(&[("<b1>", 0)])]);
        assert_eq!(plain("<b>a<b>b</b></b>"), [line(&[("ab", BOLD)])]);
        assert_eq!(runs("<b>**x**</b>", true, false), [line(&[("x", BOLD)])]);
    }

    #[test]
    fn decodes_the_punctuation_names() {
        let names = "colon semi vert verbar lpar rpar lsqb rsqb lcub rcub num excl quest commat equals plus comma period sol bsol grave lowbar percnt dollar ast";
        let source: String = names.split(' ').map(|n| format!("&{n};")).collect();
        assert_eq!(decode_label_entities(&source), ":;||()[]{}#!?@=+,./\\`_%$*");
    }

    #[test]
    fn decodes_named_decimal_and_hex_references() {
        assert_eq!(
            decode_label_entities("a &lt; b &amp;&amp; c &#35;1 &#x41;&hearts;"),
            "a < b && c #1 A\u{2665}"
        );
    }

    #[test]
    fn leaves_unknown_names_and_bare_ampersands() {
        assert_eq!(
            decode_label_entities("R&D &bogus; &; &colon"),
            "R&D &bogus; &; &colon"
        );
        assert_eq!(decode_label_entities("&amp;lt;"), "&lt;");
        assert_eq!(
            decode_label_entities("plain #colon; text"),
            "plain #colon; text"
        );
        assert_eq!(decode_label_entities("&alpha;"), "&alpha;");
    }

    #[test]
    fn decodes_numeric_and_legacy_references_without_a_semicolon() {
        assert_eq!(
            decode_label_entities("a &#60 b &#x3c c &#X3C; &#60;"),
            "a < b < c < <"
        );
        assert_eq!(
            decode_label_entities("raw &lt x &gt &amp &quot &copy 2026"),
            "raw < x > & \" \u{a9} 2026"
        );
        assert_eq!(
            decode_label_entities("&ltx &amplifier &times3"),
            "<x &lifier \u{d7}3"
        );
        assert_eq!(
            decode_label_entities("&apos &bogus &hearts &colon #lt x &# &#x"),
            "&apos &bogus &hearts &colon #lt x &# &#x"
        );
        assert_eq!(
            decode_label_entities("&times; &timesx &ltx;"),
            "\u{d7} \u{d7}x <x;"
        );
    }

    #[test]
    fn decodes_invalid_code_points_to_the_replacement_character() {
        assert_eq!(
            decode_label_entities("&#0;&#xD800;&#99999999999;"),
            "\u{fffd}\u{fffd}\u{fffd}"
        );
    }

    #[test]
    fn writes_an_unknown_code_back_as_written() {
        assert_eq!(decode_code("colon"), "&colon;");
        assert_eq!(decode_code("35"), "&#35;");
        assert_eq!(decode_code("bogus"), "#bogus;");
        assert_eq!(decode_code("fff"), "#fff;");
        assert_eq!(decode_code("x41"), "#x41;");
        assert_eq!(decode_code("ltx"), "&ltx;");
    }

    #[test]
    fn decodes_codes_the_parser_left() {
        assert_eq!(
            decode_label_entities(&decode_codes("a #colon; #35; #bogus; # x #;")),
            "a : # #bogus; # x #;"
        );
    }

    #[test]
    fn reads_a_quoted_markdown_string() {
        let source = label_source("  \"`**b**`\" ", false, false);
        assert_eq!(source.text, "**b**");
        assert_eq!(source.markup, LabelMarkup::Markdown);
        assert_eq!(plain("\"`**b**`\""), vec![line(&[("b", BOLD)])]);
        assert_eq!(
            label_source("\"`a `b` c`\"", false, false).markup,
            LabelMarkup::Plain
        );
    }

    #[test]
    fn draws_bare_backticks_and_plain_markdown_as_written() {
        assert_eq!(plain("`**b**`"), vec![line(&[("`**b**`", 0)])]);
        assert_eq!(plain("**b** _i_"), vec![line(&[("**b** _i_", 0)])]);
        assert_eq!(
            plain("<b>x</b> &lt;y&gt;"),
            vec![line(&[("x", BOLD), (" <y>", 0)])]
        );
    }

    #[test]
    fn draws_other_tags_as_written() {
        assert_eq!(
            plain("<span>s</span> <small>u</small> <img src=x>"),
            vec![line(&[("<span>s</span> <small>u</small> <img src=x>", 0)])]
        );
        assert_eq!(
            plain("<strong>a</strong><em>b</em><B class=\"x\">c</B>"),
            vec![line(&[("a", BOLD), ("b", ITALIC), ("c", BOLD)])]
        );
    }

    // The inputs of Mermaid 13's `label.spec.ts` (D710): the same in a plain and a Markdown label.
    #[test]
    fn underlines_and_strikes() {
        let label = "<u>a</u><ins>b</ins> <s>c</s><strike>d</strike><DEL>e</DEL>";
        let expected = vec![line(&[("ab", UNDERLINE), (" ", 0), ("cde", STRIKE)])];
        assert_eq!(plain(label), expected);
        assert_eq!(runs(label, false, true), expected);
        assert_eq!(
            plain("<u><s>x</s></u>"),
            vec![line(&[("x", UNDERLINE | STRIKE)])]
        );
    }

    #[test]
    fn reads_sub_and_superscripts() {
        let label = "H<sub>2</sub>O x<sup>2</sup>";
        let expected = vec![line(&[("H", 0), ("2", SUB), ("O x", 0), ("2", SUP)])];
        assert_eq!(plain(label), expected);
        assert_eq!(runs(label, false, true), expected);
    }

    #[test]
    fn nests_the_drawn_tags_with_emphasis() {
        assert_eq!(
            plain("<b><u>a</u> b</b>"),
            vec![line(&[("a", BOLD | UNDERLINE), (" b", BOLD)])]
        );
        assert_eq!(
            runs("_x<sub>i</sub>_", false, true),
            vec![line(&[("x", ITALIC), ("i", ITALIC | SUB)])]
        );
        assert_eq!(
            runs("`a` <u>`b`</u>", false, true),
            vec![line(&[("a", CODE), (" ", 0), ("b", CODE | UNDERLINE)])]
        );
        // Markdown's `~~` is not read: Mermaid 13 has no strike-through mark.
        assert_eq!(runs("~~x~~", false, true), vec![line(&[("~~x~~", 0)])]);
    }

    // `keeps an open tag across line breaks` of Mermaid 13's `label.spec.ts`.
    #[test]
    fn keeps_an_open_tag_across_line_breaks() {
        assert_eq!(
            plain("<b>a<br>b</b>c"),
            vec![line(&[("a", BOLD)]), line(&[("b", BOLD), ("c", 0)])]
        );
        assert_eq!(
            runs("<u>a\\nb</u>", false, true),
            vec![line(&[("a", UNDERLINE)]), line(&[("b", UNDERLINE)])]
        );
    }

    #[test]
    fn breaks_lines() {
        assert_eq!(plain("a\n\nb"), vec![line(&[("a", 0)]), line(&[("b", 0)])]);
        assert_eq!(
            plain("a\n  \n\nb"),
            vec![line(&[("a", 0)]), line(&[("b", 0)])]
        );
        assert_eq!(plain("a<br>"), vec![line(&[("a", 0)])]);
        assert_eq!(plain("a<br> <BR />\n"), vec![line(&[("a", 0)])]);
        assert_eq!(plain("a\\n"), vec![line(&[("a", 0)])]);
        assert_eq!(plain("a\\nb"), vec![line(&[("a", 0)]), line(&[("b", 0)])]);
        assert_eq!(plain("a\\Nb"), vec![line(&[("a", 0)]), line(&[("b", 0)])]);
        assert_eq!(
            plain("C:\\new\\path"),
            vec![line(&[("C:", 0)]), line(&[("ew\\path", 0)])]
        );
        assert_eq!(plain("a\\nb"), plain("a<br>b"));
        assert_eq!(plain("a\\n\\nb"), plain("a<br><br>b"));
        assert_eq!(
            plain("\"`**a**\\nb`\""),
            vec![line(&[("a", BOLD)]), line(&[("b", 0)])]
        );
        assert_eq!(
            label_source("x\\n$$\\neq$$", false, false).text,
            "x<br>$$\\neq$$"
        );
    }

    #[test]
    fn reads_markdown() {
        let on = |label: &str| runs(label, false, true);
        assert_eq!(
            on("**b** _i_"),
            vec![line(&[("b", BOLD), (" ", 0), ("i", ITALIC)])]
        );
        assert_eq!(on("**b** _i_"), plain("\"`**b** _i_`\""));
        assert_eq!(
            on("a `**c**` b"),
            vec![line(&[("a ", 0), ("**c**", CODE), (" b", 0)])]
        );
        assert_eq!(on("- item"), vec![line(&[("\u{2022} ", 0), ("item", 0)])]);
        assert_eq!(
            on("- a\n  - b\n- c"),
            vec![
                line(&[("\u{2022} ", 0), ("a", 0)]),
                line(&[("\u{25e6} ", 0), ("b", 0)]),
                line(&[("\u{2022} ", 0), ("c", 0)]),
            ]
        );
        assert_eq!(on("snake_case_name"), vec![line(&[("snake_case_name", 0)])]);
        assert_eq!(on("\\*x\\*"), vec![line(&[("*x*", 0)])]);
        assert_eq!(on("***x***"), vec![line(&[("x", BOLD | ITALIC)])]);
        assert_eq!(on("a<br>b"), plain("a<br>b"));
        assert_eq!(on("<b>x</b> &lt;y&gt;"), plain("<b>x</b> &lt;y&gt;"));
    }
}
