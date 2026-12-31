//! A position in the text of a JSON diagram, with the parts that its values, statements and paths
//! have in common.

use std::ops::Range;

use crate::error::{ParseError, Source};
use crate::preprocess::{closed_front_matter_end, loose_directive_len};
use crate::text::is_js_space;

/// How many characters of a word an error message quotes.
const QUOTED_LEN: usize = 24;

const UNCLOSED: &str = "This string has no closing `\"`.";
const CONTROL: &str = "A string cannot hold a tab or another control character as written: write it as an escape such as `\\t` or `\\u0009`.";
const BAD_ESCAPE: &str = "Unknown escape: a `\\` is followed by one of `\"`, `\\`, `/`, `b`, `f`, `n`, `r`, `t`, or by `u` and four hex digits.";
const BAD_NUMBER: &str = "This is not a JSON number: write it as `12`, `-0.5` or `1e3`, with no leading zero and digits on both sides of the point.";

pub(super) struct Reader<'a> {
    source: Source<'a>,
    at: usize,
    /// Where the text is data, in source order: the value, and the quoted keys of the paths. What
    /// looks like a directive there is none.
    pub(super) data: Vec<Range<usize>>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(source: Source<'a>) -> Self {
        Self {
            source,
            at: 0,
            data: Vec::new(),
        }
    }

    /// Reads the header, `keyword` or its `-beta` form alone on its line. `document` is what follows
    /// on the next one.
    pub(super) fn header(&mut self, keyword: &str, document: &str) -> Result<(), ParseError> {
        self.skip_front_matter();
        let word = self.word();
        if word.strip_suffix("-beta").unwrap_or(word) != keyword {
            return Err(self.expected(&format!("`{keyword}` or `{keyword}-beta`")));
        }
        self.at += word.len();
        if self.at_line_end() {
            return Ok(());
        }
        let found = self.found();
        Err(self.error(format!(
            "The header stands alone on its line: start the {document} on the next line, not with {found} here."
        )))
    }

    /// The text without what is data in it.
    pub(super) fn without_data(&self) -> String {
        let text = self.source.text();
        let mut out = String::with_capacity(text.len());
        let mut end = 0;
        for data in &self.data {
            out.push_str(&text[end..data.start]);
            end = data.end;
        }
        out.push_str(&text[end..]);
        out
    }

    pub(super) fn at(&self) -> usize {
        self.at
    }

    pub(super) fn rest(&self) -> &'a str {
        &self.source.text()[self.at..]
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.rest().as_bytes().first().copied()
    }

    /// Moves on by `len` bytes, which have to end at a character boundary.
    pub(super) fn advance(&mut self, len: usize) {
        self.at += len;
    }

    /// Takes the ASCII character `byte` if it comes next.
    pub(super) fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    /// The letters, digits, `_` and `-` that come next.
    pub(super) fn word(&self) -> &'a str {
        let rest = self.rest();
        let is_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        &rest[..run_len(rest, is_word)]
    }

    /// The rest of the line.
    pub(super) fn line(&self) -> &'a str {
        let rest = self.rest();
        &rest[..rest.find('\n').unwrap_or(rest.len())]
    }

    /// The rest of the line up to a `%%` comment.
    pub(super) fn line_before_comment(&self) -> &'a str {
        let line = self.line();
        &line[..line.find("%%").unwrap_or(line.len())]
    }

    /// Skips the space between the tokens of a JSON value.
    pub(super) fn skip_space(&mut self) {
        let is_space = |byte: u8| matches!(byte, b' ' | b'\t' | b'\n' | b'\r');
        self.at += run_len(self.rest(), is_space);
    }

    /// Skips the blanks on this line.
    pub(super) fn skip_blanks(&mut self) {
        let rest = self.rest();
        let blank = |c: char| c != '\n' && is_js_space(c);
        self.at += rest.len() - rest.trim_start_matches(blank).len();
    }

    /// Skips blanks, directives and a comment, and says whether the line ends there.
    pub(super) fn at_line_end(&mut self) -> bool {
        loop {
            self.skip_blanks();
            let rest = self.rest();
            if !rest.starts_with("%%") {
                return matches!(self.peek(), None | Some(b'\n'));
            }
            let directive = rest.starts_with("%%{").then(|| loose_directive_len(rest));
            self.at += directive.flatten().unwrap_or(self.line().len());
        }
    }

    /// Skips the lines that hold nothing but blanks, comments and directives, and the blanks and
    /// directives before the text of the next one.
    pub(super) fn skip_hidden_lines(&mut self) {
        while self.at_line_end() && self.eat(b'\n') {}
    }

    /// Skips to the header: past the lines before it and past a front matter block that a comment
    /// kept from the start of the text.
    pub(super) fn skip_front_matter(&mut self) {
        self.skip_hidden_lines();
        if let Some(len) = closed_front_matter_end(self.rest()) {
            self.at += len;
            self.skip_hidden_lines();
        }
    }

    /// An error at the current position.
    pub(super) fn error(&self, message: impl Into<String>) -> ParseError {
        self.error_at(self.at, message)
    }

    pub(super) fn error_at(&self, offset: usize, message: impl Into<String>) -> ParseError {
        self.source.error(offset, message)
    }

    pub(super) fn expected(&self, what: &str) -> ParseError {
        self.error(format!("Expected {what}, got {}.", self.found()))
    }

    /// What an error message calls the text at the current position.
    pub(super) fn found(&self) -> String {
        let Some(first) = self.rest().chars().next() else {
            return "the end of the text".to_owned();
        };
        match first {
            '\n' => "a line break".to_owned(),
            '"' => "a string".to_owned(),
            '-' | '0'..='9' => "a number".to_owned(),
            _ if first.is_ascii_alphabetic() || first == '_' => {
                let word = self.word();
                if word.len() > QUOTED_LEN {
                    format!("`{}…`", &word[..QUOTED_LEN])
                } else {
                    format!("`{word}`")
                }
            }
            _ if first.is_control() || is_js_space(first) => {
                format!("the character U+{:04X}", u32::from(first))
            }
            _ => format!("`{first}`"),
        }
    }

    /// Reads the string that starts here, with its escapes resolved. It ends on its line: JSON has
    /// no line break in a string.
    pub(super) fn string(&mut self) -> Result<String, ParseError> {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let mut text = String::new();
        let mut copied = 1;
        let mut at = 1;
        while let Some(&byte) = bytes.get(at) {
            match byte {
                b'"' => {
                    text.push_str(&rest[copied..at]);
                    self.at += at + 1;
                    return Ok(text);
                }
                b'\n' => break,
                b'\\' => {
                    text.push_str(&rest[copied..at]);
                    let Some((c, len)) = escape(&rest[at..]) else {
                        return Err(self.error_at(self.at + at, BAD_ESCAPE));
                    };
                    text.push(c);
                    at += len;
                    copied = at;
                }
                0..0x20 => return Err(self.error_at(self.at + at, CONTROL)),
                _ => at += 1,
            }
        }
        Err(self.error(UNCLOSED))
    }

    /// Reads the number that starts here, as written.
    pub(super) fn number(&mut self) -> Result<String, ParseError> {
        let rest = self.rest();
        let is_part =
            |byte: u8| byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E');
        let number = &rest[..run_len(rest, is_part)];
        if !is_json_number(number) {
            return Err(self.error(BAD_NUMBER));
        }
        self.at += number.len();
        Ok(number.to_owned())
    }
}

/// How many bytes at the start of `text` are of a kind, which takes only ASCII.
fn run_len(text: &str, is_part: impl Fn(u8) -> bool) -> usize {
    let bytes = text.as_bytes();
    bytes
        .iter()
        .position(|&byte| !is_part(byte))
        .unwrap_or(bytes.len())
}

/// The character that the escape at the start of `text` stands for, and the escape's length.
fn escape(text: &str) -> Option<(char, usize)> {
    let c = match text.as_bytes().get(1)? {
        b'"' => '"',
        b'\\' => '\\',
        b'/' => '/',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'u' => return unicode_escape(text),
        _ => return None,
    };
    Some((c, 2))
}

/// `\uXXXX`, or two of them for a character outside the basic plane. A surrogate without its other
/// half is no character: it becomes U+FFFD.
fn unicode_escape(text: &str) -> Option<(char, usize)> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        let is_hex = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_hex.then(|| u32::from_str_radix(digits, 16).ok())?
    };
    let high = unit(0)?;
    if let Some(c) = char::from_u32(high) {
        return Some((c, 6));
    }
    let low = unit(6).filter(|low| high < 0xDC00 && (0xDC00..0xE000).contains(low));
    let pair =
        low.and_then(|low| char::from_u32(0x1_0000 + ((high - 0xD800) << 10) + low - 0xDC00));
    Some(pair.map_or((char::REPLACEMENT_CHARACTER, 6), |c| (c, 12)))
}

/// The number of RFC 8259: no leading zero, digits on both sides of a point, no `+` in front.
fn is_json_number(text: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && fraction.is_none_or(digits)
        && exponent
            .is_none_or(|exponent| digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent)))
}
